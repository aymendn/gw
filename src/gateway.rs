//! The MCP server clients see: five small tools, whatever is behind them.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ElicitRequestParams,
    ElicitationAction, ElicitationSchema, ErrorData, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::config::{Config, ConfirmMode, Server, UseWhen};
use crate::downstream::{Manager, NeedsSignIn};
use crate::firewall::{self, TaintTracker};
use crate::home::GwHome;
use crate::human::{self, Answer};
use crate::index::Index;
use crate::policy::{self, Decision};
use crate::vault::Vault;
use crate::{accounts, audit, catalog, login, response, skills, trust};

const MAX_BATCH_CALLS: usize = 50;
const SESSION_GRANT_TTL: Duration = Duration::from_secs(900);
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

type SessionGrantKey = (String, String, String, String);

#[derive(Default)]
struct SessionGrants {
    entries: HashMap<SessionGrantKey, Instant>,
}

impl SessionGrants {
    fn grant(&mut self, key: SessionGrantKey, now: Instant) {
        self.prune(now);
        self.entries.insert(key, now + SESSION_GRANT_TTL);
    }

    fn is_valid(&mut self, key: &SessionGrantKey, now: Instant) -> bool {
        self.prune(now);
        self.entries.get(key).is_some_and(|&exp| now < exp)
    }

    fn prune(&mut self, now: Instant) {
        self.entries.retain(|_, exp| now < *exp);
    }
}

fn session_grant_key(
    client: &str,
    server_id: &str,
    tool_name: &str,
    args: &JsonObject,
) -> SessionGrantKey {
    let mut keys: Vec<&str> = args.keys().map(String::as_str).collect();
    keys.sort_unstable();
    (
        client.to_owned(),
        server_id.to_owned(),
        tool_name.to_owned(),
        keys.join(","),
    )
}

/// A tool that is blocked, reported to agents as missing.
#[derive(Debug)]
struct Hidden(String);

impl std::fmt::Display for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Hidden {}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The person's apps in a few words: `Gmail (work, school), Notion`. Agents see this
/// before they call anything, so it stays short: no tools, no skills.
#[cfg(test)]
pub(crate) fn apps_line(config: &Config) -> String {
    apps_line_with_index(config, None)
}

pub(crate) fn apps_line_with_index(config: &Config, index: Option<&Index>) -> String {
    let mut shown: Vec<&str> = Vec::new();
    let mut out: Vec<String> = Vec::new();
    for (id, _) in config.enabled() {
        let app = accounts::app_of(id);
        if shown.contains(&app) {
            continue;
        }
        shown.push(app);
        let title = catalog::of(id).map_or(app.to_owned(), |a| a.app.title.clone());
        let list = accounts::of(config, app);
        let ident_of = |acc: &str| {
            index
                .and_then(|idx| idx.identity(config, acc))
                .or_else(|| config.servers[acc].identity.as_deref())
                .filter(|s| !s.is_empty())
        };
        if list.len() < 2 {
            match ident_of(id) {
                Some(ident) => out.push(format!("{title} ({ident})")),
                None => out.push(title),
            }
            continue;
        }
        let names: Vec<String> = list
            .iter()
            .map(|a| {
                let label = config.servers[*a].alias.as_deref().unwrap_or(a);
                match ident_of(a) {
                    Some(ident) => format!("{label}: {ident}"),
                    None => label.to_owned(),
                }
            })
            .collect();
        out.push(format!("{title} ({})", names.join(", ")));
    }
    if out.is_empty() {
        "none connected yet".into()
    } else if out.len() <= 10 {
        out.join(", ")
    } else {
        format!(
            "{} (+{} more via gw_search)",
            out[..8].join(", "),
            out.len() - 8
        )
    }
}

pub(crate) fn apps_line_for_home(home: &GwHome, config: &Config) -> String {
    let index = Index::load(home);
    apps_line_with_index(config, Some(&index))
}

/// Up to a handful of key tool names for an app, so overviews give an immediate
/// sense of what the app can do without dumping full schemas.
fn top_tools_line(
    config: &Config,
    index: &Index,
    accounts: &[&str],
    client: Option<&str>,
) -> Option<String> {
    const LIMIT: usize = 6;
    const NOISY: &[&str] = &["brain", "chat", "admin", "debug", "telemetry", "audit"];
    const COMMON: &[&str] = &[
        "search", "list", "get", "read", "find", "fetch", "create", "send", "add", "update", "post",
    ];
    let (id, tools) = accounts
        .iter()
        .find_map(|id| index.servers.get(*id).map(|t| (*id, t)))?;
    let server = config.servers.get(id)?;
    let featured = catalog::of(id)
        .map(|a| a.app.featured_tools.as_slice())
        .unwrap_or(&[]);
    let mut usable: Vec<(u8, usize, usize, &str)> = tools
        .iter()
        .enumerate()
        .filter_map(|(i, tool)| {
            let decision = policy::decide_for_client(config.confirm, server, tool, client);
            if decision == Decision::Deny {
                return None;
            }
            if let Some(pos) = featured.iter().position(|f| f == tool.name.as_ref()) {
                return Some((0, pos, i, tool.name.as_ref()));
            }
            let lower = tool.name.to_ascii_lowercase();
            let words = policy::words(tool.name.as_ref());
            let noisy = NOISY
                .iter()
                .any(|w| words.iter().any(|tw| tw == w) || lower.contains(w));
            let common = COMMON.iter().any(|v| lower.contains(v));
            let rank = match (noisy, decision, common) {
                (false, Decision::Allow, true) => 1,
                (false, Decision::Allow, false) => 2,
                (false, Decision::Confirm, true) => 3,
                (false, Decision::Confirm, false) => 4,
                (true, Decision::Allow, _) => 5,
                (true, Decision::Confirm, _) => 6,
                (_, Decision::Deny, _) => unreachable!(),
            };
            Some((rank, 0, i, tool.name.as_ref()))
        })
        .collect();
    if usable.is_empty() {
        return None;
    }
    usable.sort_by_key(|&(rank, feat, idx, _)| (rank, feat, idx));
    let total = usable.len();
    let names: Vec<&str> = usable
        .into_iter()
        .take(LIMIT)
        .map(|(_, _, _, n)| n)
        .collect();
    let mut line = names.join(", ");
    if total > LIMIT {
        line.push_str(&format!(" (+{} more via gw_search)", total - LIMIT));
    }
    Some(line)
}

#[cfg(test)]
fn instructions(config: &Config) -> String {
    instructions_with_apps(config, &apps_line(config))
}

fn instructions_for_home(home: &GwHome, config: &Config) -> String {
    instructions_with_apps(config, &apps_line_for_home(home, config))
}

fn instructions_with_apps(config: &Config, apps: &str) -> String {
    let how = "Start with `gw_search` (empty args lists apps/skills; pass `query`/`service` or \
batch `queries` to find tools with inline argument signatures, accounts, auth status, and app \
notes), then run tools with `gw_call` (single or parallel `calls`). Use `gw_connect` for auth \
status or a clickable sign-in link in chat, `gw_describe` for full schemas of complex tools, and \
`gw_skill` to read playbooks (`notion/meeting-prep`).";
    match config.use_when {
        UseWhen::Asked => format!(
            "gw is the user's private gateway to their apps: {apps}. Use its tools ONLY when the \
user's latest message starts with `gw` or `gw:`, or asks for gw or the gateway; otherwise never \
call or mention them. When asked: {how}"
        ),
        UseWhen::Relevant => format!(
            "gw is the user's gateway to their apps: {apps}. Use it whenever a request needs one \
of them: {how}"
        ),
    }
}

/// Format a compact inline parameter signature for `gw_search`, returning `(sig, needs_describe)`.
fn compact_signature(tool: &Tool) -> (String, bool) {
    let Some(props) = tool
        .input_schema
        .get("properties")
        .and_then(Value::as_object)
    else {
        return ("()".to_owned(), false);
    };
    if props.is_empty() {
        return ("()".to_owned(), false);
    }
    let required: HashSet<&str> = tool
        .input_schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();

    let mut req_params = Vec::new();
    let mut opt_params = Vec::new();
    let mut any_complex = false;

    for (name, schema) in props {
        let (ty, complex) = param_type(schema);
        if complex {
            any_complex = true;
        }
        let is_req = required.contains(name.as_str());
        let formatted = if is_req {
            format!("{name}: {ty}")
        } else {
            format!("{name}?: {ty}")
        };
        if is_req {
            req_params.push(formatted);
        } else {
            opt_params.push(formatted);
        }
    }

    let total = props.len();
    if total <= 6 && !any_complex {
        req_params.extend(opt_params);
        return (format!("({})", req_params.join(", ")), false);
    }

    let mut shown = Vec::new();
    let max_show = req_params.len().clamp(4, 6);
    for p in req_params.into_iter().chain(opt_params) {
        if shown.len() >= max_show {
            break;
        }
        shown.push(p);
    }
    let omitted = total.saturating_sub(shown.len());
    if omitted > 0 {
        shown.push(format!("... (+{omitted} more; use gw_describe)"));
        (format!("({})", shown.join(", ")), true)
    } else {
        (format!("({}; use gw_describe)", shown.join(", ")), true)
    }
}

fn param_type(schema: &Value) -> (String, bool) {
    if let Some(t) = schema.get("type") {
        match t {
            Value::String(s) => return single_type(s, schema),
            Value::Array(arr) => {
                if let Some(s) = arr.iter().filter_map(Value::as_str).find(|s| *s != "null") {
                    return single_type(s, schema);
                }
            }
            _ => {}
        }
    }
    if schema.get("properties").is_some() {
        return ("object".to_owned(), true);
    }
    if schema.get("anyOf").is_some() || schema.get("oneOf").is_some() {
        return ("any".to_owned(), true);
    }
    ("any".to_owned(), false)
}

fn single_type(s: &str, schema: &Value) -> (String, bool) {
    match s {
        "string" | "integer" | "number" | "boolean" => (s.to_owned(), false),
        "object" => ("object".to_owned(), true),
        "array" => match schema.get("items") {
            Some(items) => {
                let (inner, complex) = param_type(items);
                if inner == "object" || complex {
                    ("object[]".to_owned(), true)
                } else {
                    (format!("{inner}[]"), false)
                }
            }
            None => ("array".to_owned(), false),
        },
        other => (other.to_owned(), false),
    }
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn ceil_char_boundary(s: &str, mut idx: usize) -> usize {
    if idx >= s.len() {
        return s.len();
    }
    while idx < s.len() && !s.is_char_boundary(idx) {
        idx += 1;
    }
    idx
}

fn save_truncated_response(home: &GwHome, full: &str) -> Result<PathBuf> {
    let dir = home.root().join("tmp");
    if !dir.exists() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
    }
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let pid = std::process::id();
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("resp-{millis}-{pid}-{seq}.txt"));
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    file.write_all(full.as_bytes())?;
    Ok(path)
}

