//! The background service, and how other gw processes reach it.
//!
//! Clients run `gw stdio`, which starts the service if needed and passes MCP messages to
//! it over a Unix socket in `~/.gw` (owner-only). Nothing listens on the network. The
//! service exits by itself after a while with no clients.

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixStream as StdStream;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rmcp::serve_server;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::signal::unix::{SignalKind, signal};

use crate::config::Config;
use crate::downstream::Manager;
use crate::gateway::Gateway;
use crate::home::GwHome;
use crate::{login, sandbox};

const TICK: Duration = Duration::from_secs(20);

pub async fn run(home: &GwHome) -> Result<()> {
    home.ensure()?;
    let Some(_lock) = only_one(home)? else {
        bail!("the service is already running");
    };
    let clients_socket = bind(&home.socket())?;
    let control_socket = bind(&home.control_socket())?;
    {
        let home = home.clone();
        tokio::task::spawn_blocking(move || {
            let config = Config::load(&home).unwrap_or_default();
            sandbox::recover_all(&home, &config);
            crate::agents::heal_on_startup(&home);
        });
    }

    let gateway = Gateway::new(home, Arc::new(Manager::new(home)));
    {
        let home = home.clone();
        let manager = gateway.manager.clone();
        tokio::spawn(async move {
            let config = Config::load(&home).unwrap_or_default();
            manager.warm_up(&config).await;
        });
    }
    let clients = Arc::new(AtomicUsize::new(0));
    let quit = Arc::new(tokio::sync::Notify::new());
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    let mut tick = tokio::time::interval(TICK);
    let mut tick_count: u64 = 0;
    let mut last_client = Instant::now();

    loop {
        tokio::select! {
            conn = clients_socket.accept() => {
                let (stream, _) = conn?;
                let (gateway, count) = (gateway.for_client(), Connected::new(&clients));
                tokio::spawn(async move {
                    let _count = count;
                    if let Ok(service) = serve_server(gateway, stream).await {
                        let _ = service.waiting().await;
                    }
                });
            }
            conn = control_socket.accept() => {
                let (stream, _) = conn?;
                let (home, manager, quit) = (home.clone(), gateway.manager.clone(), quit.clone());
                let clients = clients.load(Ordering::SeqCst);
                tokio::spawn(async move {
                    if let Err(e) = control(stream, &home, &manager, clients, &quit).await {
                        eprintln!("gw: control: {e:#}");
                    }
                });
            }
            _ = tick.tick() => {
                tick_count = tick_count.wrapping_add(1);
                let config = Config::load(home).unwrap_or_default();
                gateway.manager.stop_idle(&config).await;
                if tick_count.is_multiple_of(15) {
                    let home = home.clone();
                    let servers: Vec<(String, String)> = config
                        .enabled()
                        .filter(|(_, s)| s.uses_browser())
                        .filter_map(|(id, s)| Some((id.clone(), s.url.clone()?)))
                        .collect();
                    tokio::spawn(async move {
                        for (id, url) in servers {
                            let _ = login::refresh_if_needed(&home, &id, &url).await;
                        }
                    });
                }
                if clients.load(Ordering::SeqCst) > 0 {
                    last_client = Instant::now();
                } else if last_client.elapsed() >= Duration::from_secs(config.exit_minutes * 60) {
                    break;
                }
            }
            _ = quit.notified() => break,
            _ = term.recv() => break,
            _ = int.recv() => break,
        }
    }
    // Refuse new clients first, so they start a fresh service instead of hanging.
    drop((clients_socket, control_socket));
    let _ = fs::remove_file(home.socket());
    let _ = fs::remove_file(home.control_socket());
    gateway.manager.stop_all().await;
    Ok(())
}

struct Connected(Arc<AtomicUsize>);

impl Connected {
    fn new(count: &Arc<AtomicUsize>) -> Self {
        count.fetch_add(1, Ordering::SeqCst);
        Self(count.clone())
    }
}

