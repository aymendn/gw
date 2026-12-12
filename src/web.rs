//! `gw ui`: the same things as `gw tui`, in a browser.
//!
//! A small local web server: the page is built from `ui/` and embedded in the binary.
//! It listens on 127.0.0.1 only, and every API call needs the random token from the
//! link `gw ui` opens, sent as a header. So other programs on this computer, agents
//! included, can't use it without that link, and other websites can't either.
//!
//! The page never sees a secret value and never answers an approval: actions run as
//! `gw <command>` in the background, and those ask the person in their own windows.

use std::io::Read;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::config::{self, Config};
use crate::home::GwHome;
use crate::index::Index;
use crate::{accounts, audit, catalog, human, manage, packs, policy, skills, vault};

#[derive(Embed)]
#[folder = "ui/dist/"]
struct Assets;

struct Ui {
    home: GwHome,
    token: String,
    /// The address the page is served from, for the Host check.
    hosts: [String; 2],
    jobs: Mutex<Vec<Arc<Mutex<Job>>>>,
}

#[derive(Default)]
struct Job {
    cmd: String,
    output: String,
    done: bool,
    ok: bool,
}

type Shared = State<Arc<Ui>>;

/// An error as `{"error": "..."}`.
struct Fail(StatusCode, String);

impl From<anyhow::Error> for Fail {
    fn from(e: anyhow::Error) -> Self {
        Self(StatusCode::BAD_REQUEST, format!("{e:#}"))
    }
}

impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error": self.1}))).into_response()
    }
}

type Reply = Result<Json<Value>, Fail>;

pub async fn run(home: &GwHome, port: u16, open: bool) -> Result<()> {
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .with_context(|| format!("port {port} is in use"))?;
    let port = listener.local_addr()?.port();
    let ui = Arc::new(Ui {
        home: home.clone(),
        token: token()?,
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        jobs: Mutex::default(),
    });
    let url = format!("http://127.0.0.1:{port}/#{}", ui.token);

    let api = Router::new()
        .route("/state", get(state))
        .route("/catalog", get(catalog_list))
        .route("/skills", get(skill_list))
        .route(
            "/skill",
            get(skill_read).put(skill_write).delete(skill_delete),
        )
        .route("/app", get(app_detail))
        .route("/server", axum::routing::patch(server_update))
        .route("/tool", axum::routing::patch(tool_rule))
        .route("/settings", get(settings_read).patch(settings_update))
        .route("/activity", get(activity))
        .route("/keys", get(keys))
        .route("/config", get(config_read).put(config_write))
        .route("/run", axum::routing::post(run_start))
        .route("/run/{id}", get(run_status))
        .layer(middleware::from_fn_with_state(ui.clone(), guard));
    let app = Router::new()
        .nest("/api", api)
        .fallback(asset)
        .layer(middleware::from_fn_with_state(ui.clone(), same_host))
        .with_state(ui);

    println!("gw is open at {url}");
    println!("Keep this running while you use it; Ctrl-C to close.");
    if open && !human::open_browser(&url) {
        println!("Open that link in your browser.");
    }
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = tokio::signal::ctrl_c().await;
    })
    .await?;
    Ok(())
}

fn token() -> Result<String> {
    let mut bytes = [0u8; 24];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Only requests for our own address: a page from another site that renamed itself to
/// 127.0.0.1 (DNS rebinding) is turned away here.
async fn same_host(State(ui): Shared, req: Request, next: Next) -> Response {
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|h| h.to_str().ok());
    match host {
        Some(h) if ui.hosts.iter().any(|ours| ours == h) => next.run(req).await,
        _ => StatusCode::FORBIDDEN.into_response(),
    }
}

/// The API needs the token. Sent as a header, which no other site can add.
async fn guard(State(ui): Shared, headers: HeaderMap, req: Request, next: Next) -> Response {
    let sent = headers.get("x-gw-token").and_then(|t| t.to_str().ok());
    match sent {
        Some(t) if same(t.as_bytes(), ui.token.as_bytes()) => next.run(req).await,
        _ => Fail(StatusCode::UNAUTHORIZED, "open gw from `gw ui`".into()).into_response(),
    }
}

/// Compare without stopping at the first difference.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