/// Minify JSON losslessly and enforce `limit` characters, saving full output to `home/tmp` when truncated.
fn compact_and_budget(home: &GwHome, text: &str, limit: usize) -> String {
    let parsed = serde_json::from_str::<Value>(text).ok();
    let compact = match &parsed {
        Some(val) => serde_json::to_string(val).unwrap_or_else(|_| text.to_owned()),
        None => text.to_owned(),
    };
    if limit == 0 || compact.len() <= limit {
        return compact;
    }
    let orig_len = compact.len();
    let saved = save_truncated_response(home, &compact)
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "(could not save full output)".to_owned());

    let budget = limit.saturating_sub(300).max(64);
    if let Some(val) = parsed
        && let Some((truncated, kept, total)) = truncate_json_collection(&val, budget)
    {
        return format!(
            "{truncated}\n[truncated: showing {kept} of {total} items ({orig_len} chars total). \
             Pass a smaller limit/narrower query, or read full output at {saved}]"
        );
    }

    let head_len = floor_char_boundary(&compact, (budget * 70) / 100);
    let tail_want = (budget * 25) / 100;
    let tail_start = ceil_char_boundary(&compact, compact.len().saturating_sub(tail_want));
    if head_len < tail_start {
        format!(
            "{}\n...\n{}\n[truncated from {orig_len} chars; full output saved to {saved}]",
            &compact[..head_len],
            &compact[tail_start..]
        )
    } else {
        let cut = floor_char_boundary(&compact, budget);
        format!(
            "{}\n[truncated from {orig_len} chars; full output saved to {saved}]",
            &compact[..cut]
        )
    }
}

fn truncate_json_collection(val: &Value, budget: usize) -> Option<(String, usize, usize)> {
    match val {
        Value::Array(items) if !items.is_empty() => {
            let (kept_items, kept) = take_items_under_budget(items, budget, 2);
            let out = serde_json::to_string(&Value::Array(kept_items)).ok()?;
            Some((out, kept, items.len()))
        }
        Value::Object(map) => {
            // Look for a single dominant array field (e.g. files, messages, results, items).
            let mut best_key: Option<(&String, &Vec<Value>, usize)> = None;
            for (k, v) in map {
                if let Value::Array(arr) = v
                    && !arr.is_empty()
                {
                    let size = serde_json::to_string(arr).map_or(0, |s| s.len());
                    if best_key.is_none_or(|(_, _, prev)| size > prev) {
                        best_key = Some((k, arr, size));
                    }
                }
            }
            let (key, items, arr_size) = best_key?;
            let total_size = serde_json::to_string(val).map_or(0, |s| s.len());
            if arr_size * 2 < total_size {
                return None;
            }
            let mut shell = map.clone();
            shell.insert(key.clone(), Value::Array(Vec::new()));
            let overhead = serde_json::to_string(&Value::Object(shell)).ok()?.len();
            if overhead >= budget {
                return None;
            }
            let (kept_items, kept) = take_items_under_budget(items, budget, overhead);
            let mut out_map = map.clone();
            out_map.insert(key.clone(), Value::Array(kept_items));
            let out = serde_json::to_string(&Value::Object(out_map)).ok()?;
            Some((out, kept, items.len()))
        }
        _ => None,
    }
}

fn take_items_under_budget(items: &[Value], budget: usize, overhead: usize) -> (Vec<Value>, usize) {
    let mut kept = Vec::new();
    let mut used = overhead;
    for item in items {
        let len = serde_json::to_string(item).map_or(usize::MAX, |s| s.len());
        let sep = if kept.is_empty() { 0 } else { 1 };
        if used.saturating_add(sep).saturating_add(len) > budget {
            break;
        }
        used += sep + len;
        kept.push(item.clone());
    }
    let count = kept.len();
    (kept, count)
}

#[derive(Clone)]
pub struct Gateway {
    home: GwHome,
    pub manager: Arc<Manager>,
    /// App names (not server IDs) whose notes this client has been given.
    introduced: Arc<Mutex<HashSet<String>>>,
    /// Per-client taint state shared across connections to this service.
    taint: Arc<TaintTracker>,
    /// In-memory 15-minute session approval grants shared across connections.
    session_grants: Arc<Mutex<SessionGrants>>,
}

#[cfg(test)]
fn tools(config: &Config) -> Vec<Tool> {
    tools_with_apps(config, &apps_line(config))
}

fn tools_for_home(home: &GwHome, config: &Config) -> Vec<Tool> {
    tools_with_apps(config, &apps_line_for_home(home, config))
}

fn tools_with_apps(config: &Config, apps: &str) -> Vec<Tool> {
    let tool =
        |name: &'static str, description: Cow<'static, str>, schema: Value, read_only: bool| {
            let Value::Object(schema) = schema else {
                unreachable!()
            };
            let mut t = Tool::new(name, description, schema);
            t.annotations = Some(ToolAnnotations::new().read_only(read_only));
            t
        };
    let text = json!({"type": "string"});
    let search_desc = match config.use_when {
        UseWhen::Asked => format!(
            "Only when asked for gw. Find tools across ({apps}). Empty args lists apps & readiness; pass query/service or batch queries for inline param signatures."
        ),
        UseWhen::Relevant => format!(
            "Find tools across ({apps}). Empty args lists apps & readiness; pass query/service or batch queries for inline param signatures."
        ),
    };
    vec![
        tool(
            "gw_search",
            search_desc.into(),
            json!({"type": "object", "properties": {
                "query": text,
                "service": text,
                "queries": {"type": "array", "items": {"type": "object", "properties": {"query": text, "service": text}}}
            }}),
            true,
        ),
        tool(
            "gw_call",
            "Call a tool (`service.tool`), or run several in parallel with `calls: [{tool, account?, args?, fields?}]`. Writes may ask the user to approve; if declined, stop.".into(),
            json!({"type": "object", "properties": {
                "tool": text,
                "account": text,
                "args": {"type": "object"},
                "fields": {"type": "array", "items": text},
                "calls": {"type": "array", "items": {"type": "object", "properties": {
                    "tool": text,
                    "account": text,
                    "args": {"type": "object"},
                    "fields": {"type": "array", "items": text}
                }, "required": ["tool"]}}
            }}),
            false,
        ),
        tool(
            "gw_connect",
            "Check connection/auth status or get a clickable sign-in link for an app that needs signing in or reconnecting.".into(),
            json!({"type": "object", "properties": {
                "app": text,
                "account": text,
                "action": {"type": "string", "enum": ["status", "connect"]}
            }}),
            false,
        ),
        tool(
            "gw_describe",
            "Get full argument schema for one tool (`tool`) or several (`tools`). Only needed when gw_search omits full details.".into(),
            json!({"type": "object", "properties": {
                "tool": text,
                "tools": {"type": "array", "items": text},
                "account": text
            }}),
            true,
        ),
        tool(
            "gw_skill",
            "Read a skill/playbook (`notion/meeting-prep`) or an app's notes (`notion`). Omit `name` to list apps and skills.".into(),
            json!({"type": "object", "properties": {"name": text}}),
            true,
        ),
    ]
}

impl ServerHandler for Gateway {
    fn get_info(&self) -> ServerConfig {
        let config = Config::load(&self.home).unwrap_or_default();
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("gw", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions_for_home(&self.home, &config))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let config = Config::load(&self.home).unwrap_or_default();
        Ok(ListToolsResult::with_all_items(tools_for_home(
            &self.home, &config,
        )))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let client = context.client_info().map_or("unknown".into(), |i| i.name);
        let args = request.arguments.unwrap_or_default();
        let result = match self.dispatch(&request.name, &args, &client, &context).await {
            Ok(result) => result,
            Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("{e:#}"))]),
        };
        Ok(result.into())
    }
}

fn string<'a>(args: &'a JsonObject, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn parse_args_obj(v: Option<&Value>) -> Result<JsonObject> {
    match v {
        None | Some(Value::Null) => Ok(JsonObject::new()),
        Some(Value::Object(o)) => Ok(o.clone()),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(JsonObject::new()),
        Some(Value::String(s)) => serde_json::from_str(s).context("`args` must be a JSON object"),
        Some(_) => bail!("`args` must be an object"),
    }
}

fn text(s: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s)])
}

/// Ask the person at this machine or, where there is no screen, through their AI client.
async fn ask(question: String, context: &RequestContext<RoleServer>) -> Answer {
    let shown = question.clone();
    let answer = tokio::task::spawn_blocking(move || human::approve_with_session(&shown)).await;
    let answer = answer.unwrap_or(Answer::Unavailable);
    let client_can_ask = context
        .client_capabilities()
        .is_some_and(|c| c.elicitation.is_some());
    if answer != Answer::Unavailable || !client_can_ask {
        return answer;
    }
    let Ok(schema) = ElicitationSchema::builder()
        .optional_bool("allow_for_session", false)
        .build()
    else {
        return answer;
    };
    let request = ElicitRequestParams::FormElicitationParams {
        meta: None,
        message: question,
        requested_schema: schema,
    };
    match context.peer.create_elicitation(request).await {
        Ok(result) if result.action == ElicitationAction::Accept => {
            let for_session = result
                .content
                .as_ref()
                .and_then(|v| v.get("allow_for_session"))
                .and_then(Value::as_bool)
                .unwrap_or(false);
            if for_session {
                Answer::ApprovedForSession
            } else {
                Answer::Approved
            }
        }
        Ok(_) => Answer::Declined,
        Err(_) => Answer::Unavailable,
    }
}

struct SearchQuery {
    query: Option<String>,
    service: Option<String>,
}

struct BatchItem {
    tool_id: String,
    account: Option<String>,
    args: JsonObject,
    fields: Vec<String>,
}

impl Gateway {
    async fn dispatch(
        &self,
        name: &str,
        args: &JsonObject,
        client: &str,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        // Read every time, so edits apply without restarting anything.
        let config = Config::load(&self.home)?;
        let need = |key: &str| string(args, key).with_context(|| format!("`{key}` is required"));
        match name {
            "gw_skills" => Ok(text(self.overview(&config, Some(client)))),
            "gw_skill" => match string(args, "name") {
                None => Ok(text(self.overview(&config, Some(client)))),
                Some(target) => Ok(text(self.skill(&config, target, Some(client)).await?)),
            },
            "gw_search" => self.search(&config, args, client).await,
            "gw_connect" => {
                self.connect(
                    &config,
                    string(args, "app"),
                    string(args, "account"),
                    string(args, "action"),
                    client,
                )
                .await
            }
            "gw_describe" => self.describe(&config, args, client).await,
            "gw_call" => {
                if let Some(calls_val) = args.get("calls").filter(|v| !v.is_null()) {
                    let arr = calls_val.as_array().context("`calls` must be an array")?;
                    ensure!(!arr.is_empty(), "`calls` must not be empty");
                    ensure!(
                        arr.len() <= MAX_BATCH_CALLS,
                        "at most {MAX_BATCH_CALLS} calls per batch"
                    );
                    let mut items = Vec::with_capacity(arr.len());
                    for (i, item) in arr.iter().enumerate() {
                        let obj = item
                            .as_object()
                            .with_context(|| format!("`calls[{i}]` must be an object"))?;
                        let tool_id = string(obj, "tool")
                            .with_context(|| format!("`calls[{i}].tool` is required"))?
                            .to_owned();
                        let account = string(obj, "account").map(str::to_owned);
                        let call_args = parse_args_obj(obj.get("args"))
                            .with_context(|| format!("in `calls[{i}]`"))?;
                        let fields = parse_string_list(obj.get("fields"));
                        items.push(BatchItem {
                            tool_id,
                            account,
                            args: call_args,
                            fields,
                        });
                    }
                    return self.call_batch(&config, items, client, context).await;
                }
                let call_args = parse_args_obj(args.get("args"))?;
                let account = string(args, "account");
                let fields = parse_string_list(args.get("fields"));
                self.call(
                    &config,
                    need("tool")?,
                    account,
                    call_args,
                    fields,
                    client,
                    context,
                )
                .await
            }
            other => bail!("unknown tool {other}"),
        }
    }

