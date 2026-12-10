//! Starts MCP servers on first use, shares them between clients, stops them when idle.

use std::collections::{BTreeMap, HashMap};
use std::fs::OpenOptions;
use std::os::unix::fs::OpenOptionsExt;
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use process_wrap::tokio::{CommandWrap, ProcessGroup};
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, ClientConfig, Implementation,
    JsonObject, Tool,
};
use rmcp::service::RunningService;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use rmcp::{Peer, RoleClient, serve_client};
use tokio::sync::Mutex as AsyncMutex;

use crate::config::{Config, Server};
use crate::home::GwHome;
use crate::index::Index;
use crate::sandbox::{self, Launch, Sandbox};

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

pub struct Running {
    service: RunningService<RoleClient, ClientConfig>,
    sandbox: Option<Arc<Mutex<Sandbox>>>,
    pub tools: Vec<Tool>,
}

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
    ) -> Result<(Peer<RoleClient>, Option<Arc<Mutex<Sandbox>>>, InUse)> {
        let server = config.server(id)?;
        let slot = self.slot(id);
        let mut state = slot.state.lock().await;
        if state
            .as_ref()
            .is_some_and(|r| r.service.is_transport_closed())
        {
            // It crashed or quit by itself.
            if let Some(dead) = state.take() {
                stop(dead).await;
            }
        }
        if state.is_none() {
            *state = Some(start(&self.home, config, id, server, Stderr::Log).await?);
        }
        let running = state.as_ref().expect("just started");
        let out = (running.service.peer().clone(), running.sandbox.clone());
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
        let secs = config.server(id)?.call_timeout_secs.unwrap_or(CALL_TIMEOUT);
        let (peer, sandbox, _in_use) = self.acquire(config, id).await?;
        let params = CallToolRequestParams::new(tool.to_owned()).with_arguments(args);
        let result = tokio::time::timeout(Duration::from_secs(secs), peer.call_tool(params)).await;
        if let Some(sandbox) = sandbox {
            let saved = tokio::task::spawn_blocking(move || sandbox.lock().unwrap().save()).await;
            if let Ok(Err(e)) = saved {
                eprintln!("gw: saving {id}'s files: {e:#}");
            }
        }
        match result {
            Ok(result) => result.with_context(|| format!("{id}.{tool} failed")),
            Err(_) => {
                bail!("{id}.{tool} did not answer within {secs}s; it may still have taken effect")
            }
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

    pub async fn stop_idle(&self, idle: Duration) {
        let slots: Vec<Arc<Slot>> = self.slots.lock().unwrap().values().cloned().collect();
        for slot in slots {
            // Busy starting or stopping: look again next time.
            let Ok(mut state) = slot.state.try_lock() else {
                continue;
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
    let (service, tools) = match connected {
        Ok(ok) => ok,
        Err(e) => {
            finish(sandbox).await;
            let hint = match server.url {
                Some(_) => String::new(),
                None => format!(" (see {})", home.logs().join(format!("{id}.log")).display()),
            };
            return Err(e.context(format!("could not start {id}{hint}")));
        }
    };
    if let Err(e) = Index::store(home, id, tools.clone()) {
        eprintln!("gw: {e:#}");
    }
    Ok(Running {
        service,
        sandbox,
        tools,
    })
}

async fn connect(
    home: &GwHome,
    config: &Config,
    id: &str,
    server: &Server,
    launch: &Launch,
    stderr: Stderr,
) -> Result<(RunningService<RoleClient, ClientConfig>, Vec<Tool>)> {
    let me = ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("gw", env!("CARGO_PKG_VERSION")),
    );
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
        serve_client(me, StreamableHttpClientTransport::from_config(http)).await?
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
        true => service.list_all_tools().await.context("listing tools")?,
        false => Vec::new(),
    };
    Ok((service, tools))
}

impl Running {
    pub fn peer(&self) -> &Peer<RoleClient> {
        self.service.peer()
    }
}

pub async fn stop(mut running: Running) {
    if let Err(e) = running.service.close_with_timeout(STOP_TIMEOUT).await {
        eprintln!("gw: stopping server: {e}");
    }
    drop(running.service);
    finish(running.sandbox).await;
}

async fn finish(sandbox: Option<Arc<Mutex<Sandbox>>>) {
    let Some(sandbox) = sandbox else { return };
    let done = tokio::task::spawn_blocking(move || sandbox.lock().unwrap().finish()).await;
    if let Ok(Err(e)) = done {
        eprintln!("gw: saving server files: {e:#}");
    }
}