impl Drop for Connected {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

fn only_one(home: &GwHome) -> Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(home.service_lock())?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn bind(path: &Path) -> Result<UnixListener> {
    let _ = fs::remove_file(path); // left by a crash; we hold the service lock
    let listener =
        UnixListener::bind(path).with_context(|| format!("listening on {}", path.display()))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(listener)
}

/// One JSON line in, one JSON line out.
async fn control(
    stream: UnixStream,
    home: &GwHome,
    manager: &Manager,
    clients: usize,
    quit: &tokio::sync::Notify,
) -> Result<()> {
    let (read, mut write) = stream.into_split();
    let mut line = String::new();
    tokio::io::BufReader::new(read.take(256 * 1024))
        .read_line(&mut line)
        .await?;
    let request: Value = serde_json::from_str(&line)?;
    let mut shutdown = false;
    let reply = match request["cmd"].as_str() {
        Some("status") => json!({
            "pid": std::process::id(),
            "version": env!("CARGO_PKG_VERSION"),
            "clients": clients,
            "running": manager.status(),
        }),
        Some("stop") => {
            let id = request["server"].as_str().unwrap_or_default();
            json!({"stopped": manager.stop(id).await})
        }
        Some("call") => {
            let id = request["server"].as_str().unwrap_or_default();
            let tool = request["tool"].as_str().unwrap_or_default();
            let args = request
                .get("args")
                .and_then(|v| v.as_object())
                .cloned()
                .unwrap_or_default();
            match Config::load(home) {
                Ok(config) => match manager.call(&config, id, tool, args).await {
                    Ok(result) => json!({"ok": true, "result": result}),
                    Err(e) => json!({"ok": false, "error": format!("{e:#}")}),
                },
                Err(e) => json!({"ok": false, "error": format!("{e:#}")}),
            }
        }
        Some("shutdown") => {
            shutdown = true;
            json!({"ok": true})
        }
        _ => json!({"error": "unknown command"}),
    };
    write.write_all(format!("{reply}\n").as_bytes()).await?;
    if shutdown {
        quit.notify_one();
    }
    Ok(())
}

/// Ask the service something. `None` if it isn't running.
pub fn ask(home: &GwHome, request: Value) -> Result<Option<Value>> {
    let Ok(mut stream) = StdStream::connect(home.control_socket()) else {
        return Ok(None);
    };
    stream.set_read_timeout(Some(Duration::from_secs(30)))?;
    stream.write_all(format!("{request}\n").as_bytes())?;
    let mut line = String::new();
    BufReader::new(stream).read_line(&mut line)?;
    if line.is_empty() {
        return Ok(None); // shutting down
    }
    Ok(Some(serde_json::from_str(&line)?))
}

/// Make the service let go of a server, so this process can run it.
pub fn release(home: &GwHome, id: &str) -> Result<()> {
    ask(home, json!({"cmd": "stop", "server": id})).map(|_| ())
}

/// Start the service so that it outlives the caller and its terminal.
pub fn spawn_detached(home: &GwHome) -> Result<()> {
    use std::os::unix::process::CommandExt;
    home.ensure()?;
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(home.logs().join("gw.log"))?;
    Command::new(std::env::current_exe()?)
        .arg("serve")
        .current_dir(home.root())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(log)
        .process_group(0)
        .spawn()?;
    Ok(())
}

fn connect(home: &GwHome) -> Result<StdStream> {
    if let Ok(stream) = StdStream::connect(home.socket()) {
        return Ok(stream);
    }
    let began = Instant::now();
    let mut launched = None::<Instant>;
    while began.elapsed() < Duration::from_secs(20) {
        // Launch again now and then: an old service may still have been shutting down.
        if launched.is_none_or(|t| t.elapsed() > Duration::from_secs(3)) {
            // Through a short-lived parent, so a client that kills its child processes
            // doesn't take down the service other clients are using.
            Command::new(std::env::current_exe()?)
                .args(["serve", "--detach"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .status()?;
            launched = Some(Instant::now());
        }
        std::thread::sleep(Duration::from_millis(30));
        if let Ok(stream) = StdStream::connect(home.socket()) {
            return Ok(stream);
        }
    }
    bail!(
        "the gw service did not start (see {})",
        home.logs().join("gw.log").display()
    )
}

/// `gw stdio`: copy bytes between the client and the service.
pub fn stdio(home: &GwHome) -> Result<()> {
    let mut from_service = connect(home)?;
    let mut to_service = from_service.try_clone()?;
    std::thread::spawn(move || {
        let _ = copy(&mut std::io::stdin().lock(), &mut to_service);
        let _ = to_service.shutdown(std::net::Shutdown::Write);
    });
    copy(&mut from_service, &mut std::io::stdout().lock())?;
    Ok(())
}

fn copy(from: &mut impl Read, to: &mut impl Write) -> std::io::Result<()> {
    let mut buf = [0; 16 * 1024];
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&buf[..n])?;
        to.flush()?;
    }
}