async fn asset(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let (file, path) = match Assets::get(path) {
        Some(file) if !path.is_empty() => (file, path),
        _ => match Assets::get("index.html") {
            Some(file) => (file, "index.html"),
            None => return (StatusCode::NOT_FOUND, "the page wasn't built").into_response(),
        },
    };
    let cache = match path.starts_with("assets/") {
        true => "public, max-age=31536000, immutable",
        false => "no-cache",
    };
    (
        [
            (header::CONTENT_TYPE, file.metadata.mimetype().to_owned()),
            (header::CACHE_CONTROL, cache.to_owned()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_owned()),
            (
                header::CONTENT_SECURITY_POLICY,
                "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'".to_owned(),
            ),
        ],
        file.data,
    )
        .into_response()
}

/// Run blocking work off the server's thread.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T, Fail> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(Fail::from)
}

async fn state(State(ui): Shared) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let overview = manage::overview(&home)?;
        let config = Config::load(&home).unwrap_or_default();
        let apps: Vec<Value> = overview
            .servers
            .iter()
            .map(|s| {
                let known = catalog::of(&s.id);
                let server = config.servers.get(&s.id);
                let app = accounts::app_of(&s.id);
                json!({
                    "id": s.id,
                    "app": app,
                    "accounts": accounts::of(&config, app).len(),
                    "alias": server.and_then(|s| s.alias.clone()),
                    "default": server.and_then(|s| s.default) == Some(true),
                    "title": known.map(|k| k.app.title.as_str()),
                    "about": known.map(|k| k.app.about.as_str()),
                    "enabled": s.enabled,
                    "running": s.running,
                    "state": s.state,
                    "tools": s.tools,
                    "skills": s.skills,
                    "problem": s.problem,
                })
            })
            .collect();
        Ok(Json(json!({
            "service": overview.service,
            "notices": manage::notices(&home),
            "apps": apps,
            "use_when": config.use_when.name(),
        })))
    })
    .await
}

async fn catalog_list(State(ui): Shared) -> Reply {
    let config = Config::load(&ui.home).unwrap_or_default();
    let apps: Vec<Value> = catalog::all()
        .iter()
        .map(|(name, app)| {
            json!({
                "name": name,
                "title": app.title,
                "about": app.about,
                "tags": app.tags,
                "added": config.servers.contains_key(name),
            })
        })
        .collect();
    Ok(Json(json!(apps)))
}

async fn skill_list(State(ui): Shared) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let config = Config::load(&home).unwrap_or_default();
        let (apps, general) = skills::overview(&home, &config, &Index::load(&home));
        let one = |s: &skills::Skill| json!({"name": s.name, "about": s.description()});
        let apps: Vec<Value> = apps
            .iter()
            .map(|a| {
                let title = catalog::of(&a.name).map(|k| k.app.title.as_str());
                let skills: Vec<Value> = a
                    .notes
                    .iter()
                    .filter(|s| s.name != a.name)
                    .chain(&a.skills)
                    .map(one)
                    .collect();
                json!({
                    "app": a.name,
                    "title": title,
                    "notes": a.notes.iter().any(|s| s.name == a.name),
                    "skills": skills,
                    "offered": a.offered.iter().map(|(n, d)| json!({"name": n, "about": d})).collect::<Vec<_>>(),
                    "missing": a.missing,
                })
            })
            .collect();
        let general: Vec<Value> = general.iter().map(one).collect();
        Ok(Json(json!({"apps": apps, "general": general})))
    })
    .await
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

/// Where a skill is, or would be: an existing one, an app's notes (`notion`), or new.
fn skill_path(home: &GwHome, name: &str) -> Result<std::path::PathBuf> {
    if let Some(skill) = skills::find(home, name) {
        return Ok(skill.path);
    }
    let parts: Vec<&str> = name.split('/').collect();
    anyhow::ensure!(
        parts.len() <= 2 && parts.iter().all(|p| config::valid_id(p)),
        "skill names use letters, digits, '-' and '_', with one '/' after an app's name"
    );
    Ok(match parts.as_slice() {
        [one] => home.skills().join(format!("{one}.md")),
        [app, skill] => home.skills().join(app).join(skill).join(skills::SKILL_MD),
        _ => unreachable!(),
    })
}

async fn skill_read(State(ui): Shared, Query(q): Query<Named>) -> Reply {
    let path = skill_path(&ui.home, &q.name)?;
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(anyhow::Error::from(e).into()),
    };
    Ok(Json(json!({"name": q.name, "text": text})))
}

#[derive(Deserialize)]
struct Text {
    name: Option<String>,
    text: String,
}

async fn skill_write(State(ui): Shared, Json(body): Json<Text>) -> Reply {
    let name = body.name.context("no skill name")?;
    let path = skill_path(&ui.home, &name)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(anyhow::Error::from)?;
    }
    vault::atomic_write(&path, body.text.as_bytes())?;
    Ok(Json(json!({"saved": true})))
}