    pub fn new(home: &GwHome, manager: Arc<Manager>) -> Self {
        Self {
            home: home.clone(),
            manager,
            introduced: Arc::default(),
            taint: Arc::new(TaintTracker::new()),
            session_grants: Arc::default(),
        }
    }

    /// The same gateway for another client.
    pub fn for_client(&self) -> Self {
        Self {
            home: self.home.clone(),
            manager: self.manager.clone(),
            introduced: Arc::default(),
            taint: self.taint.clone(),
            session_grants: self.session_grants.clone(),
        }
    }

    /// Apps that won't work right now, and why. Starts nothing.
    fn problems(&self, config: &Config, index: &Index) -> BTreeMap<String, String> {
        let vault = Vault::open(&self.home).ok();
        let secrets = vault.as_ref().map(|v| &v.data.secrets);
        let logins = vault.as_ref().map(|v| &v.data.logins);
        let now = unix_now();
        config
            .enabled()
            .filter_map(|(id, server)| {
                Some((
                    id.clone(),
                    index.problem_with_logins(id, server, secrets, logins, now)?,
                ))
            })
            .collect()
    }

    fn has_denied_writes(
        config: &Config,
        index: &Index,
        accounts: &[&str],
        client: Option<&str>,
    ) -> bool {
        if config.confirm != ConfirmMode::Deny {
            return false;
        }
        let Some((id, tools)) = accounts
            .iter()
            .find_map(|id| index.servers.get(*id).map(|t| (*id, t)))
        else {
            return false;
        };
        let Some(server) = config.servers.get(id) else {
            return false;
        };
        tools.iter().any(|tool| {
            policy::automatic(tool) == Decision::Confirm
                && policy::decide_for_client(config.confirm, server, tool, client) == Decision::Deny
        })
    }

    fn overview(&self, config: &Config, client: Option<&str>) -> String {
        let index = Index::load(&self.home);
        let (app_skills, general) = skills::overview(&self.home, config, &index);
        let problems = self.problems(config, &index);
        let mut out = String::from("Apps (find tools with gw_search):\n");
        let status = |id: &str| match problems.get(id) {
            Some(problem) => format!(" [NOT READY: {problem}]"),
            None if !index.servers.contains_key(id) => {
                " [ready (will load tools on first search)]".into()
            }
            None => " [ready]".into(),
        };
        let mut shown: Vec<&str> = Vec::new();
        let mut several = false;
        let mut any_enabled = false;
        let mut any_not_ready = false;
        for (id, server) in config.enabled() {
            if !policy::is_enabled_for_client(server, client) {
                continue;
            }
            any_enabled = true;
            let app = accounts::app_of(id);
            if shown.contains(&app) {
                continue;
            }
            shown.push(app);
            let about = catalog::of(id).map_or(String::new(), |a| format!(": {}", a.app.about));
            let list: Vec<&str> = accounts::of(config, app)
                .into_iter()
                .filter(|acc| policy::is_enabled_for_client(&config.servers[*acc], client))
                .collect();
            for acc in &list {
                if problems.contains_key(*acc) {
                    any_not_ready = true;
                }
            }
            if list.len() < 2 {
                let ident = index
                    .identity(config, id)
                    .filter(|s| !s.is_empty())
                    .map(|i| format!(" ({i})"))
                    .unwrap_or_default();
                out.push_str(&format!("- {id}{ident}{about}{}\n", status(id)));
            } else {
                several = true;
                out.push_str(&format!("- {app}{about}. Accounts:\n"));
                for account in &list {
                    let line = accounts::describe_with_identity(
                        config,
                        account,
                        index.identity(config, account),
                    );
                    out.push_str(&format!("  - {line}{}\n", status(account)));
                }
            }
            if let Some(tools_line) = top_tools_line(config, &index, &list, client) {
                out.push_str(&format!("  tools: {tools_line}\n"));
            }
            let skill_group = app_skills.iter().find(|a| a.name == app || a.name == *id);
            if let Some(group) = skill_group {
                let short_skill = |full: &str| -> String {
                    full.strip_prefix(&format!("{app}/"))
                        .or_else(|| full.strip_prefix(&format!("{id}/")))
                        .unwrap_or(full)
                        .to_owned()
                };
                let mut names: Vec<String> = group
                    .skills
                    .iter()
                    .map(|s| short_skill(&s.name))
                    .chain(group.offered.iter().map(|(n, _)| short_skill(n)))
                    .collect();
                names.dedup();
                if !names.is_empty() {
                    let ro_note = if Self::has_denied_writes(config, &index, &list, client) {
                        " (read-only mode: write/paid tools off)"
                    } else {
                        ""
                    };
                    out.push_str(&format!(
                        "  skills: {} (read with gw_skill){ro_note}\n",
                        names.join(", ")
                    ));
                }
            }
        }
        if several {
            out.push_str(
                "For an app with several accounts, call `app.tool` with `account` set to the one the user means (by alias or email); \
                 leave it out to use the default. With no default and nothing said, ask the user which account. \
                 Say which account you used.\n",
            );
        }
        if !any_enabled {
            out.push_str("(none set up yet)\n");
        }
        if any_not_ready {
            out.push_str(
                "Call gw_connect(app=\"<app>\") to get a clickable sign-in link for the user.\n",
            );
        }
        let mut general = general.iter().filter(|s| s.app().is_none()).peekable();
        if general.peek().is_some() {
            out.push_str("General skills (read one with gw_skill when it fits):\n");
        }
        for skill in general {
            out.push_str(&format!("- {}: {}\n", skill.name, skill.description()));
        }
        out
    }

    /// An app's notes in full, and what skills it has. `None` if there's nothing to say.
    fn introduction(&self, config: &Config, id: &str) -> Option<String> {
        let index = Index::load(&self.home);
        let app = skills::for_server(&self.home, config, &index, id);
        let mut out = Vec::new();
        for note in app.notes {
            out.extend(note.body().ok().filter(|b| !b.is_empty()));
        }
        let mut list: Vec<String> = Vec::new();
        for skill in &app.skills {
            list.push(format!("- {}: {}", skill.name, skill.description()));
        }
        for (name, description) in &app.offered {
            list.push(format!("- {name}: {description}"));
        }
        if !list.is_empty() {
            let list = list.join("\n");
            out.push(format!(
                "Skills for {id} (read one with gw_skill when it fits):\n{list}"
            ));
        }
        let app = accounts::app_of(id);
        let list = accounts::of(config, app);
        if list.len() > 1 {
            let names: Vec<String> = list
                .iter()
                .map(|a| accounts::describe_with_identity(config, a, index.identity(config, a)))
                .collect();
            let default = match accounts::default_of(config, &list) {
                Some(d) => format!("Without `account`, `{d}` is used."),
                None => "There is no default: unless the user said which, ask them.".into(),
            };
            out.push(format!(
                "{app} has {} accounts: {}. Call `{app}.tool` with `account`. {default}",
                list.len(),
                names.join(", ")
            ));
        }
        Some(out.join("\n\n")).filter(|s| !s.is_empty())
    }

    /// The introduction, the first time this client touches the app.
    fn introduce(&self, config: &Config, id: &str) -> Option<ContentBlock> {
        let app = accounts::app_of(id);
        let first = self.introduced.lock().unwrap().insert(app.to_owned());
        let text = first.then(|| self.introduction(config, id)).flatten()?;
        Some(ContentBlock::text(format!(
            "About {app}, from the user:\n\n{text}"
        )))
    }

