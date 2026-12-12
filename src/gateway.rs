//! The MCP server clients see: five small tools, whatever is behind them.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ElicitRequestParams,
    ElicitationAction, ElicitationSchema, ErrorData, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use serde_json::{Value, json};

use crate::config::{Config, UseWhen};
use crate::downstream::Manager;
use crate::home::GwHome;
use crate::human::{self, Answer};
use crate::index::Index;
use crate::policy::{self, Decision};
use crate::vault::Vault;
use crate::{accounts, audit, catalog, skills};

/// A tool that is blocked, reported to agents as missing.
#[derive(Debug)]
struct Hidden(String);

impl std::fmt::Display for Hidden {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Hidden {}

/// The person's apps in a few words: `Gmail (work, school), Notion`. Agents see this
/// before they call anything, so it stays short: no tools, no skills.
pub(crate) fn apps_line(config: &Config) -> String {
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
        if list.len() < 2 {
            out.push(title);
            continue;
        }
        let names: Vec<&str> = list
            .iter()
            .map(|a| config.servers[*a].alias.as_deref().unwrap_or(a))
            .collect();
        out.push(format!("{title} ({})", names.join(", ")));
    }
    match out.is_empty() {
        true => "none connected yet".into(),
        false => out.join(", "),
    }
}

/// Up to a handful of key tool names for an app, so `gw_skills` gives an immediate
/// sense of what the app can do without dumping full schemas.
fn top_tools_line(config: &Config, index: &Index, accounts: &[&str]) -> Option<String> {
    const LIMIT: usize = 6;
    let (id, tools) = accounts
        .iter()
        .find_map(|id| index.servers.get(*id).map(|t| (*id, t)))?;
    let server = config.servers.get(id)?;
    let mut usable: Vec<(u8, usize, &str)> = tools
        .iter()
        .enumerate()
        .filter_map(|(i, tool)| {
            let decision = policy::decide(config.confirm, server, tool);
            if decision == Decision::Deny {
                return None;
            }
            let lower = tool.name.to_ascii_lowercase();
            let common = [
                "search", "list", "get", "read", "find", "fetch", "create", "send", "add",
                "update", "post",
            ]
            .iter()
            .any(|v| lower.contains(v));
            let rank = match (decision, common) {
                (Decision::Allow, true) => 0,
                (Decision::Allow, false) => 1,
                (Decision::Confirm, true) => 2,
                (Decision::Confirm, false) => 3,
                (Decision::Deny, _) => unreachable!(),
            };
            Some((rank, i, tool.name.as_ref()))
        })
        .collect();
    if usable.is_empty() {
        return None;
    }
    usable.sort_by_key(|&(rank, idx, _)| (rank, idx));
    let total = usable.len();
    let names: Vec<&str> = usable.into_iter().take(LIMIT).map(|(_, _, n)| n).collect();
    let mut line = names.join(", ");
    if total > LIMIT {
        line.push_str(&format!(" (+{} more via gw_search)", total - LIMIT));
    }
    Some(line)
}

fn instructions(config: &Config) -> String {
    let apps = apps_line(config);
    let how = "gw_skill opens an app (the user's notes and its skills), then gw_search and \
gw_call. To add or fix an app, run `gw guide` in a shell.";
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

#[derive(Clone)]
pub struct Gateway {
    home: GwHome,
    pub manager: Arc<Manager>,
    /// Apps whose notes this client has been given.
    introduced: Arc<Mutex<HashSet<String>>>,
}

fn tools(config: &Config) -> Vec<Tool> {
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
    let account = json!({"type": "string", "description": "Which account, when the app has several: its alias or id. Leave out for the default."});
    let apps = apps_line(config);
    let skills = match config.use_when {
        UseWhen::Asked => {
            format!("Only when the user asks for gw. Lists their apps ({apps}) and general skills.")
        }
        UseWhen::Relevant => format!(
            "Lists the user's apps ({apps}) and general skills. Start here when a request needs one."
        ),
    };
    vec![
        tool(
            "gw_skills",
            skills.into(),
            json!({"type": "object", "properties": {}}),
            true,
        ),
        tool(
            "gw_skill",
            "Open an app (`notion`) before using it: the user's notes and its skills. Or read a skill (`notion/meeting-prep`).".into(),
            json!({"type": "object", "properties": {"name": text}, "required": ["name"]}),
            true,
        ),
        tool(
            "gw_search",
            "Find tools by keywords. Returns ids like `service.tool`. With only `service`, lists its tools.".into(),
            json!({"type": "object", "properties": {"query": text, "service": text}}),
            true,
        ),
        tool(
            "gw_describe",
            "Get a tool's description and argument schema.".into(),
            json!({"type": "object", "properties": {"tool": text, "account": account}, "required": ["tool"]}),
            true,
        ),
        tool(
            "gw_call",
            "Call a tool. The user may be asked to approve it on screen; if they decline, stop.".into(),
            json!({"type": "object", "properties": {
                "tool": {"type": "string", "description": "service.tool"},
                "account": account,
                "args": {"type": "object"}
            }, "required": ["tool"]}),
            false,
        ),
    ]
}

impl ServerHandler for Gateway {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("gw", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions(&Config::load(&self.home).unwrap_or_default()))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let config = Config::load(&self.home).unwrap_or_default();
        Ok(ListToolsResult::with_all_items(tools(&config)))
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

fn text(s: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s)])
}

