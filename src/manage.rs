//! CLI commands that work on servers: init, index, auth, status, stop.

use std::fs;
use std::io::IsTerminal;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};

use crate::config::{Auth, Config, Server};
use crate::downstream::{self, Stderr};
use crate::home::GwHome;
use crate::index::Index;
use crate::vault::Vault;
use crate::{keystore, passphrase, sandbox, service, skills};

const CONFIG: &str = include_str!("../templates/config.toml");
const SKILLS: &[(&str, &str)] = &[
    ("gmail", include_str!("../templates/skills/gmail.md")),
    ("calendar", include_str!("../templates/skills/calendar.md")),
    ("ticktick", include_str!("../templates/skills/ticktick.md")),
    ("clickup", include_str!("../templates/skills/clickup.md")),
    ("apify", include_str!("../templates/skills/apify.md")),
    ("youtube", include_str!("../templates/skills/youtube.md")),
];

/// Write the starter config and skills. Never replaces an existing file.
pub fn init(home: &GwHome) -> Result<()> {
    home.ensure()?;
    fs::create_dir_all(home.skills())?;
    let mut files = vec![(home.config(), CONFIG)];
    files.extend(
        SKILLS
            .iter()
            .map(|(n, body)| (home.skills().join(format!("{n}.md")), *body)),
    );
    for (path, body) in files {
        if path.exists() {
            println!("kept    {}", path.display());
        } else {
            fs::write(&path, body)?;
            println!("created {}", path.display());
        }
    }
    Ok(())
}

pub fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

/// Ask for the passphrase now if needed, while there is a terminal to ask on.
fn unlock(home: &GwHome) -> Result<()> {
    if Vault::exists(home) {
        let keys = keystore::default_store()?;
        Vault::open(home, keys.as_ref(), passphrase::existing)?;
    }
    Ok(())
}

/// Start each server once and save its tool list.
pub async fn index(home: &GwHome, only: Option<&str>) -> Result<()> {
    unlock(home)?;
    let config = Config::load(home)?;
    let ids: Vec<&str> = match only {
        Some(id) => {
            config.server(id)?;
            vec![id]
        }
        None => config.enabled().map(|(id, _)| id.as_str()).collect(),
    };
    if ids.is_empty() {
        println!("No servers enabled in {}", home.config().display());
    }
    let mut failed = 0;
    for id in ids {
        service::release(home, id)?;
        match downstream::start(home, &config, id, config.server(id)?, Stderr::Log).await {
            Ok(running) => {
                println!("{id}: {} tools", running.tools.len());
                downstream::stop(running).await;
            }
            Err(e) => {
                failed += 1;
                println!("{id}: {e:#}");
            }
        }
    }
    if failed > 0 {
        bail!("{failed} server(s) failed");
    }
    Ok(())
}

/// Run a server's own sign-in with its private HOME, then keep the files it wrote.
pub async fn auth(home: &GwHome, id: &str) -> Result<()> {
    unlock(home)?;
    let config = Config::load(home)?;
    let server = config.server(id)?;
    service::release(home, id)?;
    match server.auth.clone().unwrap_or_default() {
        Auth {
            command: Some(program),
            args,
            ..
        } => {
            run_helper(home, &config, id, server, &program, &args).await?;
            index(home, Some(id)).await
        }
        Auth {
            tool: Some(tool),
            tool_args,
            ..
        } => {
            let running = downstream::start(home, &config, id, server, Stderr::Show).await?;
            let args = match serde_json::to_value(tool_args.unwrap_or_default())? {
                Value::Object(o) => o,
                _ => unreachable!("a TOML table is a JSON object"),
            };
            let params = CallToolRequestParams::new(tool).with_arguments(args);
            let call = running.peer().call_tool(params);
            let result = tokio::time::timeout(Duration::from_secs(300), call).await;
            let outcome = match result {
                Ok(Ok(r)) => {
                    for text in r.content.iter().filter_map(|c| c.as_text()) {
                        println!("{}", text.text);
                    }
                    wait_for_enter().await;
                    Ok(())
                }
                Ok(Err(e)) => Err(e).context("sign-in failed"),
                Err(_) => bail_timeout(),
            };
            downstream::stop(running).await;
            outcome
        }
        _ => {
            let running = downstream::start(home, &config, id, server, Stderr::Show).await?;
            println!("{id}: connected, {} tools", running.tools.len());
            downstream::stop(running).await;
            Ok(())
        }
    }
}