    /// Open an app, or read a skill or one of its files.
    async fn skill(&self, config: &Config, name: &str, client: Option<&str>) -> Result<String> {
        let servers: Vec<&str> = config
            .enabled()
            .filter(|(_, s)| policy::is_enabled_for_client(s, client))
            .map(|(id, _)| id.as_str())
            .collect();
        // `gmail` also opens `gmail-work`, if that's the only one.
        let goes_by = |id: &&str| skills::names_for(config, id).iter().any(|n| n == name);
        let app = servers.iter().find(|id| **id == name);
        let app = app.or_else(|| servers.iter().find(|id| goes_by(id)));
        let by_alias = |id: &&&str| {
            config.servers[**id]
                .alias
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(name))
        };
        let app = app.or_else(|| servers.iter().find(by_alias));
        if let Some(&id) = app {
            self.introduced
                .lock()
                .unwrap()
                .insert(accounts::app_of(id).to_owned());
            let index = Index::load(&self.home);
            let problems = self.problems(config, &index);
            if let Some(problem) = problems.get(id) {
                return Ok(format!(
                    "[NOT READY: {problem}] — call gw_connect(app=\"{id}\") to reconnect."
                ));
            }
            return Ok(self.introduction(config, id).unwrap_or_else(|| {
                format!("No notes or skills for {id}. Find its tools with gw_search.")
            }));
        }
        if let Some(skill) = skills::read(&self.home, name) {
            let mut body = skill?;
            if let Some(found) = skills::all(&self.home).into_iter().find(|s| s.name == name) {
                let index = Index::load(&self.home);
                if let Some(warning) = found.warning_note(config, &index, client) {
                    if !body.is_empty() && !body.ends_with('\n') {
                        body.push('\n');
                    }
                    body.push_str(&format!("\n{warning}"));
                }
            }
            return Ok(body);
        }
        // One that the app itself offers.
        let mut parts = name.splitn(3, '/');
        if let (Some(id), Some(skill)) = (parts.next(), parts.next())
            && let Ok(server) = config.server(id)
            && policy::is_enabled_for_client(server, client)
            && let offered = Index::load(&self.home).skills.remove(id)
            && let Some(found) = offered.into_iter().flatten().find(|s| s.name == skill)
        {
            let file = parts.next();
            let read = self.manager.read_skill(config, id, &found.uri, file);
            let (text, files) = read.await?;
            return Ok(match file {
                Some(_) => text,
                None => text + &skills::footer(name, Some(id), &files),
            });
        }
        bail!("no app or skill named {name} (call gw_skill with no args to list apps and skills)")
    }

    async fn create_connect_link(
        &self,
        config: &Config,
        id: &str,
    ) -> Result<login::PendingConnect> {
        let server = config.server(id)?;
        let oauth_app = match server.oauth.as_ref().and_then(|o| o.client.as_deref()) {
            Some(reference) => {
                let home = self.home.clone();
                let reference = reference.to_owned();
                let resolved = tokio::task::spawn_blocking(move || -> Result<String> {
                    let vault = Vault::open(&home)?;
                    crate::config::resolve(&reference, &vault.data.secrets)
                })
                .await??;
                Some(login::App::parse(&resolved)?)
            }
            None => None,
        };
        login::start_connect_link(&self.home, id, server, oauth_app).await
    }

    async fn connect_link_response(&self, config: &Config, id: &str) -> Result<String> {
        let link = self.create_connect_link(config, id).await?;
        let mins = (link.expires_in_secs / 60).max(1);
        Ok(format!(
            "{id} needs signing in. Open this link in your browser to reconnect (expires in {mins} minutes):\n\
             {}\n\n\
             Show this clickable link to the user in chat. Once they finish signing in, retry the call.",
            link.url
        ))
    }

    async fn connect(
        &self,
        config: &Config,
        app: Option<&str>,
        account: Option<&str>,
        action: Option<&str>,
        client: &str,
    ) -> Result<CallToolResult> {
        let index = Index::load(&self.home);
        let vault = Vault::open(&self.home).ok();
        let secrets = vault.as_ref().map(|v| &v.data.secrets);
        let logins = vault.as_ref().map(|v| &v.data.logins);
        let now = unix_now();

        if app.is_none() || action == Some("status") {
            let filter_app = app.map(|a| accounts::app_of(a).to_owned());
            let mut lines = Vec::new();
            let mut any_not_ready = false;
            for (id, server) in config.enabled() {
                if !policy::is_enabled_for_client(server, Some(client)) {
                    continue;
                }
                if let Some(want) = app {
                    let matches_id = id == want;
                    let matches_app = filter_app
                        .as_deref()
                        .is_some_and(|a| accounts::app_of(id) == a);
                    let matches_alias = server
                        .alias
                        .as_deref()
                        .is_some_and(|al| al.eq_ignore_ascii_case(want));
                    if !matches_id && !matches_app && !matches_alias {
                        continue;
                    }
                }
                if let Some(acc) = account {
                    let ident = index.identity(config, id);
                    let matches = id == acc
                        || server
                            .alias
                            .as_deref()
                            .is_some_and(|a| a.eq_ignore_ascii_case(acc))
                        || ident.is_some_and(|i| i.eq_ignore_ascii_case(acc));
                    if !matches {
                        continue;
                    }
                }
                let mut meta = Vec::new();
                if let Some(alias) = &server.alias {
                    meta.push(alias.as_str());
                }
                if let Some(ident) = index.identity(config, id).filter(|s| !s.is_empty()) {
                    meta.push(ident);
                }
                let label = if meta.is_empty() {
                    id.clone()
                } else {
                    format!("{id} ({})", meta.join(" · "))
                };
                let state = if let Some(problem) =
                    index.problem_with_logins(id, server, secrets, logins, now)
                {
                    any_not_ready = true;
                    format!("NOT READY ({problem})")
                } else if server.uses_browser() {
                    match logins.and_then(|l| l.get(id)) {
                        Some(json) => {
                            let h = login::health(json, now);
                            if h.expired {
                                any_not_ready = true;
                                "NOT READY (sign-in expired)".into()
                            } else if let Some(w) = h.warning {
                                format!("connected ({w})")
                            } else {
                                "connected".into()
                            }
                        }
                        None => "ready".into(),
                    }
                } else {
                    "connected".into()
                };
                lines.push(format!("{label}: {state}"));
            }
            if lines.is_empty() {
                return Ok(text("No matching enabled apps."));
            }
            let mut out = lines.join("\n");
            out.push('\n');
            if any_not_ready {
                out.push_str(
                    "Call gw_connect(app=\"<app>\") to get a clickable sign-in link for the user.\n",
                );
            }
            return Ok(text(out));
        }

        let app_name = app.expect("checked above");
        let id = accounts::resolve_with_index(config, &index, app_name, account)?;
        let server = config.server(&id)?;
        ensure!(
            policy::is_enabled_for_client(server, Some(client)),
            "server {id} is disabled for {client}"
        );
        if server.uses_browser() {
            return Ok(text(self.connect_link_response(config, &id).await?));
        }
        let missing: Vec<&str> = server
            .secret_names()
            .into_iter()
            .filter(|n| secrets.is_none_or(|s| !s.contains_key(*n)))
            .collect();
        if !missing.is_empty() {
            return Ok(text(format!(
                "{id} uses token/key auth and is missing secret(s): {}. Ask the user to run `gw auth {id}` (or `gw secret set {}`).",
                missing.join(", "),
                missing[0]
            )));
        }
        Ok(text(format!(
            "{id} does not use browser sign-in. Run `gw auth {id}` if it needs re-authentication."
        )))
    }

    async fn lazy_fill_cache(&self, config: &Config, queries: &[SearchQuery], client: &str) {
        let index = Index::load(&self.home);
        let unscoped = queries.iter().any(|q| q.service.is_none());
        let wanted_apps: HashSet<String> = queries
            .iter()
            .filter_map(|q| q.service.as_deref().map(|s| accounts::app_of(s).to_owned()))
            .collect();
        let wanted_raw: HashSet<&str> = queries
            .iter()
            .filter_map(|q| q.service.as_deref())
            .collect();

        let home = self.home.clone();
        let vault = tokio::task::spawn_blocking(move || Vault::open(&home).ok())
            .await
            .ok()
            .flatten();
        let Some(vault) = vault else {
            return;
        };
        let now = unix_now();
        let mut to_start = Vec::new();
        for (id, server) in config.enabled() {
            if !policy::is_enabled_for_client(server, Some(client)) {
                continue;
            }
            if index.servers.contains_key(id) {
                continue;
            }
            if !unscoped
                && !wanted_raw.contains(id.as_str())
                && !wanted_apps.contains(accounts::app_of(id))
            {
                continue;
            }
            if !trust::is_approved(config, id, server, &vault) {
                continue;
            }
            if index
                .problem_with_logins(
                    id,
                    server,
                    Some(&vault.data.secrets),
                    Some(&vault.data.logins),
                    now,
                )
                .is_some()
            {
                continue;
            }
            to_start.push(id.clone());
        }
        if to_start.is_empty() {
            return;
        }
        let mut set = JoinSet::new();
        for id in to_start {
            let manager = self.manager.clone();
            let config = config.clone();
            set.spawn(async move {
                let _ = tokio::time::timeout(
                    Duration::from_secs(8),
                    manager.ensure_started(&config, &id),
                )
                .await;
            });
        }
        while set.join_next().await.is_some() {}
    }

    async fn search(
        &self,
        config: &Config,
        args: &JsonObject,
        client: &str,
    ) -> Result<CallToolResult> {
        let single_q = string(args, "query").map(str::to_owned);
        let single_s = string(args, "service").map(str::to_owned);
        let mut queries: Vec<SearchQuery> = Vec::new();
        if single_q.is_some() || single_s.is_some() {
            queries.push(SearchQuery {
                query: single_q,
                service: single_s,
            });
        }
        if let Some(arr) = args.get("queries").and_then(Value::as_array) {
            for item in arr {
                if let Some(obj) = item.as_object() {
                    let q = string(obj, "query").map(str::to_owned);
                    let s = string(obj, "service").map(str::to_owned);
                    if q.is_some() || s.is_some() {
                        queries.push(SearchQuery {
                            query: q,
                            service: s,
                        });
                    }
                }
            }
        }
        if queries.is_empty() {
            return Ok(text(self.overview(config, Some(client))));
        }

        self.lazy_fill_cache(config, &queries, client).await;
        let index = Index::load(&self.home);

        let mut out = String::new();
        let mut listed: HashSet<(String, String)> = HashSet::new();
        let mut intros: Vec<(String, String)> = Vec::new();
        let mut intro_apps: HashSet<String> = HashSet::new();

        let mut relevant = Vec::new();
        let multi = queries.len() > 1;
        for sq in &queries {
            let limit = match (sq.query.is_some(), multi) {
                (true, true) => 6,
                (true, false) => 10,
                (false, _) => 100,
            };
            let svc_app = sq
                .service
                .as_deref()
                .map(|s| accounts::app_of(s).to_owned());
            if let Some(query) = sq.query.as_deref().filter(|q| !q.trim().is_empty()) {
                relevant.extend(crate::index::search_skills(
                    &self.home,
                    config,
                    query,
                    svc_app.as_deref(),
                    2,
                ));
            }
            let hits = index.search(
                config,
                sq.query.as_deref().unwrap_or(""),
                svc_app.as_deref(),
                usize::MAX,
            );
            let mut added_for_query = 0usize;
            for (id, tool) in hits {
                let server = &config.servers[id];
                if !policy::is_enabled_for_client(server, Some(client)) {
                    continue;
                }
                let decision =
                    policy::decide_for_client(config.confirm, server, tool, Some(client));
                if decision == Decision::Deny {
                    continue;
                }
                // Several accounts of one app have the same tools: list them once, as `app.tool`.
                let app = accounts::app_of(id);
                let shown = if accounts::of(config, app).len() > 1 {
                    app
                } else {
                    id
                };
                if !listed.insert((shown.to_owned(), tool.name.to_string())) {
                    continue;
                }
                added_for_query += 1;
                if !intro_apps.contains(app)
                    && !self.introduced.lock().unwrap().contains(app)
                    && let Some(intro) = self.introduction(config, id)
                {
                    self.introduced.lock().unwrap().insert(app.to_owned());
                    intro_apps.insert(app.to_owned());
                    intros.push((app.to_owned(), intro));
                }
                let (sig, _needs_describe) = compact_signature(tool);
                let description = tool.description.as_deref().unwrap_or("");
                let line: String = description
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(110)
                    .collect();
                let asks_tag = match decision {
                    Decision::Confirm => " [asks user]",
                    Decision::Allow | Decision::Deny => "",
                };
                out.push_str(&format!("{shown}.{}{sig}{asks_tag}: {line}\n", tool.name));
                if added_for_query >= limit {
                    break;
                }
            }
        }

        if out.is_empty() {
            out.push_str("No matching tools. Try other words, or `service` alone.\n");
        }

        if !relevant.is_empty() {
            relevant.sort_by_key(|hit| std::cmp::Reverse(hit.score));
            let mut seen = HashSet::new();
            out.push_str("\nRelevant skills (read with gw_skill):\n");
            for hit in relevant.iter().filter(|h| seen.insert(&h.name)).take(2) {
                let line: String = hit
                    .description
                    .lines()
                    .next()
                    .unwrap_or("")
                    .chars()
                    .take(110)
                    .collect();
                out.push_str(&format!("  {} — {line}\n", hit.name));
            }
        }

        for (app, intro) in intros {
            out.push_str(&format!("\n---\nAbout {app}:\n{intro}\n"));
        }

        let problems = self.problems(config, &index);
        let unscoped = queries.iter().any(|q| q.service.is_none());
        let wanted_apps: HashSet<String> = queries
            .iter()
            .filter_map(|q| q.service.as_deref().map(|s| accounts::app_of(s).to_owned()))
            .collect();
        let wanted_raw: HashSet<&str> = queries
            .iter()
            .filter_map(|q| q.service.as_deref())
            .collect();
        for (id, server) in config.enabled() {
            if !policy::is_enabled_for_client(server, Some(client)) {
                continue;
            }
            if !unscoped
                && !wanted_raw.contains(id.as_str())
                && !wanted_apps.contains(accounts::app_of(id))
            {
                continue;
            }
            if let Some(problem) = problems.get(id) {
                out.push_str(&format!("{id} is not ready: {problem}\n"));
            }
        }
        Ok(text(out))
    }

    /// Look a tool up, starting its server if it isn't in the index yet. A blocked tool
    /// is reported missing, the same as one that doesn't exist.
    async fn find(
        &self,
        config: &Config,
        tool_id: &str,
        account: Option<&str>,
        client: Option<&str>,
    ) -> Result<(String, Tool)> {
        let (service, name) = tool_id
            .split_once('.')
            .context("tool must look like `service.tool` (use gw_search)")?;
        let index = Index::load(&self.home);
        let id = accounts::resolve_with_index(config, &index, service, account)?;
        let server = config.server(&id)?;
        let missing = || format!("{id} has no tool named {name} (use gw_search)");
        if !policy::is_enabled_for_client(server, client) {
            bail!(Hidden(missing()));
        }
        let tool = match index.tool(&id, name) {
            Some(tool) => tool.clone(),
            None => {
                self.manager.ensure_started(config, &id).await?;
                let index = Index::load(&self.home);
                index.tool(&id, name).with_context(missing)?.clone()
            }
        };
        if policy::decide_for_client(config.confirm, server, &tool, client) == Decision::Deny {
            bail!(Hidden(missing()));
        }
        Ok((id, tool))
    }

    async fn describe(
        &self,
        config: &Config,
        args: &JsonObject,
        client: &str,
    ) -> Result<CallToolResult> {
        let account = string(args, "account");
        let single = string(args, "tool");
        let batch: Vec<String> = args
            .get("tools")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();

        if single.is_none() && batch.is_empty() {
            bail!("`tool` or `tools` is required");
        }

        if batch.is_empty() {
            let tool_id = single.expect("checked above");
            let (id, tool) = self.find(config, tool_id, account, Some(client)).await?;
            let policy_label = match policy::decide_for_client(
                config.confirm,
                config.server(&id)?,
                &tool,
                Some(client),
            ) {
                Decision::Confirm => "asks the user first",
                Decision::Allow | Decision::Deny => "runs without asking",
            };
            let mut result = text(serde_json::to_string(&json!({
                "tool": format!("{id}.{}", tool.name),
                "policy": policy_label,
                "description": tool.description,
                "args": tool.input_schema,
            }))?);
            result.content.extend(self.introduce(config, &id));
            return Ok(result);
        }

        let mut list: Vec<String> = Vec::new();
        if let Some(t) = single {
            list.push(t.to_owned());
        }
        list.extend(batch);

        let mut described = Vec::with_capacity(list.len());
        let mut intros = Vec::new();
        for tool_id in list {
            match self.find(config, &tool_id, account, Some(client)).await {
                Ok((id, tool)) => {
                    let policy_label = match policy::decide_for_client(
                        config.confirm,
                        config.server(&id)?,
                        &tool,
                        Some(client),
                    ) {
                        Decision::Confirm => "asks the user first",
                        Decision::Allow | Decision::Deny => "runs without asking",
                    };
                    described.push(json!({
                        "tool": format!("{id}.{}", tool.name),
                        "policy": policy_label,
                        "description": tool.description,
                        "args": tool.input_schema,
                    }));
                    if let Some(block) = self.introduce(config, &id) {
                        intros.push(block);
                    }
                }
                Err(e) => {
                    described.push(json!({
                        "tool": tool_id,
                        "error": format!("{e:#}"),
                    }));
                }
            }
        }
        let mut result = text(serde_json::to_string(&json!({ "tools": described }))?);
        result.content.extend(intros);
        Ok(result)
    }

    fn record_audit(&self, entry: &audit::Entry) {
        if let Err(e) = audit::append(&self.home, entry) {
            eprintln!("gw: audit log: {e:#}");
        }
    }

    fn record_call_audit(
        &self,
        client: &str,
        tool: String,
        args: Vec<String>,
        result: String,
        began: Instant,
        meta: AuditMeta,
    ) {
        self.record_audit(&audit::Entry {
            at: audit::now(),
            client: client.to_owned(),
            tool,
            args,
            result,
            ms: began.elapsed().as_millis() as u64,
            bytes_in: meta.budget.map(|b| b.bytes_in),
            bytes_out: meta.budget.map(|b| b.bytes_out),
            truncated: meta.budget.is_some_and(|b| b.truncated),
            error_kind: meta.error_kind,
            policy_reason: meta.policy_reason,
        });
    }

    fn load_firewall_secrets(&self, config: &Config) -> Arc<Vec<String>> {
        let fw = &config.firewall;
        if fw.enabled && (fw.block_secret_egress || fw.redact_secret_ingress) {
            Arc::new(firewall::collect_secrets(&self.home))
        } else {
            Arc::new(Vec::new())
        }
    }

    fn resolve_logged_tool(
        &self,
        config: &Config,
        tool_id: &str,
        account: Option<&str>,
    ) -> (String, Option<String>) {
        let index = Index::load(&self.home);
        // Logged as the account it went to.
        match tool_id.split_once('.') {
            Some((service, name)) => {
                match accounts::resolve_with_index(config, &index, service, account) {
                    Ok(id) => (format!("{id}.{name}"), Some(id)),
                    // Left as asked, so the same error reaches the agent.
                    Err(_) => (tool_id.to_owned(), account.map(str::to_owned)),
                }
            }
            None => (tool_id.to_owned(), account.map(str::to_owned)),
        }
    }

    fn is_session_tainted(&self, config: &Config, client: &str) -> bool {
        let fw = &config.firewall;
        fw.enabled
            && fw.taint_confirm_writes
            && self
                .taint
                .is_tainted(client, Duration::from_secs(fw.taint_ttl_secs))
    }

    /// Unified pre-call pipeline hook shared by single `gw_call` and `call_batch`:
    /// 1. Outbound secret egress check (`firewall::check_outbound_args`)
    /// 2. Tool lookup (`self.find`)
    /// 3. Policy evaluation (`policy::decide_for_client` — Wave 2 hook for argument-scoped policy)
    /// 4. Per-session taint escalation for write tools (`TaintTracker`)
    #[allow(clippy::too_many_arguments)]
    async fn pre_call_check(
        &self,
        config: &Config,
        tool_id: &str,
        account: Option<&str>,
        args: JsonObject,
        fields: Vec<String>,
        client: &str,
        secrets: &[String],
    ) -> PreCallDecision {
        let began = Instant::now();
        let arg_keys: Vec<String> = args.keys().cloned().collect();
        let (logged_tool, resolved_account) = self.resolve_logged_tool(config, tool_id, account);

        // 1. Outbound secret egress check runs before dispatch (even for read tools).
        if config.firewall.enabled && config.firewall.block_secret_egress {
            let args_val = Value::Object(args.clone());
            if let Err(reason) = firewall::check_outbound_args(&args_val, secrets) {
                return PreCallDecision::Blocked {
                    logged_tool,
                    arg_keys,
                    began,
                    outcome: "denied".to_owned(),
                    needs_auth_message: None,
                    error: reason,
                    error_kind: Some("firewall".to_owned()),
                    policy_reason: Some("secret_egress".to_owned()),
                };
            }
        }

        // 2. Tool lookup (starts server if unindexed; hides denied tools).
        let (server_id, tool) = match self
            .find(
                config,
                &logged_tool,
                resolved_account.as_deref(),
                Some(client),
            )
            .await
        {
            Ok(found) => found,
            Err(e) => {
                if let Some(NeedsSignIn(need_id)) = e.downcast_ref::<NeedsSignIn>()
                    && config.server(need_id).is_ok_and(Server::uses_browser)
                    && let Ok(msg) = self.connect_link_response(config, need_id).await
                {
                    return PreCallDecision::Blocked {
                        logged_tool,
                        arg_keys,
                        began,
                        outcome: "needs-auth".to_owned(),
                        needs_auth_message: Some(msg),
                        error: format!("{e:#}"),
                        error_kind: Some("auth".to_owned()),
                        policy_reason: None,
                    };
                }
                let hidden = e.is::<Hidden>();
                let outcome = if hidden { "denied" } else { "error" };
                let err_str = format!("{e:#}");
                return PreCallDecision::Blocked {
                    logged_tool,
                    arg_keys,
                    began,
                    outcome: outcome.to_owned(),
                    needs_auth_message: None,
                    error_kind: Some(if hidden {
                        "policy".to_owned()
                    } else {
                        classify_error(&err_str)
                    }),
                    policy_reason: hidden.then(|| "read_only_default".to_owned()),
                    error: err_str,
                };
            }
        };

        let server = match config.server(&server_id) {
            Ok(s) => s,
            Err(e) => {
                return PreCallDecision::Blocked {
                    logged_tool,
                    arg_keys,
                    began,
                    outcome: "error".to_owned(),
                    needs_auth_message: None,
                    error: format!("{e:#}"),
                    error_kind: Some("invalid_args".to_owned()),
                    policy_reason: None,
                };
            }
        };

        // 3. Policy evaluation (argument-scoped rules, falling back to tool/client policy).
        let eval = policy::decide_with_args(config.confirm, server, &tool, &args, Some(client));
        let mut decision = eval.decision;
        let mut policy_reason = eval.reason.map(str::to_owned);
        let is_read = is_read_only(&tool);
        let session_tainted = self.is_session_tainted(config, client);

        // 4. 15-minute session grant check (NEVER bypasses confirmation when session is tainted).
        if decision == Decision::Confirm && !session_tainted {
            let key = session_grant_key(client, &server_id, tool.name.as_ref(), &args);
            let mut grants = self
                .session_grants
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if grants.is_valid(&key, Instant::now()) {
                decision = Decision::Allow;
                policy_reason = Some("session_grant".to_owned());
            }
        }

        // 5. Taint escalation for write tools when the session recently read untrusted data.
        let mut reason = None;
        if !is_read && decision == Decision::Allow && session_tainted {
            decision = Decision::Confirm;
            reason = Some(firewall::TAINT_CONFIRM_REASON.to_owned());
            policy_reason = Some("taint_escalation".to_owned());
        }

        let prepared = PreparedCall {
            server_id,
            tool,
            args,
            fields,
            logged_tool,
            arg_keys,
            is_read,
            began,
            policy_reason,
        };

        match decision {
            Decision::Allow => PreCallDecision::Allow(prepared),
            Decision::Confirm => PreCallDecision::Confirm {
                call: prepared,
                reason,
            },
            Decision::Deny => PreCallDecision::Blocked {
                logged_tool: prepared.logged_tool,
                arg_keys: prepared.arg_keys,
                began: prepared.began,
                outcome: "denied".to_owned(),
                needs_auth_message: None,
                error: format!(
                    "{} has no tool named {} (use gw_search)",
                    prepared.server_id, prepared.tool.name
                ),
                error_kind: Some("policy".to_owned()),
                policy_reason: prepared
                    .policy_reason
                    .or_else(|| Some("read_only_default".to_owned())),
            },
        }
    }

    /// Unified post-call pipeline hook shared by single `gw_call` and `call_batch`:
    /// 1. Redact inbound secrets & common token patterns (`firewall::redact_inbound_text`)
    /// 2. Strip invisible & bidi-override characters (`firewall::strip_invisible`)
    /// 3. Optional JSON field projection (`response::project_json_fields`)
    /// 4. Minify JSON and enforce response character budget (`compact_and_budget`)
    /// 5. Frame untrusted external data for read tools (`firewall::frame_untrusted`)
    /// 6. Mark session tainted for read tools (`TaintTracker::mark_tainted`)
    #[allow(clippy::too_many_arguments)]
    fn post_call_filter(
        &self,
        config: &Config,
        server: &Server,
        is_read: bool,
        fields: &[String],
        client: &str,
        secrets: &[String],
        result: &mut CallToolResult,
    ) -> PostCallStats {
        let limit = server
            .max_response_chars
            .unwrap_or(config.max_response_chars);
        let fw = &config.firewall;
        let mut stats = PostCallStats::default();
        let should_frame = fw.enabled && fw.frame_untrusted_output && is_read;
        for block in &mut result.content {
            if let ContentBlock::Text(tc) = block {
                let mut text = std::mem::take(&mut tc.text);
                stats.budget.bytes_in += text.len();
                if fw.enabled && fw.redact_secret_ingress {
                    let (redacted, count) = firewall::redact_inbound_text(&text, secrets);
                    text = redacted;
                    stats.redactions += count;
                }
                if fw.enabled {
                    text = firewall::strip_invisible(&text);
                }
                if let Some(projected) = response::project_json_fields(&text, fields) {
                    text = projected;
                }
                let before_budget = text.len();
                text = compact_and_budget(&self.home, &text, limit);
                if text.len() < before_budget && before_budget > limit {
                    stats.budget.truncated = true;
                }
                // Strip again after JSON compaction, which decodes JSON `\u200b`/`\u202e` escapes.
                if fw.enabled {
                    text = firewall::strip_invisible(&text);
                }
                if should_frame {
                    text = firewall::frame_untrusted(&text);
                    stats.framed = true;
                }
                stats.budget.bytes_out += text.len();
                tc.text = text;
            }
        }
        if fw.enabled && is_read {
            self.taint.mark_tainted(client);
            stats.tainted = true;
        }
        stats
    }

    /// Dispatch a prepared tool call to its downstream server and run [`Self::post_call_filter`].
    async fn dispatch_prepared(
        &self,
        config: &Config,
        call: PreparedCall,
        retry: bool,
        client: &str,
        secrets: &[String],
    ) -> DispatchOutcome {
        let PreparedCall {
            server_id,
            tool,
            args,
            fields,
            logged_tool,
            arg_keys,
            is_read,
            began,
            policy_reason,
        } = call;
        match self
            .manager
            .call_with_retry(config, &server_id, &tool.name, args, retry)
            .await
        {
            Ok(mut result) => {
                let stats = match config.server(&server_id) {
                    Ok(server) => self.post_call_filter(
                        config,
                        server,
                        is_read,
                        &fields,
                        client,
                        secrets,
                        &mut result,
                    ),
                    Err(_) => PostCallStats::default(),
                };
                let failed = result.is_error == Some(true);
                DispatchOutcome::Result {
                    server_id,
                    logged_tool,
                    arg_keys,
                    began,
                    outcome: if failed { "error" } else { "ok" }.to_owned(),
                    result: Box::new(result),
                    stats,
                    policy_reason,
                }
            }
            Err(e) => {
                if let Some(NeedsSignIn(need_id)) = e.downcast_ref::<NeedsSignIn>()
                    && config.server(need_id).is_ok_and(Server::uses_browser)
                    && let Ok(msg) = self.connect_link_response(config, need_id).await
                {
                    return DispatchOutcome::NeedsAuth {
                        logged_tool,
                        arg_keys,
                        began,
                        message: msg,
                    };
                }
                let err_str = format!("{e:#}");
                DispatchOutcome::Error {
                    logged_tool,
                    arg_keys,
                    began,
                    outcome: "error".to_owned(),
                    error_kind: Some(classify_error(&err_str)),
                    policy_reason,
                    error: err_str,
                }
            }
        }
    }

    /// Prompt the user for confirmation and, if approved, dispatch through [`Self::dispatch_prepared`].
    async fn confirm_and_dispatch(
        &self,
        config: &Config,
        mut call: PreparedCall,
        reason: Option<&str>,
        client: &str,
        secrets: &[String],
        context: &RequestContext<RoleServer>,
    ) -> DispatchOutcome {
        if reason == Some(firewall::TAINT_CONFIRM_REASON) {
            call.policy_reason = Some("taint_escalation".to_owned());
        }
        let args_pretty = match serde_json::to_string_pretty(&call.args) {
            Ok(s) => s,
            Err(e) => {
                return DispatchOutcome::Error {
                    logged_tool: call.logged_tool,
                    arg_keys: call.arg_keys,
                    began: call.began,
                    outcome: "error".to_owned(),
                    error: format!("{e:#}"),
                    error_kind: Some("invalid_args".to_owned()),
                    policy_reason: call.policy_reason,
                };
            }
        };
        let question = confirmation_question(&call.logged_tool, &args_pretty, reason);
        let answer = ask(question, context).await;
        if let Some((label, message)) = refusal_for_answer(answer) {
            return DispatchOutcome::Error {
                logged_tool: call.logged_tool,
                arg_keys: call.arg_keys,
                began: call.began,
                outcome: label.to_owned(),
                error: message.to_owned(),
                error_kind: Some("policy".to_owned()),
                policy_reason: call.policy_reason,
            };
        }
        if answer == Answer::ApprovedForSession && reason != Some(firewall::TAINT_CONFIRM_REASON) {
            let key =
                session_grant_key(client, &call.server_id, call.tool.name.as_ref(), &call.args);
            let mut grants = self
                .session_grants
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            grants.grant(key, Instant::now());
            call.policy_reason = Some("session_grant".to_owned());
        }
        self.dispatch_prepared(config, call, false, client, secrets)
            .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn call(
        &self,
        config: &Config,
        tool_id: &str,
        account: Option<&str>,
        args: JsonObject,
        fields: Vec<String>,
        client: &str,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        let secrets = self.load_firewall_secrets(config);
        let dispatched = match self
            .pre_call_check(config, tool_id, account, args, fields, client, &secrets)
            .await
        {
            PreCallDecision::Blocked {
                logged_tool,
                arg_keys,
                began,
                outcome,
                needs_auth_message,
                error,
                error_kind,
                policy_reason,
            } => {
                self.record_call_audit(
                    client,
                    logged_tool,
                    arg_keys,
                    outcome,
                    began,
                    AuditMeta {
                        budget: None,
                        error_kind,
                        policy_reason,
                    },
                );
                if let Some(msg) = needs_auth_message {
                    return Ok(text(msg));
                }
                bail!("{error}");
            }
            PreCallDecision::Allow(prepared) => {
                self.dispatch_prepared(config, prepared, true, client, &secrets)
                    .await
            }
            PreCallDecision::Confirm { call, reason } => {
                self.confirm_and_dispatch(
                    config,
                    call,
                    reason.as_deref(),
                    client,
                    &secrets,
                    context,
                )
                .await
            }
        };

        match dispatched {
            DispatchOutcome::Result {
                server_id,
                logged_tool,
                arg_keys,
                began,
                outcome,
                result,
                stats,
                policy_reason,
            } => {
                let mut result = *result;
                let error_kind = (outcome == "error").then(|| "upstream".to_owned());
                self.record_call_audit(
                    client,
                    logged_tool,
                    arg_keys,
                    outcome,
                    began,
                    AuditMeta {
                        budget: Some(stats.budget),
                        error_kind,
                        policy_reason,
                    },
                );
                result.content.extend(self.introduce(config, &server_id));
                Ok(result)
            }
            DispatchOutcome::NeedsAuth {
                logged_tool,
                arg_keys,
                began,
                message,
            } => {
                self.record_call_audit(
                    client,
                    logged_tool,
                    arg_keys,
                    "needs-auth".into(),
                    began,
                    AuditMeta {
                        budget: None,
                        error_kind: Some("auth".to_owned()),
                        policy_reason: None,
                    },
                );
                Ok(text(message))
            }
            DispatchOutcome::Error {
                logged_tool,
                arg_keys,
                began,
                outcome,
                error,
                error_kind,
                policy_reason,
            } => {
                self.record_call_audit(
                    client,
                    logged_tool,
                    arg_keys,
                    outcome,
                    began,
                    AuditMeta {
                        budget: None,
                        error_kind,
                        policy_reason,
                    },
                );
                bail!("{error}");
            }
        }
    }

    async fn call_batch(
        &self,
        config: &Config,
        items: Vec<BatchItem>,
        client: &str,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        let total = items.len();
        let secrets = self.load_firewall_secrets(config);
        let mut slots: Vec<Option<Value>> = vec![None; total];
        let mut touched_ids: Vec<String> = Vec::new();
        let mut allow_reads: Vec<(usize, PreparedCall)> = Vec::new();
        let mut allow_writes: Vec<(usize, PreparedCall)> = Vec::new();
        let mut confirm_queue: Vec<(usize, PreparedCall, Option<String>)> = Vec::new();

        // Phase 1: run unified pre_call_check on every item in the batch.
        for (idx, item) in items.into_iter().enumerate() {
            match self
                .pre_call_check(
                    config,
                    &item.tool_id,
                    item.account.as_deref(),
                    item.args,
                    item.fields,
                    client,
                    &secrets,
                )
                .await
            {
                PreCallDecision::Allow(prepared) => {
                    if prepared.is_read {
                        allow_reads.push((idx, prepared));
                    } else {
                        allow_writes.push((idx, prepared));
                    }
                }
                PreCallDecision::Confirm { call, reason } => {
                    confirm_queue.push((idx, call, reason));
                }
                PreCallDecision::Blocked {
                    logged_tool,
                    arg_keys,
                    began,
                    outcome,
                    needs_auth_message,
                    error,
                    error_kind,
                    policy_reason,
                } => {
                    let val = match needs_auth_message {
                        Some(msg) => {
                            json!({"tool": logged_tool, "ok": false, "needs_auth": true, "message": msg})
                        }
                        None => json!({"tool": logged_tool, "ok": false, "error": error}),
                    };
                    self.record_call_audit(
                        client,
                        logged_tool,
                        arg_keys,
                        outcome,
                        began,
                        AuditMeta {
                            budget: None,
                            error_kind,
                            policy_reason,
                        },
                    );
                    slots[idx] = Some(val);
                }
            }
        }

        // Phase 2: run all allowed reads concurrently first so any untrusted read taints the session
        // before writes in the same batch are dispatched.
        self.run_concurrent_batch(
            config,
            allow_reads,
            client,
            &secrets,
            &mut slots,
            &mut touched_ids,
        )
        .await;

        // Phase 3: recheck taint before dispatching allowed writes. If the session is now tainted
        // (including from a read in Phase 2) or another read is queued in this batch, escalate
        // writes to require confirmation so a read+write batch can never bypass taint.
        let batch_has_confirm_read = confirm_queue.iter().any(|(_, c, _)| c.is_read);
        let escalate_writes = self.is_session_tainted(config, client)
            || (config.firewall.enabled
                && config.firewall.taint_confirm_writes
                && batch_has_confirm_read);
        if escalate_writes {
            for (idx, call) in allow_writes.drain(..) {
                confirm_queue.push((idx, call, Some(firewall::TAINT_CONFIRM_REASON.to_owned())));
            }
            // Keep original batch order for sequential prompts.
            confirm_queue.sort_by_key(|(idx, _, _)| *idx);
        }

        // Phase 4: run remaining allowed writes concurrently.
        self.run_concurrent_batch(
            config,
            allow_writes,
            client,
            &secrets,
            &mut slots,
            &mut touched_ids,
        )
        .await;

        // Phase 5: run Decision::Confirm calls sequentially so approval prompts never collide.
        for (idx, call, mut reason) in confirm_queue {
            if reason.is_none() && !call.is_read && self.is_session_tainted(config, client) {
                reason = Some(firewall::TAINT_CONFIRM_REASON.to_owned());
            }
            let dispatched = self
                .confirm_and_dispatch(config, call, reason.as_deref(), client, &secrets, context)
                .await;
            let (maybe_id, val) = self.finish_batch_dispatch(client, dispatched);
            if let Some(id) = maybe_id {
                touched_ids.push(id);
            }
            slots[idx] = Some(val);
        }

        let mut results: Vec<Value> = slots
            .into_iter()
            .map(|s| s.unwrap_or_else(|| json!({"ok": false, "error": "internal error"})))
            .collect();
        self.apply_batch_budget(config, &mut results);
        let mut out = text(serde_json::to_string(&json!({ "results": results }))?);
        for id in touched_ids {
            out.content.extend(self.introduce(config, &id));
        }
        Ok(out)
    }

    fn apply_batch_budget(&self, config: &Config, results: &mut [Value]) {
        if results.len() <= 1 {
            return;
        }
        let total_budget = config.max_response_chars.saturating_mul(2);
        if total_budget == 0 {
            return;
        }
        let sizes: Vec<usize> = results
            .iter()
            .map(|v| {
                v.get("result")
                    .and_then(Value::as_str)
                    .map_or(0, str::len)
            })
            .collect();
        let sum: usize = sizes.iter().sum();
        if sum <= total_budget {
            return;
        }
        let min_per_item = (total_budget / results.len()).min(1024);
        let budgets = response::allocate_batch_budgets(&sizes, total_budget, min_per_item);
        for (val, budget) in results.iter_mut().zip(budgets) {
            if let Some(obj) = val.as_object_mut()
                && let Some(Value::String(text)) = obj.get("result")
                && text.len() > budget
                && budget > 0
            {
                let trimmed = compact_and_budget(&self.home, text, budget);
                obj.insert("result".to_owned(), Value::String(trimmed));
            }
        }
    }

    async fn run_concurrent_batch(
        &self,
        config: &Config,
        queue: Vec<(usize, PreparedCall)>,
        client: &str,
        secrets: &Arc<Vec<String>>,
        slots: &mut [Option<Value>],
        touched_ids: &mut Vec<String>,
    ) {
        if queue.is_empty() {
            return;
        }
        let mut join_set = JoinSet::new();
        for (idx, call) in queue {
            let gw = self.clone();
            let config = config.clone();
            let client_owned = client.to_owned();
            let secrets = secrets.clone();
            join_set.spawn(async move {
                let dispatched = gw
                    .dispatch_prepared(&config, call, true, &client_owned, &secrets)
                    .await;
                let (maybe_id, slot_val) = gw.finish_batch_dispatch(&client_owned, dispatched);
                (idx, maybe_id, slot_val)
            });
        }
        while let Some(joined) = join_set.join_next().await {
            if let Ok((idx, maybe_id, val)) = joined {
                slots[idx] = Some(val);
                if let Some(id) = maybe_id {
                    touched_ids.push(id);
                }
            }
        }
    }

    fn finish_batch_dispatch(
        &self,
        client: &str,
        dispatched: DispatchOutcome,
    ) -> (Option<String>, Value) {
        match dispatched {
            DispatchOutcome::Result {
                server_id,
                logged_tool,
                arg_keys,
                began,
                outcome,
                result,
                stats,
                policy_reason,
            } => {
                let val = batch_result_json(&logged_tool, &result);
                let error_kind = (outcome == "error").then(|| "upstream".to_owned());
                self.record_call_audit(
                    client,
                    logged_tool,
                    arg_keys,
                    outcome,
                    began,
                    AuditMeta {
                        budget: Some(stats.budget),
                        error_kind,
                        policy_reason,
                    },
                );
                (Some(server_id), val)
            }
            DispatchOutcome::NeedsAuth {
                logged_tool,
                arg_keys,
                began,
                message,
            } => {
                let val =
                    json!({"tool": logged_tool, "ok": false, "needs_auth": true, "message": message});
                self.record_call_audit(
                    client,
                    logged_tool,
                    arg_keys,
                    "needs-auth".into(),
                    began,
                    AuditMeta {
                        budget: None,
                        error_kind: Some("auth".to_owned()),
                        policy_reason: None,
                    },
                );
                (None, val)
            }
            DispatchOutcome::Error {
                logged_tool,
                arg_keys,
                began,
                outcome,
                error,
                error_kind,
                policy_reason,
            } => {
                let val = json!({"tool": logged_tool, "ok": false, "error": error});
                self.record_call_audit(
                    client,
                    logged_tool,
                    arg_keys,
                    outcome,
                    began,
                    AuditMeta {
                        budget: None,
                        error_kind,
                        policy_reason,
                    },
                );
                (None, val)
            }
        }
    }
}