async fn skill_delete(State(ui): Shared, Query(q): Query<Named>) -> Reply {
    packs::delete(&ui.home, &q.name)?;
    Ok(Json(json!({"deleted": true})))
}

#[derive(Deserialize)]
struct ServerChange {
    id: String,
    alias: Option<String>,
    default: Option<bool>,
    enabled: Option<bool>,
    allow: Option<Vec<String>>,
    confirm: Option<Vec<String>>,
    deny: Option<Vec<String>>,
}

/// Change the everyday settings of one app. Anything else is edited in config.toml.
async fn server_update(State(ui): Shared, Json(change): Json<ServerChange>) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let config = Config::load(&home)?;
        anyhow::ensure!(
            config.servers.contains_key(&change.id),
            "no app called {}",
            change.id
        );
        let siblings: Vec<String> = config
            .servers
            .keys()
            .filter(|id| **id != change.id && accounts::app_of(id) == accounts::app_of(&change.id))
            .cloned()
            .collect();
        config::edit(&home, |doc| {
            let servers = doc
                .get_mut("servers")
                .and_then(|s| s.as_table_like_mut())
                .context("no servers in config.toml")?;
            let server = servers
                .get_mut(&change.id)
                .and_then(|s| s.as_table_like_mut())
                .context("that app isn't in config.toml")?;
            let list = |items: &[String]| {
                let mut a = toml_edit::Array::new();
                items
                    .iter()
                    .filter(|i| !i.trim().is_empty())
                    .for_each(|i| a.push(i.trim()));
                toml_edit::value(a)
            };
            if let Some(alias) = &change.alias {
                match alias.trim() {
                    "" => drop(server.remove("alias")),
                    a => drop(server.insert("alias", toml_edit::value(a))),
                }
            }
            if let Some(enabled) = change.enabled {
                match enabled {
                    true => drop(server.remove("enabled")),
                    false => drop(server.insert("enabled", toml_edit::value(false))),
                }
            }
            for (key, items) in [
                ("allow", &change.allow),
                ("confirm", &change.confirm),
                ("deny", &change.deny),
            ] {
                match items.as_deref() {
                    None => {}
                    Some(items) if items.iter().all(|i| i.trim().is_empty()) => {
                        drop(server.remove(key))
                    }
                    Some(items) => drop(server.insert(key, list(items))),
                }
            }
            match change.default {
                Some(true) => {
                    server.insert("default", toml_edit::value(true));
                    for id in &siblings {
                        if let Some(other) = servers.get_mut(id).and_then(|s| s.as_table_like_mut())
                        {
                            other.remove("default");
                        }
                    }
                }
                Some(false) => drop(
                    servers
                        .get_mut(&change.id)
                        .and_then(|s| s.as_table_like_mut())
                        .map(|s| s.remove("default")),
                ),
                None => {}
            }
            Ok(())
        })?;
        Ok(Json(json!({"ok": true})))
    })
    .await
}

/// One app: where it runs, its tools and what each may do, and its recent calls.
async fn app_detail(State(ui): Shared, Query(q): Query<Named>) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let config = Config::load(&home)?;
        let server = config
            .servers
            .get(&q.name)
            .with_context(|| format!("no app called {}", q.name))?;
        let index = Index::load(&home);
        let tools: Vec<Value> = index
            .servers
            .get(&q.name)
            .map(|tools| {
                tools
                    .iter()
                    .map(|t| {
                        let ruled = policy::ruled(server, &t.name);
                        let rule = rule_name(policy::decide(config.confirm, server, t));
                        // Who set it: you (this tool by name), a pattern, or nobody.
                        let by = ruled.map(|(_, exact)| if exact { "you" } else { "pattern" });
                        // What it is without a rule: reads run, writes follow the mode.
                        let auto = rule_name(policy::default_for(config.confirm, t));
                        let write = policy::automatic(t) == policy::Decision::Confirm;
                        let about = t.description.as_deref().unwrap_or("");
                        let about = about.split(['\n', '.']).next().unwrap_or("").trim();
                        json!({"name": t.name, "about": about, "rule": rule, "by": by, "auto": auto, "write": write})
                    })
                    .collect()
            })
            .unwrap_or_default();
        let source = match (&server.url, &server.command) {
            (Some(url), _) => url.clone(),
            (None, Some(cmd)) => std::iter::once(cmd.as_str())
                .chain(server.args.iter().map(String::as_str))
                .collect::<Vec<_>>()
                .join(" "),
            _ => String::new(),
        };
        let prefix = format!("{}.", q.name);
        let calls: Vec<audit::Entry> = audit::recent(&home, 2000)
            .into_iter()
            .filter(|e| e.tool.starts_with(&prefix))
            .take(30)
            .collect();
        Ok(Json(json!({
            "allow": server.allow,
            "confirm": server.confirm,
            "deny": server.deny,
            "source": source,
            "local": server.command.is_some(),
            "mode": config.confirm.name(),
            "tools": tools,
            "calls": calls,
        })))
    })
    .await
}

