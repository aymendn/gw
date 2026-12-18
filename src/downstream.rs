//! Starts MCP servers on first use, shares them between clients, stops them when idle.

use std::collections::{BTreeMap, HashMap};
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use process_wrap::tokio::{CommandWrap, ProcessGroup};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, ElicitRequestParams,
    ElicitResult, ElicitationAction, ErrorData, GetSkillRequestParams, Implementation, JsonObject,
    PaginatedRequestParams, ProtocolVersion, ReadResourceRequestParams, ResourceContents,
    SkillResources, Tool,
};
use rmcp::service::{ClientInitializeError, RequestContext, RunningService};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{ClientHandler, ClientLifecycleMode, ClientServiceExt, RoleClient, serve_client};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use crate::config::{Config, Server, valid_id};
use crate::home::GwHome;
use crate::human::{self, Answer};
use crate::index::{Index, Offered};
use crate::sandbox::{self, Launch, Sandbox};
use crate::vault::Vault;
use crate::{login, skills, trust};

const START_TIMEOUT: u64 = 90; // the first `npx`/`uvx` run downloads the server
const CALL_TIMEOUT: u64 = 180;
const STOP_TIMEOUT: Duration = Duration::from_secs(10);

pub struct Manager {
    home: GwHome,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
}

#[derive(Default)]
struct Slot {
    /// Held while starting or stopping, so concurrent first calls share one start.
    state: AsyncMutex<Option<Running>>,
    active: AtomicUsize,
    last_used: Mutex<Option<Instant>>,
}

type Service = RunningService<RoleClient, Me>;

pub struct Running {
    service: Arc<Service>,
    sandbox: Option<Arc<Mutex<Sandbox>>>,
    /// The settings it was started, and approved, with.
    fingerprint: String,
    is_remote: bool,
    pub tools: Vec<Tool>,
    /// How many skills it offers itself.
    pub skills: usize,
}

/// The server wants the person to sign in (again).
#[derive(Debug)]
pub struct NeedsSignIn(pub String);

impl std::fmt::Display for NeedsSignIn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{0} needs signing in — call `gw_connect` for a sign-in link (or run `gw auth {0}`)",
            self.0
        )
    }
}

impl std::error::Error for NeedsSignIn {}

/// Keeps the idle timer off while a call is in flight, however the call ends.
struct InUse(Arc<Slot>);