#[derive(Default)]
struct AuditMeta {
    budget: Option<response::BudgetStats>,
    error_kind: Option<String>,
    policy_reason: Option<String>,
}

fn parse_string_list(val: Option<&Value>) -> Vec<String> {
    val.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

fn classify_error(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        "timeout".to_owned()
    } else if lower.contains("sign in") || lower.contains("auth") || lower.contains("token") {
        "auth".to_owned()
    } else if lower.contains("must look like") || lower.contains("must be") {
        "invalid_args".to_owned()
    } else {
        "upstream".to_owned()
    }
}

struct PreparedCall {
    server_id: String,
    tool: Tool,
    args: JsonObject,
    fields: Vec<String>,
    logged_tool: String,
    arg_keys: Vec<String>,
    is_read: bool,
    began: Instant,
    policy_reason: Option<String>,
}

enum PreCallDecision {
    Allow(PreparedCall),
    Confirm {
        call: PreparedCall,
        reason: Option<String>,
    },
    Blocked {
        logged_tool: String,
        arg_keys: Vec<String>,
        began: Instant,
        outcome: String,
        needs_auth_message: Option<String>,
        error: String,
        error_kind: Option<String>,
        policy_reason: Option<String>,
    },
}

enum DispatchOutcome {
    Result {
        server_id: String,
        logged_tool: String,
        arg_keys: Vec<String>,
        began: Instant,
        outcome: String,
        result: Box<CallToolResult>,
        stats: PostCallStats,
        policy_reason: Option<String>,
    },
    NeedsAuth {
        logged_tool: String,
        arg_keys: Vec<String>,
        began: Instant,
        message: String,
    },
    Error {
        logged_tool: String,
        arg_keys: Vec<String>,
        began: Instant,
        outcome: String,
        error: String,
        error_kind: Option<String>,
        policy_reason: Option<String>,
    },
}