fn rule_name(decision: policy::Decision) -> &'static str {
    match decision {
        policy::Decision::Allow => "free",
        policy::Decision::Confirm => "asks",
        policy::Decision::Deny => "blocked",
    }
}

#[derive(Deserialize)]
struct ToolRule {
    id: String,
    tool: String,
    /// `free`, `asks` or `blocked`.
    rule: String,
}

/// One tool's rule, by its name. Back to automatic when that's what it would be anyway.
async fn tool_rule(State(ui): Shared, Json(change): Json<ToolRule>) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let key = match change.rule.as_str() {
            "free" => "allow",
            "asks" => "confirm",
            "blocked" => "deny",
            other => anyhow::bail!("unknown rule {other}"),
        };
        let config = Config::load(&home)?;
        let server = config
            .servers
            .get(&change.id)
            .with_context(|| format!("no app called {}", change.id))?;
        let tool = Index::load(&home)
            .servers
            .get(&change.id)
            .and_then(|tools| tools.iter().find(|t| *t.name == *change.tool).cloned())
            .with_context(|| format!("{} has no tool called {}", change.id, change.tool))?;
        // What it would be without its own entry.
        let mut without = server.clone();
        for list in [&mut without.allow, &mut without.confirm, &mut without.deny] {
            list.retain(|p| *p != change.tool);
        }
        let needed = rule_name(policy::decide(config.confirm, &without, &tool)) != change.rule;
        config::edit(&home, |doc| {
            let server = doc
                .get_mut("servers")
                .and_then(|s| s.get_mut(&change.id))
                .and_then(|s| s.as_table_like_mut())
                .context("that app isn't in config.toml")?;
            for list in ["allow", "confirm", "deny"] {
                let Some(items) = server.get_mut(list).and_then(|v| v.as_array_mut()) else {
                    continue;
                };
                items.retain(|v| v.as_str() != Some(change.tool.as_str()));
                if items.is_empty() {
                    server.remove(list);
                }
            }
            if needed {
                let items = server
                    .entry(key)
                    .or_insert(toml_edit::value(toml_edit::Array::new()))
                    .as_array_mut()
                    .with_context(|| format!("`{key}` isn't a list"))?;
                items.push(change.tool.as_str());
            }
            Ok(())
        })?;
        Ok(Json(json!({"ok": true})))
    })
    .await
}

async fn settings_read(State(ui): Shared) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let config = Config::load(&home).unwrap_or_default();
        Ok(Json(json!({
            "use_when": config.use_when.name(),
            "confirm": config.confirm.name(),
            "idle_minutes": config.idle_minutes,
            "exit_minutes": config.exit_minutes,
            "path": config.path,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct Settings {
    use_when: Option<config::UseWhen>,
    confirm: Option<config::ConfirmMode>,
    idle_minutes: Option<u64>,
    exit_minutes: Option<u64>,
    path: Option<Vec<String>>,
}

async fn settings_update(State(ui): Shared, Json(change): Json<Settings>) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        if let Some(when) = change.use_when {
            config::set_use_when(&home, when)?;
        }
        if change.confirm.is_some()
            || change.idle_minutes.is_some()
            || change.exit_minutes.is_some()
            || change.path.is_some()
        {
            config::edit(&home, |doc| {
                if let Some(confirm) = change.confirm {
                    doc.insert("confirm", toml_edit::value(confirm.name()));
                }
                if let Some(idle) = change.idle_minutes {
                    doc.insert("idle_minutes", toml_edit::value(idle as i64));
                }
                if let Some(exit) = change.exit_minutes {
                    doc.insert("exit_minutes", toml_edit::value(exit as i64));
                }
                if let Some(paths) = &change.path {
                    let clean: Vec<&str> = paths
                        .iter()
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if clean.is_empty() {
                        doc.remove("path");
                    } else {
                        let mut arr = toml_edit::Array::new();
                        for p in clean {
                            arr.push(p);
                        }
                        doc.insert("path", toml_edit::value(arr));
                    }
                }
                Ok(())
            })?;
        }
        Ok(Json(json!({"ok": true})))
    })
    .await
}

async fn activity(State(ui): Shared) -> Reply {
    Ok(Json(json!(audit::recent(&ui.home, 300))))
}

/// Names only. Values never leave gw.
async fn keys(State(ui): Shared) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let names: Vec<String> = match vault::Vault::exists(&home) {
            true => vault::Vault::open(&home)?
                .data
                .secrets
                .keys()
                .cloned()
                .collect(),
            false => Vec::new(),
        };
        Ok(Json(json!(names)))
    })
    .await
}