fn bail_timeout() -> Result<()> {
    bail!("sign-in timed out")
}

/// The server may be waiting for the browser; keep it alive until the person is done.
async fn wait_for_enter() {
    if std::io::stdin().is_terminal() {
        println!("\nPress Enter once you've finished signing in.");
        let _ = tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)
        })
        .await;
    }
}

async fn run_helper(
    home: &GwHome,
    config: &Config,
    id: &str,
    server: &Server,
    program: &str,
    args: &[String],
) -> Result<()> {
    let mut launch = sandbox::prepare(home, config, id, server)?;
    let status = match downstream::command(config, program, args, &launch) {
        Ok(mut cmd) => cmd.status().await.context("running the sign-in command"),
        Err(e) => Err(e),
    };
    if let Some(sandbox) = &mut launch.sandbox {
        sandbox.finish()?;
    }
    let status = status?;
    if !status.success() {
        bail!("the sign-in command failed ({status})");
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq)]
pub struct ServerRow {
    pub id: String,
    pub enabled: bool,
    pub running: bool,
    pub state: String,
    pub tools: Option<usize>,
    pub skill: Option<String>,
}

pub struct Overview {
    pub service: String,
    pub servers: Vec<ServerRow>,
}

pub fn overview(home: &GwHome) -> Result<Overview> {
    let config = Config::load(home)?;
    let index = Index::load(home);
    let skills = skills::names(home);
    let live = service::ask(home, json!({"cmd": "status"}))?;
    let running = live.as_ref().map_or(&Value::Null, |v| &v["running"]);
    let service = match &live {
        Some(v) => format!("running (pid {}, {} client(s))", v["pid"], v["clients"]),
        None => "not running (starts when a client connects)".into(),
    };
    let servers = config
        .servers
        .iter()
        .map(|(id, s)| {
            let status = running.get(id);
            let state = match status {
                _ if !s.is_enabled() => "disabled".to_owned(),
                None => "stopped".into(),
                Some(st) if st["active_calls"].as_u64() > Some(0) => "busy".into(),
                Some(st) => format!("idle {}s", st["idle_secs"]),
            };
            let skill = s.skill.clone().unwrap_or_else(|| id.clone());
            ServerRow {
                id: id.clone(),
                enabled: s.is_enabled(),
                running: status.is_some(),
                state,
                tools: index.servers.get(id).map(Vec::len),
                skill: skills.contains(&skill).then_some(skill),
            }
        })
        .collect();
    Ok(Overview { service, servers })
}

pub fn status(home: &GwHome) -> Result<()> {
    let o = overview(home)?;
    println!("service: {}", o.service);
    for s in o.servers {
        let tools = s
            .tools
            .map_or("not indexed".into(), |n| format!("{n} tools"));
        println!("  {:<20} {:<12} {}", s.id, s.state, tools);
    }
    Ok(())
}

pub fn stop(home: &GwHome, server: Option<&str>) -> Result<()> {
    let request = match server {
        Some(id) => json!({"cmd": "stop", "server": id}),
        None => json!({"cmd": "shutdown"}),
    };
    match service::ask(home, request)? {
        None => println!("The service isn't running."),
        Some(v) if v["stopped"] == false => println!("It wasn't running."),
        Some(_) => println!("Stopped."),
    }
    Ok(())
}