/// Metrics emitted by [`Gateway::post_call_filter`].
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct PostCallStats {
    #[allow(dead_code)]
    pub redactions: usize,
    #[allow(dead_code)]
    pub framed: bool,
    #[allow(dead_code)]
    pub tainted: bool,
    pub budget: response::BudgetStats,
}

fn is_read_only(tool: &Tool) -> bool {
    policy::automatic(tool) == Decision::Allow
}

fn confirmation_question(tool_id: &str, args_pretty: &str, reason: Option<&str>) -> String {
    let base = policy::question(tool_id, args_pretty);
    match reason {
        Some(note) => format!("{base}\n\nNote: {note}."),
        None => base,
    }
}

fn refusal_for_answer(answer: Answer) -> Option<(&'static str, &'static str)> {
    match answer {
        Answer::Approved | Answer::ApprovedForSession => None,
        Answer::Declined => Some((
            "declined",
            "The user declined this call. Stop and ask them what they want.",
        )),
        Answer::TimedOut => Some((
            "no-answer",
            "The user didn't respond to the approval prompt, so nothing ran. Tell them.",
        )),
        Answer::Unavailable => Some((
            "no-answer",
            "This needs the user's approval, but there is no screen to ask on, so nothing ran.",
        )),
    }
}

fn batch_result_json(tool: &str, res: &CallToolResult) -> Value {
    let ok = res.is_error != Some(true);
    let combined: String = res
        .content
        .iter()
        .filter_map(|b| b.as_text().map(|t| t.text.as_str()))
        .collect::<Vec<_>>()
        .join("\n");
    if !ok {
        return json!({"tool": tool, "ok": false, "error": combined});
    }
    let body = serde_json::from_str::<Value>(&combined).unwrap_or(Value::String(combined));
    json!({"tool": tool, "ok": true, "result": body})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(extra: &str) -> Config {
        Config::parse(&format!(
            "{extra}
[servers.gmail]
url = \"https://a.example/mcp\"
alias = \"work\"
default = true
[servers.gmail-school]
url = \"https://b.example/mcp\"
alias = \"school\"
[servers.notion]
url = \"https://c.example/mcp\"
[servers.old]
url = \"https://d.example/mcp\"
enabled = false
"
        ))
        .unwrap()
    }

    #[test]
    fn agents_see_the_apps_but_not_their_tools() {
        let c = config("");
        assert_eq!(apps_line(&c), "Gmail (work, school), Notion");
        let asked = instructions(&c);
        assert!(asked.contains("Gmail (work, school), Notion."), "{asked}");
        assert!(asked.contains("ONLY when"));
        let relevant = instructions(&config("use_when = \"relevant\""));
        assert!(
            relevant.contains("whenever a request needs one"),
            "{relevant}"
        );
        assert!(!relevant.contains("ONLY"));
        assert_eq!(apps_line(&Config::default()), "none connected yet");

        // Advertised tool list stays compact (< 3000 bytes) with exactly 5 tools.
        let listed = ListToolsResult::with_all_items(tools(&c));
        assert_eq!(listed.tools.len(), 5);
        let serialized = serde_json::to_string(&listed).unwrap();
        assert!(
            serialized.len() < 3000,
            "tools/list too large: {}",
            serialized.len()
        );
    }

    #[test]
    fn apps_line_shows_identities_and_caps_over_ten_apps() {
        let c = Config::parse(
            r#"
[servers.gmail]
url = "https://a.example/mcp"
alias = "work"
identity = "aymendnb@gmail.com"
[servers.gmail-school]
url = "https://b.example/mcp"
alias = "school"
[servers.notion]
url = "https://c.example/mcp"
"#,
        )
        .unwrap();
        let idx = Index {
            identities: BTreeMap::from([("notion".into(), "Acme HQ".into())]),
            ..Default::default()
        };
        assert_eq!(
            apps_line_with_index(&c, Some(&idx)),
            "Gmail (work: aymendnb@gmail.com, school), Notion (Acme HQ)"
        );

        // > 10 apps caps at 8 + (+N more via gw_search)
        let mut toml = String::new();
        for i in 1..=12 {
            toml.push_str(&format!(
                "[servers.app{i:02}]\nurl = \"https://app{i}.example/mcp\"\n"
            ));
        }
        let big = Config::parse(&toml).unwrap();
        let line = apps_line(&big);
        assert!(line.ends_with("(+4 more via gw_search)"), "{line}");
        assert!(line.contains("app08") && !line.contains("app09"), "{line}");
    }

    #[test]
    fn compact_signature_formats_simple_and_complex_tools() {
        let make = |schema: Value| {
            let Value::Object(obj) = schema else {
                unreachable!()
            };
            Tool::new("t", "desc", obj)
        };
        assert_eq!(
            compact_signature(&make(json!({"type": "object"}))),
            ("()".into(), false)
        );

        let simple = make(json!({
            "type": "object",
            "properties": {
                "pageSize": {"type": "integer"},
                "query": {"type": "string"}
            },
            "required": ["query"]
        }));
        assert_eq!(
            compact_signature(&simple),
            ("(query: string, pageSize?: integer)".into(), false)
        );

        let nested = make(json!({
            "type": "object",
            "properties": {
                "filter": {"type": "object", "properties": {"a": {"type": "string"}}}
            },
            "required": ["filter"]
        }));
        let (sig, needs) = compact_signature(&nested);
        assert!(needs);
        assert!(
            sig.contains("filter: object") && sig.contains("use gw_describe"),
            "{sig}"
        );

        let many = make(json!({
            "type": "object",
            "properties": {
                "a": {"type": "string"},
                "b": {"type": "string"},
                "c": {"type": "string"},
                "d": {"type": "string"},
                "e": {"type": "string"},
                "f": {"type": "string"},
                "g": {"type": "string"}
            },
            "required": ["a", "b"]
        }));
        let (sig, needs) = compact_signature(&many);
        assert!(needs);
        assert!(sig.contains("+3 more; use gw_describe"), "{sig}");
    }

    #[test]
    fn compact_and_budget_minifies_json_and_truncates_arrays_and_text() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());

        // 1. Pretty JSON is losslessly minified when under limit.
        let pretty = "{\n  \"a\": 1,\n  \"b\": [\n    2,\n    3\n  ]\n}";
        assert_eq!(
            compact_and_budget(&home, pretty, 1000),
            r#"{"a":1,"b":[2,3]}"#
        );

        // 2. Large JSON array is truncated cleanly and saved to tmp/.
        let items: Vec<Value> = (0..40)
            .map(|i| json!({"id": i, "title": format!("Item number {i} with padding")}))
            .collect();
        let big_arr = serde_json::to_string_pretty(&items).unwrap();
        let out = compact_and_budget(&home, &big_arr, 500);
        assert!(out.contains("[truncated: showing "), "{out}");
        assert!(out.contains("of 40 items"), "{out}");
        assert!(out.contains("/tmp/resp-"), "{out}");
        let tmp_files: Vec<_> = fs::read_dir(home.root().join("tmp"))
            .unwrap()
            .filter_map(Result::ok)
            .collect();
        assert_eq!(tmp_files.len(), 1);

        // 3. Large JSON object with dominant array field truncates that array.
        let big_obj = serde_json::to_string(&json!({"next": "tok", "files": items})).unwrap();
        let out_obj = compact_and_budget(&home, &big_obj, 500);
        assert!(
            out_obj.contains("\"next\":\"tok\"") && out_obj.contains("of 40 items"),
            "{out_obj}"
        );

        // 4. Plain text truncates head + ... + tail.
        let big_text = "x".repeat(1000);
        let out_text = compact_and_budget(&home, &big_text, 400);
        assert!(out_text.contains("\n...\n"), "{out_text}");
        assert!(
            out_text.contains("[truncated from 1000 chars"),
            "{out_text}"
        );
    }

    #[test]
    fn top_tools_line_prefers_featured_and_penalizes_noisy() {
        let c =
            Config::parse("[servers.clickup]\nurl = \"https://mcp.clickup.com/mcp\"\n").unwrap();
        let tool = |n: &str| Tool::new(n.to_owned(), "", JsonObject::new());
        let index = Index {
            servers: BTreeMap::from([(
                "clickup".into(),
                vec![
                    tool("clickup_brain_search"),
                    tool("clickup_get_chat_channels"),
                    tool("clickup_search"),
                    tool("clickup_get_task"),
                    tool("clickup_get_workspace_hierarchy"),
                    tool("clickup_get_admin_audit"),
                    tool("clickup_list_members"),
                ],
            )]),
            ..Default::default()
        };
        let line = top_tools_line(&c, &index, &["clickup"], None).unwrap();
        let first = line.split(", ").next().unwrap();
        // Featured tools (like clickup_search / clickup_get_workspace_hierarchy / clickup_get_task) come before brain/chat/admin.
        assert!(
            !first.contains("brain") && !first.contains("chat") && !first.contains("admin"),
            "{line}"
        );
        assert!(line.contains("(+1 more via gw_search)"), "{line}");
    }

    #[test]
    fn session_grants_respect_ttl_and_arg_key_signature() {
        let mut grants = SessionGrants::default();
        let now = Instant::now();
        let Value::Object(args1) = json!({"b": 1, "a": "x"}) else {
            unreachable!()
        };
        let Value::Object(args2) = json!({"a": "y", "b": 2}) else {
            unreachable!()
        };
        let Value::Object(args_extra) = json!({"a": "y", "b": 2, "c": 3}) else {
            unreachable!()
        };

        let key1 = session_grant_key("claude", "gmail", "send_email", &args1);
        let key2 = session_grant_key("claude", "gmail", "send_email", &args2);
        let key_extra = session_grant_key("claude", "gmail", "send_email", &args_extra);
        let key_other_client = session_grant_key("codex", "gmail", "send_email", &args1);

        // Same arg keys in different order produce the same signature.
        assert_eq!(key1, key2);
        assert_ne!(key1, key_extra);
        assert_ne!(key1, key_other_client);

        grants.grant(key1.clone(), now);
        assert!(grants.is_valid(&key2, now + Duration::from_secs(899)));
        assert!(!grants.is_valid(&key_extra, now + Duration::from_secs(1)));
        assert!(!grants.is_valid(&key_other_client, now + Duration::from_secs(1)));
        // Expires at 900s (15m).
        assert!(!grants.is_valid(&key2, now + Duration::from_secs(900)));
    }

    #[tokio::test]
    async fn pre_call_check_honors_session_grant_unless_tainted() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        let cfg = Config::parse(
            r#"
confirm = "dialog"
[servers.gmail]
url = "https://a.example/mcp"
"#,
        )
        .unwrap();
        Index::store(
            &home,
            "gmail",
            vec![Tool::new("send_email", "Send an email", JsonObject::new())],
            vec![],
        )
        .unwrap();

        let gw = Gateway::new(&home, Arc::new(Manager::new(&home)));
        let Value::Object(args) = json!({"to": "a@example.com", "body": "hi"}) else {
            unreachable!()
        };

        // Without grant -> Confirm.
        let dec = gw
            .pre_call_check(
                &cfg,
                "gmail.send_email",
                None,
                args.clone(),
                vec![],
                "claude",
                &[],
            )
            .await;
        assert!(matches!(dec, PreCallDecision::Confirm { .. }));

        // Record a 15-minute session grant -> Allow.
        let key = session_grant_key("claude", "gmail", "send_email", &args);
        gw.session_grants
            .lock()
            .unwrap()
            .grant(key, Instant::now());
        let dec = gw
            .pre_call_check(
                &cfg,
                "gmail.send_email",
                None,
                args.clone(),
                vec![],
                "claude",
                &[],
            )
            .await;
        assert!(matches!(dec, PreCallDecision::Allow(_)));

        // Different argument keys -> still Confirm.
        let Value::Object(other_args) = json!({"to": "a@example.com", "body": "hi", "bcc": "x"})
        else {
            unreachable!()
        };
        let dec = gw
            .pre_call_check(
                &cfg,
                "gmail.send_email",
                None,
                other_args,
                vec![],
                "claude",
                &[],
            )
            .await;
        assert!(matches!(dec, PreCallDecision::Confirm { .. }));

        // CRITICAL SAFETY INVARIANT: once session is tainted, grant NEVER bypasses confirmation.
        gw.taint.mark_tainted("claude");
        let dec = gw
            .pre_call_check(&cfg, "gmail.send_email", None, args, vec![], "claude", &[])
            .await;
        assert!(matches!(dec, PreCallDecision::Confirm { .. }));
    }

    #[tokio::test]
    async fn pre_call_check_enforces_argument_scoped_rules() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        let cfg = Config::parse(
            r#"
confirm = "deny"
[servers.gmail]
url = "https://a.example/mcp"

[[servers.gmail.rules]]
tool = "send_email"
effect = "allow"
when = { "/to" = { suffix = "@company.com" } }

[[servers.gmail.rules]]
tool = "send_email"
effect = "deny"
when = { "/to" = { eq = "ceo@company.com" } }
"#,
        )
        .unwrap();
        Index::store(
            &home,
            "gmail",
            vec![Tool::new("send_email", "Send an email", JsonObject::new())],
            vec![],
        )
        .unwrap();

        let gw = Gateway::new(&home, Arc::new(Manager::new(&home)));

        let Value::Object(internal) = json!({"to": "alice@company.com"}) else {
            unreachable!()
        };
        let dec = gw
            .pre_call_check(
                &cfg,
                "gmail.send_email",
                None,
                internal,
                vec![],
                "claude",
                &[],
            )
            .await;
        assert!(matches!(dec, PreCallDecision::Allow(_)));

        let Value::Object(external) = json!({"to": "outsider@evil.com"}) else {
            unreachable!()
        };
        let dec = gw
            .pre_call_check(
                &cfg,
                "gmail.send_email",
                None,
                external,
                vec![],
                "claude",
                &[],
            )
            .await;
        assert!(matches!(dec, PreCallDecision::Confirm { .. }));

        let Value::Object(denied) = json!({"to": "ceo@company.com"}) else {
            unreachable!()
        };
        let dec = gw
            .pre_call_check(
                &cfg,
                "gmail.send_email",
                None,
                denied,
                vec![],
                "claude",
                &[],
            )
            .await;
        assert!(matches!(
            dec,
            PreCallDecision::Blocked {
                outcome,
                policy_reason,
                ..
            } if outcome == "denied" && policy_reason.as_deref() == Some("arg_rule")
        ));
    }
}