async fn config_read(State(ui): Shared) -> Reply {
    let text = std::fs::read_to_string(ui.home.config()).unwrap_or_default();
    Ok(Json(json!({"text": text})))
}

async fn config_write(State(ui): Shared, Json(body): Json<Text>) -> Reply {
    Config::parse(&body.text)?;
    vault::atomic_write(&ui.home.config(), body.text.as_bytes())?;
    crate::agents::refresh_skills(&ui.home);
    Ok(Json(json!({"saved": true})))
}

#[derive(Deserialize)]
struct Run {
    args: Vec<String>,
}

/// The `gw` commands the page may run. Anything that matters still asks the person.
fn allowed(args: &[String]) -> bool {
    let word = |s: &str| {
        !s.is_empty()
            && !s.starts_with('-')
            && s.len() <= 200
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./:".contains(c))
    };
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    match a.as_slice() {
        ["add", name] | ["remove", name] | ["auth", name] | ["index", name] | ["stop", name] => {
            config::valid_id(name)
        }
        ["add", name, "--account", account] => config::valid_id(name) && config::valid_id(account),
        ["add", name, url] => config::valid_id(name) && url.starts_with("https://") && word(url),
        ["stop"] | ["skills", "update"] => true,
        ["secret", "set" | "rm", name] => word(name) && !name.contains('/'),
        ["skills", "add", from] => {
            from.split('/').count() <= 2 && from.split('/').all(config::valid_id)
        }
        _ => false,
    }
}

async fn run_start(State(ui): Shared, Json(body): Json<Run>) -> Reply {
    if !allowed(&body.args) {
        return Err(Fail(
            StatusCode::FORBIDDEN,
            "not something the page can run".into(),
        ));
    }
    let job = Arc::new(Mutex::new(Job {
        cmd: format!("gw {}", body.args.join(" ")),
        ..Job::default()
    }));
    let id = {
        let mut jobs = ui.jobs.lock().unwrap();
        jobs.push(job.clone());
        jobs.len() - 1
    };
    let mut child =
        tokio::process::Command::new(std::env::current_exe().map_err(anyhow::Error::from)?)
            .args(&body.args)
            .env("GW_HOME", ui.home.root())
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(false)
            .spawn()
            .map_err(anyhow::Error::from)?;
    let pipes = [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
    ];
    for pipe in pipes.into_iter().flatten() {
        let job = job.clone();
        tokio::spawn(async move {
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut job = job.lock().unwrap();
                job.output.push_str(&line);
                job.output.push('\n');
            }
        });
    }
    tokio::spawn(async move {
        let ok = child.wait().await.is_ok_and(|s| s.success());
        // Let the readers finish the last lines.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        let mut job = job.lock().unwrap();
        job.done = true;
        job.ok = ok;
    });
    Ok(Json(json!({"id": id})))
}

async fn run_status(State(ui): Shared, Path(id): Path<usize>) -> Reply {
    let job = ui.jobs.lock().unwrap().get(id).cloned();
    let job = job.ok_or_else(|| Fail(StatusCode::NOT_FOUND, "no such job".into()))?;
    let job = job.lock().unwrap();
    Ok(Json(json!({
        "cmd": job.cmd,
        "output": job.output,
        "done": job.done,
        "ok": job.ok,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_commands_run() {
        let ok = |a: &[&str]| allowed(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(ok(&["add", "gmail"]));
        assert!(ok(&["add", "gmail", "--account", "work"]));
        assert!(ok(&["add", "thing", "https://example.com/mcp"]));
        assert!(ok(&["skills", "add", "notion/meeting-prep"]));
        assert!(ok(&["secret", "set", "youtube_key"]));
        assert!(!ok(&["add", "x", "--", "sh", "-c", "boom"]));
        assert!(!ok(&["add", "x", "http://plain.example"]));
        assert!(!ok(&["secret", "get", "k"]));
        assert!(!ok(&["remove", "../x"]));
        assert!(!ok(&["skills", "add", "owner/repo/extra"]));
        assert!(!ok(&["agents", "--remove"]));
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"ab", b"abc"));
    }
}