/// Ask the person at this machine or, where there is no screen, through their AI client.
async fn ask(question: String, context: &RequestContext<RoleServer>) -> Answer {
    let shown = question.clone();
    let answer = tokio::task::spawn_blocking(move || human::approve(&shown)).await;
    let answer = answer.unwrap_or(Answer::Unavailable);
    let client_can_ask = context
        .client_capabilities()
        .is_some_and(|c| c.elicitation.is_some());
    if answer != Answer::Unavailable || !client_can_ask {
        return answer;
    }
    let Ok(schema) = ElicitationSchema::builder().build() else {
        return answer;
    };
    let request = ElicitRequestParams::FormElicitationParams {
        meta: None,
        message: question,
        requested_schema: schema,
    };
    match context
        .peer
        .create_elicitation(request)
        .await
        .map(|r| r.action)
    {
        Ok(ElicitationAction::Accept) => Answer::Approved,
        Ok(_) => Answer::Declined,
        Err(_) => Answer::Unavailable,
    }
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
            "gw_skills" => Ok(text(self.overview(&config))),
            "gw_skill" => Ok(text(self.skill(&config, need("name")?).await?)),
            "gw_search" => self.search(&config, string(args, "query"), string(args, "service")),
            "gw_describe" => {
                self.describe(&config, need("tool")?, string(args, "account"))
                    .await
            }
            "gw_call" => {
                // Some models send the object as a JSON string.
                let call_args = match args.get("args") {
                    None | Some(Value::Null) => JsonObject::new(),
                    Some(Value::Object(o)) => o.clone(),
                    Some(Value::String(s)) if s.trim().is_empty() => JsonObject::new(),
                    Some(Value::String(s)) => {
                        serde_json::from_str(s).context("`args` must be a JSON object")?
                    }
                    Some(_) => bail!("`args` must be an object"),
                };
                let account = string(args, "account");
                self.call(&config, need("tool")?, account, call_args, client, context)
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
        }
    }

    /// The same gateway for another client.
    pub fn for_client(&self) -> Self {
        Self::new(&self.home, self.manager.clone())
    }

    /// Apps that won't work right now, and why. Starts nothing.
    fn problems(&self, config: &Config, index: &Index) -> BTreeMap<String, String> {
        let vault = Vault::open(&self.home).ok();
        let secrets = vault.as_ref().map(|v| &v.data.secrets);
        config
            .enabled()
            .filter_map(|(id, server)| Some((id.clone(), index.problem(id, server, secrets)?)))
            .collect()
    }

    fn overview(&self, config: &Config) -> String {
        let index = Index::load(&self.home);
        let (app_skills, general) = skills::overview(&self.home, config, &index);
        let problems = self.problems(config, &index);
        let mut out = String::from("Apps (open one with gw_skill before using it):\n");
        let status = |id: &str| match problems.get(id) {
            Some(problem) => format!(" [NOT READY: {problem}]"),
            None if !index.servers.contains_key(id) => {
                format!(" [not checked yet; `gw index {id}` makes its tools searchable]")
            }
            None => " [ready]".into(),
        };
        let mut shown: Vec<&str> = Vec::new();
        let mut several = false;
        for (id, _) in config.enabled() {
            let app = accounts::app_of(id);
            if shown.contains(&app) {
                continue;
            }
            shown.push(app);
            let about = catalog::of(id).map_or(String::new(), |a| format!(": {}", a.app.about));
            let list = accounts::of(config, app);
            if list.len() < 2 {
                out.push_str(&format!("- {id}{about}{}\n", status(id)));
            } else {
                several = true;
                out.push_str(&format!("- {app}{about}. Accounts:\n"));
                for account in &list {
                    let line = accounts::describe(config, account);
                    out.push_str(&format!("  - {line}{}\n", status(account)));
                }
            }
            if let Some(tools_line) = top_tools_line(config, &index, &list) {
                out.push_str(&format!("  tools: {tools_line}\n"));
            }
            let skill_group = app_skills
                .iter()
                .find(|a| a.name == app || a.name == *id);
            if let Some(group) = skill_group {
                let mut entries: Vec<String> = Vec::new();
                for skill in &group.skills {
                    entries.push(format!("  - {}: {}", skill.name, skill.description()));
                }
                for (name, description) in &group.offered {
                    entries.push(format!("  - {name}: {description}"));
                }
                if !entries.is_empty() {
                    out.push_str("  skills:\n");
                    for entry in entries {
                        out.push_str(&entry);
                        out.push('\n');
                    }
                }
            }
        }
        if several {
            out.push_str(
                "For an app with several accounts, call `app.tool` with `account` set to the one the user means (by alias); \
                 leave it out to use the default. With no default and nothing said, ask the user which account. \
                 Say which account you used.\n",
            );
        }
        if config.enabled().next().is_none() {
            out.push_str("(none set up yet)\n");
        }
        if !problems.is_empty() {
            out.push_str(
                "Tell the user which apps aren't ready and the command that fixes each; don't call them until it's run.\n",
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
        let app = skills::for_server(&self.home, config, &Index::load(&self.home), id);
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
            let names: Vec<String> = list.iter().map(|a| accounts::describe(config, a)).collect();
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
        let first = self.introduced.lock().unwrap().insert(id.to_owned());
        let text = first.then(|| self.introduction(config, id)).flatten()?;
        Some(ContentBlock::text(format!(
            "About {id}, from the user:\n\n{text}"
        )))
    }

    /// Open an app, or read a skill or one of its files.
    async fn skill(&self, config: &Config, name: &str) -> Result<String> {
        let servers: Vec<&str> = config.enabled().map(|(id, _)| id.as_str()).collect();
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
            self.introduced.lock().unwrap().insert(id.to_owned());
            return Ok(self.introduction(config, id).unwrap_or_else(|| {
                format!("No notes or skills for {id}. Find its tools with gw_search.")
            }));
        }
        if let Some(skill) = skills::read(&self.home, name) {
            return skill;
        }
        // One that the app itself offers.
        let mut parts = name.splitn(3, '/');
        if let (Some(id), Some(skill)) = (parts.next(), parts.next())
            && config.server(id).is_ok()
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
        bail!("no app or skill named {name} (see gw_skills)")
    }

    fn search(
        &self,
        config: &Config,
        query: Option<&str>,
        service: Option<&str>,
    ) -> Result<CallToolResult> {
        if query.is_none() && service.is_none() {
            bail!("give a `query`, a `service`, or both");
        }
        let index = Index::load(&self.home);
        let limit = if query.is_some() { 10 } else { 100 };
        let mut out = String::new();
        let mut new_apps: Vec<&str> = Vec::new();
        let mut listed: HashSet<(String, String)> = HashSet::new();
        let service = service.map(|s| accounts::app_of(s).to_owned());
        let service = service.as_deref();
        // `gmail` covers all its accounts; the index matches app names too.
        let hits = index.search(config, query.unwrap_or(""), service, usize::MAX);
        // Blocked tools are hidden: as far as agents know, they don't exist.
        let hits = hits
            .into_iter()
            .filter(|(id, tool)| {
                policy::decide(config.confirm, &config.servers[*id], tool) != Decision::Deny
            })
            .take(limit * 4);
        for (id, tool) in hits {
            // Several accounts of one app have the same tools: list them once, as `app.tool`.
            let app = accounts::app_of(id);
            let shown = if accounts::of(config, app).len() > 1 {
                app
            } else {
                id
            };
            if !listed.insert((shown.to_owned(), tool.name.to_string())) || listed.len() > limit {
                continue;
            }
            if !new_apps.contains(&id)
                && !self.introduced.lock().unwrap().contains(id)
                && self.introduction(config, id).is_some()
            {
                new_apps.push(id);
            }
            let description = tool.description.as_deref().unwrap_or("");
            let line: String = description
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect();
            let note = match policy::decide(config.confirm, &config.servers[id], tool) {
                Decision::Confirm => " [asks user]",
                Decision::Allow | Decision::Deny => "",
            };
            out.push_str(&format!("{shown}.{}{note}: {line}\n", tool.name));
        }
        if out.is_empty() {
            out.push_str("No matching tools. Try other words, or `service` alone.\n");
        }
        if !new_apps.is_empty() {
            let apps = new_apps.join("`, `");
            out.push_str(&format!(
                "Before using these, open with gw_skill: `{apps}`\n"
            ));
        }
        let problems = self.problems(config, &index);
        for (id, _) in config.enabled() {
            if service.is_some_and(|s| s != id && s != accounts::app_of(id)) {
                continue;
            }
            match problems.get(id) {
                Some(problem) => out.push_str(&format!("{id} is not ready: {problem}\n")),
                None if !index.servers.contains_key(id) => out.push_str(&format!(
                    "{id} isn't searchable until the user runs `gw index {id}`\n"
                )),
                None => {}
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
    ) -> Result<(String, Tool)> {
        let (service, name) = tool_id
            .split_once('.')
            .context("tool must look like `service.tool` (use gw_search)")?;
        let id = &accounts::resolve(config, service, account)?;
        let missing = || format!("{id} has no tool named {name} (use gw_search)");
        let tool = match Index::load(&self.home).tool(id, name) {
            Some(tool) => tool.clone(),
            None => {
                self.manager.ensure_started(config, id).await?;
                let index = Index::load(&self.home);
                index.tool(id, name).with_context(missing)?.clone()
            }
        };
        if policy::decide(config.confirm, config.server(id)?, &tool) == Decision::Deny {
            bail!(Hidden(missing()));
        }
        Ok((id.clone(), tool))
    }

    async fn describe(
        &self,
        config: &Config,
        tool_id: &str,
        account: Option<&str>,
    ) -> Result<CallToolResult> {
        let (id, tool) = self.find(config, tool_id, account).await?;
        let policy = match policy::decide(config.confirm, config.server(&id)?, &tool) {
            Decision::Confirm => "asks the user first",
            Decision::Allow | Decision::Deny => "runs without asking",
        };
        let mut result = text(serde_json::to_string(&json!({
            "tool": format!("{id}.{}", tool.name),
            "policy": policy,
            "description": tool.description,
            "args": tool.input_schema,
        }))?);
        result.content.extend(self.introduce(config, &id));
        Ok(result)
    }

    async fn call(
        &self,
        config: &Config,
        tool_id: &str,
        account: Option<&str>,
        args: JsonObject,
        client: &str,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        let began = Instant::now();
        // Logged as the account it went to.
        let (tool_id, account) = &match tool_id.split_once('.') {
            Some((service, name)) => match accounts::resolve(config, service, account) {
                Ok(id) => (format!("{id}.{name}"), None),
                // Left as asked, so the same error reaches the agent.
                Err(_) => (tool_id.to_owned(), account),
            },
            None => (tool_id.to_owned(), account),
        };
        let mut entry = audit::Entry {
            at: audit::now(),
            client: client.to_owned(),
            tool: tool_id.to_owned(),
            args: args.keys().cloned().collect(),
            result: String::new(),
            ms: 0,
        };
        let result = self
            .checked_call(config, tool_id, *account, args, &mut entry.result, context)
            .await;
        if entry.result.is_empty() {
            let failed = result.as_ref().map_or(true, |r| r.is_error == Some(true));
            entry.result = if failed { "error" } else { "ok" }.into();
        }
        entry.ms = began.elapsed().as_millis() as u64;
        if let Err(e) = audit::append(&self.home, &entry) {
            eprintln!("gw: audit log: {e:#}");
        }
        result
    }

    async fn checked_call(
        &self,
        config: &Config,
        tool_id: &str,
        account: Option<&str>,
        args: JsonObject,
        outcome: &mut String,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        let (id, tool) = match self.find(config, tool_id, account).await {
            Ok(found) => found,
            Err(e) => {
                if e.is::<Hidden>() {
                    *outcome = "denied".into();
                }
                return Err(e);
            }
        };
        match policy::decide(config.confirm, config.server(&id)?, &tool) {
            Decision::Allow => {}
            // `find` never returns a blocked tool.
            Decision::Deny => unreachable!(),
            Decision::Confirm => {
                let args = serde_json::to_string_pretty(&args)?;
                let answer = ask(policy::question(tool_id, &args), context).await;
                let refusal = match answer {
                    Answer::Approved => None,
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
                };
                if let Some((label, message)) = refusal {
                    *outcome = label.into();
                    bail!("{message}");
                }
            }
        }
        let mut result = self.manager.call(config, &id, &tool.name, args).await?;
        result.content.extend(self.introduce(config, &id));
        Ok(result)
    }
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
    }
}