impl Drop for InUse {
    fn drop(&mut self) {
        *self.0.last_used.lock().unwrap() = Some(Instant::now());
        self.0.active.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Status {
    pub active_calls: usize,
    pub idle_secs: u64,
}

impl Manager {
    pub fn new(home: &GwHome) -> Self {
        Self {
            home: home.clone(),
            slots: Mutex::default(),
        }
    }

    fn slot(&self, id: &str) -> Arc<Slot> {
        let mut slots = self.slots.lock().unwrap();
        slots.entry(id.to_owned()).or_default().clone()
    }

    async fn acquire(
        &self,
        config: &Config,
        id: &str,
    ) -> Result<(Arc<Service>, Option<Arc<Mutex<Sandbox>>>, InUse)> {
        let server = config.server(id)?;
        let slot = self.slot(id);
        let mut state = slot.state.lock().await;
        // It crashed or quit by itself, or its settings were edited.
        let now = trust::fingerprint(config, server);
        let stale = |r: &Running| r.service.is_transport_closed() || r.fingerprint != now;
        if state.as_ref().is_some_and(stale)
            && let Some(old) = state.take()
        {
            stop(old).await;
        }
        if state.is_none() {
            *state = Some(start(&self.home, config, id, server, Stderr::Log).await?);
        }
        let running = state.as_ref().expect("just started");
        let out = (running.service.clone(), running.sandbox.clone());
        slot.active.fetch_add(1, Ordering::SeqCst);
        drop(state);
        Ok((out.0, out.1, InUse(slot)))
    }

    /// Start the server if needed; its tool list is then in the index.
    pub async fn ensure_started(&self, config: &Config, id: &str) -> Result<()> {
        self.acquire(config, id).await.map(|_| ())
    }

    pub async fn call(
        &self,
        config: &Config,
        id: &str,
        tool: &str,
        args: JsonObject,
    ) -> Result<CallToolResult> {
        self.call_with_retry(config, id, tool, args, false).await
    }

    pub async fn call_with_retry(
        &self,
        config: &Config,
        id: &str,
        tool: &str,
        args: JsonObject,
        retry_on_transport_drop: bool,
    ) -> Result<CallToolResult> {
        let secs = config.server(id)?.call_timeout_secs.unwrap_or(CALL_TIMEOUT);
        let attempts = if retry_on_transport_drop { 2 } else { 1 };
        for attempt in 0..attempts {
            let result = {
                let (service, sandbox, _in_use) = self.acquire(config, id).await?;
                let params =
                    CallToolRequestParams::new(tool.to_owned()).with_arguments(args.clone());
                let res =
                    tokio::time::timeout(Duration::from_secs(secs), service.call_tool(params))
                        .await;
                drop(service);
                if let Some(sandbox) = sandbox {
                    let saved =
                        tokio::task::spawn_blocking(move || sandbox.lock().unwrap().save()).await;
                    if let Ok(Err(e)) = saved {
                        eprintln!("gw: saving {id}'s files: {e:#}");
                    }
                }
                res
            };
            match result {
                Ok(Err(e)) if e.is_authorization_required() => {
                    let e = NeedsSignIn(id.to_owned());
                    Index::set_problem(&self.home, id, &e.to_string());
                    return Err(e.into());
                }
                Ok(Err(e)) if attempt + 1 < attempts && is_transport_drop(&e) => {
                    self.stop(id).await;
                    continue;
                }
                Ok(result) => return result.with_context(|| format!("{id}.{tool} failed")),
                Err(_) => {
                    bail!(
                        "{id}.{tool} did not answer within {secs}s; it may still have taken effect"
                    )
                }
            }
        }
        unreachable!()
    }

    /// Background warm-up: start approved, enabled servers that have no cached tools yet and
    /// no known problems, populating the index automatically.
    pub async fn warm_up(&self, config: &Config) {
        let home = self.home.clone();
        let vault = tokio::task::spawn_blocking(move || Vault::open(&home).ok())
            .await
            .ok()
            .flatten();
        let Some(vault) = vault else {
            return;
        };
        let index = Index::load(&self.home);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        for (id, server) in config.enabled() {
            if index.servers.contains_key(id) {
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
            let _ = tokio::time::timeout(Duration::from_secs(10), self.ensure_started(config, id))
                .await;
        }
    }

    /// Read a skill the server itself offers, or (`file`) one of its other files. Returns
    /// the text and the names of the other files.
    pub async fn read_skill(
        &self,
        config: &Config,
        id: &str,
        uri: &str,
        file: Option<&str>,
    ) -> Result<(String, Vec<String>)> {
        let (service, _, _in_use) = self.acquire(config, id).await?;
        let reading = read_skill(&service, uri, file);
        match tokio::time::timeout(Duration::from_secs(60), reading).await {
            Ok(result) => result.with_context(|| format!("reading a skill from {id}")),
            Err(_) => bail!("{id} did not answer"),
        }
    }

    pub async fn stop(&self, id: &str) -> bool {
        let slot = self.slots.lock().unwrap().get(id).cloned();
        let Some(slot) = slot else { return false };
        let running = slot.state.lock().await.take();
        match running {
            Some(r) => {
                stop(r).await;
                true
            }
            None => false,
        }
    }

    pub async fn stop_all(&self) {
        let ids: Vec<String> = self.slots.lock().unwrap().keys().cloned().collect();
        let mut tasks = Vec::new();
        for id in ids {
            let slot = self.slot(&id);
            tasks.push(tokio::spawn(async move {
                if let Some(r) = slot.state.lock().await.take() {
                    stop(r).await;
                }
            }));
        }
        for task in tasks {
            let _ = task.await;
        }
    }

    pub async fn stop_idle(&self, config: &Config) {
        let local_idle = Duration::from_secs(config.idle_minutes * 60);
        let remote_idle = Duration::from_secs(config.remote_idle_minutes * 60);
        let slots: Vec<Arc<Slot>> = self.slots.lock().unwrap().values().cloned().collect();
        for slot in slots {
            // Busy starting or stopping: look again next time.
            let Ok(mut state) = slot.state.try_lock() else {
                continue;
            };
            let Some(running) = state.as_ref() else {
                continue;
            };
            let idle = if running.is_remote {
                remote_idle
            } else {
                local_idle
            };
            // Calls register under this same lock, so `active` can't go up meanwhile.
            let idle_now = slot.active.load(Ordering::SeqCst) == 0
                && slot
                    .last_used
                    .lock()
                    .unwrap()
                    .is_none_or(|t| t.elapsed() >= idle);
            if idle_now && let Some(running) = state.take() {
                stop(running).await;
            }
        }
    }

    /// Running servers only.
    pub fn status(&self) -> BTreeMap<String, Status> {
        let slots = self.slots.lock().unwrap();
        slots
            .iter()
            .filter(|(_, s)| s.state.try_lock().map_or(true, |st| st.is_some()))
            .map(|(id, s)| {
                let idle = s
                    .last_used
                    .lock()
                    .unwrap()
                    .map_or(0, |t| t.elapsed().as_secs());
                let active_calls = s.active.load(Ordering::SeqCst);
                let idle_secs = if active_calls > 0 { 0 } else { idle };
                (
                    id.clone(),
                    Status {
                        active_calls,
                        idle_secs,
                    },
                )
            })
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Stderr {
    /// To `~/.gw/logs/<id>.log`.
    Log,
    /// To this terminal, so sign-in links are visible.
    Show,
}

/// The command for a server (or its sign-in helper), ready to spawn.
pub fn command(
    config: &Config,
    program: &str,
    args: &[String],
    launch: &Launch,
) -> Result<tokio::process::Command> {
    let mut cmd = tokio::process::Command::new(sandbox::find_command(config, program)?);
    cmd.args(args).env_clear().envs(launch.env.iter().cloned());
    if let Some(sandbox) = &launch.sandbox {
        cmd.current_dir(sandbox.dir());
    }
    Ok(cmd)
}

pub async fn start(
    home: &GwHome,
    config: &Config,
    id: &str,
    server: &Server,
    stderr: Stderr,
) -> Result<Running> {
    let mut launch = {
        let (home, config, id, server) =
            (home.clone(), config.clone(), id.to_owned(), server.clone());
        tokio::task::spawn_blocking(move || sandbox::prepare(&home, &config, &id, &server))
            .await??
    };
    let secs = match stderr {
        Stderr::Log => server.start_timeout_secs.unwrap_or(START_TIMEOUT),
        Stderr::Show => 300, // someone is signing in
    };
    let connected = tokio::time::timeout(
        Duration::from_secs(secs),
        connect(home, config, id, server, &launch, stderr),
    )
    .await
    .unwrap_or_else(|_| bail!("did not start within {secs}s"));

    let sandbox = launch.sandbox.take().map(|s| Arc::new(Mutex::new(s)));
    let (service, tools, skills) = match connected {
        Ok(ok) => ok,
        Err(e) => {
            finish(sandbox).await;
            let hint = match server.url {
                Some(_) => String::new(),
                None => format!(" (see {})", home.logs().join(format!("{id}.log")).display()),
            };
            if e.is::<NeedsSignIn>() {
                Index::set_problem(home, id, &e.to_string());
                return Err(e);
            }
            let e = e.context(format!("could not start {id}{hint}"));
            Index::set_problem(home, id, &short(&format!("{e:#}")));
            return Err(e);
        }
    };
    if let Err(e) = Index::store(home, id, tools.clone(), skills.clone()) {
        eprintln!("gw: {e:#}");
    }
    if let Some(stored) = &launch.login
        && let Some(ident) = login::extract_identity(stored)
    {
        Index::set_identity(home, id, &ident);
    }
    Ok(Running {
        service: Arc::new(service),
        sandbox,
        fingerprint: trust::fingerprint(config, server),
        is_remote: server.url.is_some(),
        tools,
        skills: skills.len(),
    })
}

fn is_transport_drop(err: &rmcp::ServiceError) -> bool {
    if err.is_authorization_required() {
        return false;
    }
    matches!(
        err,
        rmcp::ServiceError::TransportClosed | rmcp::ServiceError::TransportSend(_)
    )
}

/// One line, short enough to list next to an app.
fn short(text: &str) -> String {
    let line = text.lines().next().unwrap_or("");
    match line.char_indices().nth(200) {
        Some((cut, _)) => format!("{}...", &line[..cut]),
        None => line.to_owned(),
    }
}

async fn connect(
    home: &GwHome,
    config: &Config,
    id: &str,
    server: &Server,
    launch: &Launch,
    stderr: Stderr,
) -> Result<(Service, Vec<Tool>, Vec<Offered>)> {
    let me = Me { id: id.to_owned() };
    let service = if let Some(url) = &server.url {
        let mut http = StreamableHttpClientTransportConfig::with_uri(url.as_str());
        if let Some(bearer) = &launch.bearer {
            http = http.auth_header(bearer.clone());
        }
        let mut headers = HashMap::new();
        for (name, value) in &launch.headers {
            let name: http::HeaderName = name.parse().context("bad header name")?;
            let value = http::HeaderValue::from_str(value).context("bad header value")?;
            headers.insert(name, value);
        }
        http = http.custom_headers(headers);
        // Newer servers have dropped the old opening handshake; ask which this is.
        let mode = ClientLifecycleMode::Auto {
            preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            legacy_version: None,
        };
        let connected = match &launch.login {
            Some(stored) => {
                let client = login::client(home, id, url, stored).await?;
                let transport = StreamableHttpClientTransport::with_client(client, http);
                me.serve_with_lifecycle(transport, mode).await
            }
            None => {
                let transport = StreamableHttpClientTransport::from_config(http);
                me.serve_with_lifecycle(transport, mode).await
            }
        };
        connected.map_err(
            |e: ClientInitializeError| match e.is_authorization_required() {
                true => NeedsSignIn(id.to_owned()).into(),
                false => anyhow::Error::from(e),
            },
        )?
    } else {
        let program = server.command.as_deref().context("no command")?;
        let cmd = command(config, program, &server.args, launch)?;
        // Own process group, so stopping `npx` also stops the `node` it started.
        let mut cmd = CommandWrap::from(cmd);
        cmd.wrap(ProcessGroup::leader());
        let err = match stderr {
            Stderr::Show => Stdio::inherit(),
            Stderr::Log => OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(home.logs().join(format!("{id}.log")))?
                .into(),
        };
        let (process, _) = TokioChildProcess::builder(cmd).stderr(err).spawn()?;
        serve_client(me, process).await?
    };
    let has_tools = service
        .peer_info()
        .is_none_or(|info| info.capabilities.tools.is_some());
    let tools = match has_tools {
        true => match service.list_all_tools().await {
            Err(e) if e.is_authorization_required() => bail!(NeedsSignIn(id.to_owned())),
            tools => tools.context("listing tools")?,
        },
        false => Vec::new(),
    };
    let skills = offered_skills(&service).await;
    Ok((service, tools, skills))
}

/// Skills the server offers (the MCP skills extension). Nice to have, so never an error.
async fn offered_skills(service: &Service) -> Vec<Offered> {
    let offers = service
        .peer_info()
        .is_some_and(|info| info.capabilities.supports_skills());
    let mut out = Vec::new();
    let mut cursor = None;
    for _ in 0..10 {
        if !offers {
            break;
        }
        let page = PaginatedRequestParams::default().with_cursor(cursor);
        let listing = service.list_skills(Some(page));
        let Ok(Ok(page)) = tokio::time::timeout(Duration::from_secs(15), listing).await else {
            break;
        };
        let valid = page.skills.into_iter().filter(|s| s.validate().is_ok());
        out.extend(valid.filter(|s| valid_id(s.name())).map(|s| Offered {
            name: s.name().to_owned(),
            description: skills::shorten(&s.frontmatter.description),
            uri: s.uri,
        }));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    out
}

async fn read_skill(
    service: &Service,
    uri: &str,
    file: Option<&str>,
) -> Result<(String, Vec<String>)> {
    let skill = service
        .get_skill(GetSkillRequestParams::new(uri))
        .await?
        .skill;
    skill.validate()?;
    let root = skill.uri.trim_end_matches(skills::SKILL_MD);
    let wanted = file.map_or(skill.uri.clone(), |f| format!("{root}{f}"));
    let listed = match &skill.resources {
        SkillResources::Files(files) => files.as_slice(),
        _ => &[],
    };
    let entry = listed.iter().find(|f| f.uri == wanted);
    if entry.is_none() && !listed.is_empty() {
        bail!("it has no such file");
    }
    let params = ReadResourceRequestParams::new(wanted.clone());
    let result = service.read_resource(params).await?;
    let text = result.contents.into_iter().find_map(|c| match c {
        ResourceContents::TextResourceContents { text, .. } => Some(text),
        _ => None,
    });
    let text = text.context("it isn't text")?;
    if let Some(entry) = entry {
        entry.verify(text.as_bytes())?;
    }
    let others = listed
        .iter()
        .filter(|f| f.uri != skill.uri)
        .filter_map(|f| f.uri.strip_prefix(root))
        .filter(|f| skills::is_text(f))
        .map(str::to_owned)
        .collect();
    Ok((text, others))
}

impl Running {
    pub async fn call(&self, params: CallToolRequestParams) -> Result<CallToolResult> {
        Ok(self.service.call_tool(params).await?)
    }
}

pub async fn stop(running: Running) {
    let Running {
        mut service,
        sandbox,
        ..
    } = running;
    // Ends calls in flight, which then let go of the service.
    service.cancellation_token().cancel();
    for _ in 0..50 {
        match Arc::try_unwrap(service) {
            Ok(mut last) => {
                if let Err(e) = last.close_with_timeout(STOP_TIMEOUT).await {
                    eprintln!("gw: stopping server: {e}");
                }
                break;
            }
            Err(shared) => service = shared,
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    finish(sandbox).await;
}

/// gw, as servers see it. Their questions go to the person.
pub struct Me {
    id: String,
}

impl ClientHandler for Me {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::builder().enable_elicitation().build(),
            Implementation::new("gw", env!("CARGO_PKG_VERSION")),
        )
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        let id = self.id.clone();
        tokio::task::spawn_blocking(move || answer(&id, request))
            .await
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))
    }
}

/// Put a server's question to the person. Handles yes/no and pick-one, which is what
/// approval prompts (Google's, for one) use; anything bigger is declined. Blocking.
fn answer(id: &str, request: ElicitRequestParams) -> ElicitResult {
    let accept =
        |content: Value| ElicitResult::new(ElicitationAction::Accept).with_content(content);
    let yes = |message: &str| human::approve(message) == Answer::Approved;
    match request {
        ElicitRequestParams::FormElicitationParams {
            message,
            requested_schema,
            ..
        } => {
            let message = format!("{id} asks:\n\n{message}");
            let schema = serde_json::to_value(requested_schema).unwrap_or_default();
            let fields = schema["properties"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            let mut fields = fields.iter();
            match (fields.next(), fields.next()) {
                (None, _) if yes(&message) => return accept(json!({})),
                (Some((name, field)), None) if field["type"] == "boolean" => {
                    return accept(json!({ name: yes(&message) }));
                }
                (Some((name, field)), None) => {
                    let options = choices(field);
                    let labels: Vec<String> = options.iter().map(|(_, l)| l.clone()).collect();
                    if !options.is_empty()
                        && let Some(i) = human::choose(&message, &labels)
                    {
                        return accept(json!({ name: options[i].0 }));
                    }
                }
                _ => {}
            }
        }
        ElicitRequestParams::UrlElicitationParams { message, url, .. } => {
            let ask = format!("{id} wants to open a web page:\n\n{message}\n\n{url}");
            if url.starts_with("https://") && yes(&ask) && human::open_browser(&url) {
                return ElicitResult::new(ElicitationAction::Accept);
            }
        }
        _ => {}
    }
    ElicitResult::new(ElicitationAction::Cancel)
}

/// (value, label) pairs of a pick-one field, in any of the forms the standard allows.
fn choices(field: &Value) -> Vec<(String, String)> {
    let text = |v: &Value| v.as_str().map(str::to_owned);
    if let Some(list) = field["oneOf"].as_array() {
        return list
            .iter()
            .filter_map(|o| {
                let value = text(&o["const"])?;
                Some((value.clone(), text(&o["title"]).unwrap_or(value)))
            })
            .collect();
    }
    let labels = &field["enumNames"];
    field["enum"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(i, v)| {
            let value = text(v)?;
            Some((value.clone(), text(&labels[i]).unwrap_or(value)))
        })
        .collect()
}

async fn finish(sandbox: Option<Arc<Mutex<Sandbox>>>) {
    let Some(sandbox) = sandbox else { return };
    let done = tokio::task::spawn_blocking(move || sandbox.lock().unwrap().finish()).await;
    if let Ok(Err(e)) = done {
        eprintln!("gw: saving server files: {e:#}");
    }
}
