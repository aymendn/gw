//! `gw ui`: the same things as `gw tui`, in a browser.
//!
//! A small local web server: the page is built from `ui/` and embedded in the binary.
//! It listens on 127.0.0.1 only, and every API call needs the random token from the
//! link `gw ui` opens, sent as a header. So other programs on this computer, agents
//! included, can't use it without that link, and other websites can't either.
//!
//! The page never sees a secret value and never answers an approval: actions run as
//! `gw <command>` in the background, and those ask the person in their own windows.

use std::collections::BTreeMap;
use std::io::Read;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post};
use axum::{Json, Router};
use rmcp::model::CallToolRequestParams;
use rust_embed::Embed;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, BufReader};

use crate::config::{self, Config};
use crate::downstream::{self, Stderr};
use crate::home::GwHome;
use crate::index::Index;
use crate::vault::Vault;
use crate::{
    accounts, agents, audit, catalog, human, login, manage, packs, policy, service, skills, vault,
};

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
        .route("/server", patch(server_update))
        .route("/tool", patch(tool_rule))
        .route("/settings", get(settings_read).patch(settings_update))
        .route("/activity", get(activity))
        .route("/keys", get(keys))
        .route("/config", get(config_read).put(config_write))
        .route("/try", post(try_call))
        .route("/connect-link", post(connect_link))
        .route("/agents", get(agents_list))
        .route("/agents/connect", post(agents_connect))
        .route("/agents/fix-conflicts", post(agents_fix_conflicts))
        .route("/agents/import", post(agents_import))
        .route("/plugin/install", post(plugin_install))
        .route("/run", post(run_start))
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
                "default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: https:; frame-ancestors 'none'".to_owned(),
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
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let overview = manage::overview(&home)?;
        let config = Config::load(&home).unwrap_or_default();
        let vault = Vault::open(&home).ok();
        let index = Index::load(&home);
        let agent_conflicts: usize = agents::inspect(&home)
            .iter()
            .map(|a| a.conflicts.len())
            .sum();
        let apps: Vec<Value> = overview
            .servers
            .iter()
            .map(|s| {
                let known = catalog::of(&s.id);
                let server = config.servers.get(&s.id);
                let app = accounts::app_of(&s.id);
                let metadata = config.servers.iter().find(|(id, srv)| {
                    accounts::app_of(id) == app && (srv.display_name.is_some() || srv.description.is_some() || srv.icon_url.is_some())
                }).map(|(_, srv)| srv);
                let auth_kind = match server {
                    Some(srv) if srv.command.is_some() => "local",
                    Some(srv) if srv.uses_browser() => "oauth",
                    Some(srv) if srv.bearer.is_some() || !srv.headers.is_empty() => "key",
                    _ => "none",
                };
                let health = vault
                    .as_ref()
                    .and_then(|v| v.data.logins.get(&s.id))
                    .map(|j| login::health(j, now));
                let auth_warning = health.as_ref().and_then(|h| h.warning.clone());
                let auth_expires_at = health.as_ref().and_then(|h| h.expires_at);
                json!({
                    "id": s.id,
                    "app": app,
                    "community": known.and_then(|k| k.app.community.as_deref()),
                    "accounts": accounts::of(&config, app).len(),
                    "alias": server.and_then(|s| s.alias.clone()),
                    "identity": index.identity(&config, &s.id),
                    "category": catalog::category(&s.id),
                    "auth_kind": auth_kind,
                    "auth_warning": auth_warning,
                    "auth_expires_at": auth_expires_at,
                    "default": server.and_then(|s| s.default) == Some(true),
                    "title": metadata.and_then(|s| s.display_name.as_deref()).or_else(|| known.map(|k| k.app.title.as_str())),
                    "about": metadata.and_then(|s| s.description.as_deref()).or_else(|| known.map(|k| k.app.about.as_str())),
                    "icon_url": metadata.and_then(|s| s.icon_url.as_deref()),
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
            "agent_conflicts": agent_conflicts,
        })))
    })
    .await
}

async fn catalog_list(State(ui): Shared) -> Reply {
    let config = Config::load(&ui.home).unwrap_or_default();
    let apps: Vec<Value> = catalog::all()
        .iter()
        .map(|(name, app)| {
            let account_count = config
                .servers
                .keys()
                .filter(|k| accounts::app_of(k) == name)
                .count();
            json!({
                "name": name,
                "title": app.title,
                "about": app.about,
                "tags": app.tags,
                "added": account_count > 0,
                "account_count": account_count,
                "category": catalog::category(name),
                "auth_kind": app.auth_kind(),
                "setup": app.setup,
                "community": app.community,
                "credential": app.credential,
                "skills_count": app.skills_count(),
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

fn deserialize_some<'de, T, D>(deserializer: D) -> Result<Option<T>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Deserialize::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
struct ServerChange {
    id: String,
    display_name: Option<String>,
    description: Option<String>,
    icon_url: Option<String>,
    alias: Option<String>,
    identity: Option<String>,
    default: Option<bool>,
    enabled: Option<bool>,
    allow: Option<Vec<String>>,
    confirm: Option<Vec<String>>,
    deny: Option<Vec<String>>,
    #[serde(default, deserialize_with = "deserialize_some")]
    max_response_chars: Option<Value>,
    agents: Option<BTreeMap<String, config::AgentPolicy>>,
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
        if let Some(url) = &change.icon_url {
            anyhow::ensure!(
                url.trim().is_empty() || url.trim().starts_with("https://"),
                "Icon URL must use https://"
            );
        }
        config::edit(&home, |doc| {
            let servers = doc
                .get_mut("servers")
                .and_then(|s| s.as_table_like_mut())
                .context("no servers in config.toml")?;
            // Presentation belongs to the app, so update all existing accounts together.
            for id in std::iter::once(&change.id).chain(siblings.iter()) {
                if let Some(server) = servers.get_mut(id).and_then(|s| s.as_table_like_mut()) {
                    for (key, value) in [
                        ("display_name", &change.display_name),
                        ("description", &change.description),
                        ("icon_url", &change.icon_url),
                    ] {
                        if let Some(value) = value {
                            if value.trim().is_empty() {
                                server.remove(key);
                            } else {
                                server.insert(key, toml_edit::value(value.trim()));
                            }
                        }
                    }
                }
            }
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
            if let Some(identity) = &change.identity {
                match identity.trim() {
                    "" => drop(server.remove("identity")),
                    v => drop(server.insert("identity", toml_edit::value(v))),
                }
            }
            if let Some(enabled) = change.enabled {
                match enabled {
                    true => drop(server.remove("enabled")),
                    false => drop(server.insert("enabled", toml_edit::value(false))),
                }
            }
            if let Some(max_chars) = &change.max_response_chars {
                match max_chars {
                    Value::Null => {
                        server.remove("max_response_chars");
                    }
                    Value::Number(n) => {
                        let Some(val) = n.as_u64() else {
                            anyhow::bail!("max_response_chars must be a non-negative integer");
                        };
                        if val == 0 {
                            server.remove("max_response_chars");
                        } else {
                            server.insert("max_response_chars", toml_edit::value(val as i64));
                        }
                    }
                    _ => anyhow::bail!("max_response_chars must be a non-negative integer or null"),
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
            if let Some(agents_map) = &change.agents {
                let mut agents_tbl = toml_edit::Table::new();
                agents_tbl.set_implicit(true);
                for (agent_name, policy) in agents_map {
                    let agent_name = agent_name.trim();
                    if agent_name.is_empty() {
                        continue;
                    }
                    let mut tbl = toml_edit::Table::new();
                    if let Some(enabled) = policy.enabled {
                        tbl.insert("enabled", toml_edit::value(enabled));
                    }
                    if let Some(mode) = policy.mode {
                        tbl.insert("mode", toml_edit::value(mode.name()));
                    }
                    for (k, items) in [
                        ("allow", &policy.allow),
                        ("confirm", &policy.confirm),
                        ("deny", &policy.deny),
                    ] {
                        if !items.iter().all(|i| i.trim().is_empty()) {
                            tbl.insert(k, list(items));
                        }
                    }
                    if !tbl.is_empty() {
                        agents_tbl.insert(agent_name, toml_edit::Item::Table(tbl));
                    }
                }
                if agents_tbl.is_empty() {
                    server.remove("agents");
                } else {
                    server.insert("agents", toml_edit::Item::Table(agents_tbl));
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
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let config = Config::load(&home)?;
        let server = config
            .servers
            .get(&q.name)
            .with_context(|| format!("no app called {}", q.name))?;
        let index = Index::load(&home);
        let health = Vault::open(&home)
            .ok()
            .and_then(|v| v.data.logins.get(&q.name).map(|j| login::health(j, now)))
            .unwrap_or_default();
        let oauth_scopes = {
            let configured = server
                .oauth
                .as_ref()
                .map(|o| o.scopes.clone())
                .unwrap_or_default();
            if configured.is_empty() {
                health.scopes.clone()
            } else {
                configured
            }
        };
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
                        json!({
                            "name": t.name,
                            "about": about,
                            "rule": rule,
                            "by": by,
                            "auto": auto,
                            "write": write,
                            "input_schema": t.input_schema,
                        })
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
        let oauth_client_secret_name = server
            .oauth
            .as_ref()
            .and_then(|o| o.client.as_deref())
            .and_then(|c| c.strip_prefix("secret:"));
        Ok(Json(json!({
            "allow": server.allow,
            "confirm": server.confirm,
            "deny": server.deny,
            "source": source,
            "local": server.command.is_some(),
            "mode": config.confirm.name(),
            "identity": index.identity(&config, &q.name),
            "max_response_chars": server.max_response_chars,
            "oauth_client_secret_name": oauth_client_secret_name,
            "oauth_scopes": oauth_scopes,
            "auth_warning": health.warning,
            "auth_expires_at": health.expires_at,
            "has_refresh_token": health.has_refresh_token,
            "agents": server.agents,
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
            "remote_idle_minutes": config.remote_idle_minutes,
            "exit_minutes": config.exit_minutes,
            "max_response_chars": config.max_response_chars,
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
    remote_idle_minutes: Option<u64>,
    exit_minutes: Option<u64>,
    max_response_chars: Option<usize>,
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
            || change.remote_idle_minutes.is_some()
            || change.exit_minutes.is_some()
            || change.max_response_chars.is_some()
            || change.path.is_some()
        {
            config::edit(&home, |doc| {
                if let Some(confirm) = change.confirm {
                    doc.insert("confirm", toml_edit::value(confirm.name()));
                }
                if let Some(idle) = change.idle_minutes {
                    doc.insert("idle_minutes", toml_edit::value(idle as i64));
                }
                if let Some(remote_idle) = change.remote_idle_minutes {
                    doc.insert("remote_idle_minutes", toml_edit::value(remote_idle as i64));
                }
                if let Some(exit) = change.exit_minutes {
                    doc.insert("exit_minutes", toml_edit::value(exit as i64));
                }
                if let Some(max_chars) = change.max_response_chars {
                    doc.insert("max_response_chars", toml_edit::value(max_chars as i64));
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
struct TryCall {
    id: String,
    tool: String,
    #[serde(default)]
    args: serde_json::Map<String, Value>,
}

async fn try_call(State(ui): Shared, Json(body): Json<TryCall>) -> Reply {
    let home = ui.home.clone();
    let (id, tool_name) = (body.id.clone(), body.tool.clone());
    let (config, decision) = blocking(move || {
        let config = Config::load(&home)?;
        let server = config.server(&id)?;
        let index = Index::load(&home);
        let tool = index
            .tool(&id, &tool_name)
            .with_context(|| format!("{id} has no tool called {tool_name}"))?;
        let decision = policy::decide(config.confirm, server, tool);
        Ok((config, decision))
    })
    .await?;

    match decision {
        policy::Decision::Deny => {
            return Err(Fail(
                StatusCode::FORBIDDEN,
                "tool is blocked (off) by policy".into(),
            ));
        }
        policy::Decision::Confirm => {
            let tool_id = format!("{}.{}", body.id, body.tool);
            let args_str = serde_json::to_string_pretty(&body.args).unwrap_or_default();
            let question = policy::question(&tool_id, &args_str);
            let answer = blocking(move || Ok(human::approve(&question))).await?;
            if answer != human::Answer::Approved {
                return Err(Fail(StatusCode::FORBIDDEN, "not approved".into()));
            }
        }
        policy::Decision::Allow => {}
    }

    let started = Instant::now();
    let req = json!({
        "cmd": "call",
        "server": body.id,
        "tool": body.tool,
        "args": body.args,
    });
    let home_ask = ui.home.clone();
    let daemon_reply = blocking(move || service::ask(&home_ask, req)).await?;

    let (ok, raw_output, error) = match daemon_reply {
        Some(v) => {
            if v["ok"].as_bool() == Some(true) {
                let result = &v["result"];
                let text =
                    extract_content_text(&result["content"]).unwrap_or_else(|| result.to_string());
                if result["isError"].as_bool() == Some(true) {
                    (false, text.clone(), Some(text))
                } else {
                    (true, text, None)
                }
            } else {
                let err = v["error"].as_str().unwrap_or("tool call failed").to_owned();
                (false, String::new(), Some(err))
            }
        }
        None => {
            let server = config.server(&body.id)?;
            match downstream::start(&ui.home, &config, &body.id, server, Stderr::Log).await {
                Ok(running) => {
                    let params = CallToolRequestParams::new(body.tool.clone())
                        .with_arguments(body.args.clone());
                    let res = running.call(params).await;
                    downstream::stop(running).await;
                    match res {
                        Ok(r) => {
                            let text = r
                                .content
                                .iter()
                                .filter_map(|c| c.as_text().map(|t| t.text.as_str()))
                                .collect::<Vec<_>>()
                                .join("\n");
                            if r.is_error == Some(true) {
                                (false, text.clone(), Some(text))
                            } else {
                                (true, text, None)
                            }
                        }
                        Err(e) => (false, String::new(), Some(format!("{e:#}"))),
                    }
                }
                Err(e) => (false, String::new(), Some(format!("{e:#}"))),
            }
        }
    };

    let output = match serde_json::from_str::<Value>(&raw_output) {
        Ok(parsed) => serde_json::to_string_pretty(&parsed).unwrap_or(raw_output),
        Err(_) => raw_output,
    };
    let ms = started.elapsed().as_millis() as u64;
    let chars = output.len();
    let approx_tokens = chars.div_ceil(4);
    let mut reply = json!({
        "ok": ok,
        "ms": ms,
        "chars": chars,
        "approx_tokens": approx_tokens,
        "output": output,
    });
    if let Some(err) = error {
        reply["error"] = Value::String(err);
    }
    Ok(Json(reply))
}

fn extract_content_text(content: &Value) -> Option<String> {
    let items = content.as_array()?;
    let texts: Vec<&str> = items
        .iter()
        .filter_map(|item| item.get("text").and_then(Value::as_str))
        .collect();
    if texts.is_empty() {
        None
    } else {
        Some(texts.join("\n"))
    }
}

#[derive(Deserialize)]
struct IdOnly {
    id: String,
}

async fn connect_link(State(ui): Shared, Json(body): Json<IdOnly>) -> Reply {
    let home = ui.home.clone();
    let id = body.id.clone();
    let (server, app) = blocking(move || {
        let config = Config::load(&home)?;
        let server = config
            .servers
            .get(&id)
            .with_context(|| format!("no app called {id}"))?
            .clone();
        anyhow::ensure!(
            server.uses_browser(),
            "{id} does not use browser OAuth sign-in"
        );
        let app = match server.oauth.as_ref().and_then(|o| o.client.as_deref()) {
            Some(reference) => {
                let vault = Vault::open(&home)?;
                let resolved = config::resolve(reference, &vault.data.secrets)?;
                Some(login::App::parse(&resolved)?)
            }
            None => None,
        };
        Ok((server, app))
    })
    .await?;

    let pending = login::start_connect_link(&ui.home, &body.id, &server, app).await?;
    Ok(Json(json!({
        "url": pending.url,
        "expires_in_secs": pending.expires_in_secs,
    })))
}

async fn agents_list(State(ui): Shared) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let gw_command = std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| "gw".to_owned());
        let agents = agents::inspect(&home);
        Ok(Json(json!({
            "gw_command": gw_command,
            "agents": agents,
        })))
    })
    .await
}

#[derive(Deserialize)]
struct AgentConnect {
    name: String,
    #[serde(default)]
    remove: bool,
}

async fn agents_connect(State(ui): Shared, Json(body): Json<AgentConnect>) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        agents::connect_one(&home, &body.name, body.remove)?;
        Ok(Json(json!({"ok": true})))
    })
    .await
}

async fn agents_fix_conflicts(State(ui): Shared) -> Reply {
    let home = ui.home.clone();
    blocking(move || {
        let fixed = agents::fix_conflicts(&home)?;
        Ok(Json(json!({"fixed": fixed})))
    })
    .await
}

#[derive(Deserialize)]
struct AgentImport {
    name: String,
    url: Option<String>,
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
}

async fn agents_import(State(ui): Shared, Json(body): Json<AgentImport>) -> Reply {
    if !config::valid_id(&body.name) {
        return Err(Fail(
            StatusCode::BAD_REQUEST,
            format!("invalid server name {:?}", body.name),
        ));
    }
    if let Some(url) = body.url {
        if !url.starts_with("https://") {
            return Err(Fail(
                StatusCode::BAD_REQUEST,
                "only https:// URLs can be imported from the UI".into(),
            ));
        }
        let id = spawn_job(&ui, vec!["add".into(), body.name, url])?;
        return Ok(Json(json!({"id": id})));
    }
    if let Some(cmd) = body.command {
        let full = if body.args.is_empty() {
            format!("gw add {} -- {}", body.name, cmd)
        } else {
            format!("gw add {} -- {} {}", body.name, cmd, body.args.join(" "))
        };
        return Err(Fail(
            StatusCode::BAD_REQUEST,
            format!("for security, add local commands in your terminal: {full}"),
        ));
    }
    Err(Fail(
        StatusCode::BAD_REQUEST,
        "provide a url or command".into(),
    ))
}

#[derive(Deserialize)]
struct PluginInstall {
    from: String,
    app: Option<String>,
}

async fn plugin_install(State(ui): Shared, Json(body): Json<PluginInstall>) -> Reply {
    let bundle = packs::inspect_plugin(&body.from).await?;
    let installed = packs::install_plugin_skills(&ui.home, &body.from, body.app.as_deref()).await?;
    Ok(Json(json!({
        "name": bundle.name,
        "installed_skills": installed,
        "servers": bundle.servers,
    })))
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
        ["stop"] | ["skills", "update"] | ["agents"] => true,
        ["secret", "set" | "rm", name] => word(name) && !name.contains('/'),
        ["skills", "add", from] => {
            from.split('/').count() <= 2 && from.split('/').all(config::valid_id)
        }
        _ => false,
    }
}

fn spawn_job(ui: &Arc<Ui>, args: Vec<String>) -> Result<usize, Fail> {
    let job = Arc::new(Mutex::new(Job {
        cmd: format!("gw {}", args.join(" ")),
        ..Job::default()
    }));
    let id = {
        let mut jobs = ui.jobs.lock().unwrap();
        jobs.push(job.clone());
        jobs.len() - 1
    };
    let mut child =
        tokio::process::Command::new(std::env::current_exe().map_err(anyhow::Error::from)?)
            .args(&args)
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
    Ok(id)
}

async fn run_start(State(ui): Shared, Json(body): Json<Run>) -> Reply {
    if !allowed(&body.args) {
        return Err(Fail(
            StatusCode::FORBIDDEN,
            "not something the page can run".into(),
        ));
    }
    let id = spawn_job(&ui, body.args)?;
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
        assert!(ok(&["agents"]));
        assert!(!ok(&["add", "x", "--", "sh", "-c", "boom"]));
        assert!(!ok(&["add", "x", "http://plain.example"]));
        assert!(!ok(&["secret", "get", "k"]));
        assert!(!ok(&["remove", "../x"]));
        assert!(!ok(&["skills", "add", "owner/repo/extra"]));
        assert!(!ok(&["agents", "--remove"]));
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"ab", b"abc"));
    }

    #[test]
    fn server_change_deserializes_nullable_max_response_chars_and_agents() {
        let omitted: ServerChange = serde_json::from_str(r#"{"id":"gmail"}"#).unwrap();
        assert!(omitted.max_response_chars.is_none());

        let nulled: ServerChange =
            serde_json::from_str(r#"{"id":"gmail","max_response_chars":null}"#).unwrap();
        assert_eq!(nulled.max_response_chars, Some(Value::Null));

        let set: ServerChange = serde_json::from_str(
            r#"{"id":"gmail","identity":"me@example.com","max_response_chars":8000,"agents":{"claude-code":{"enabled":true,"mode":"dialog","allow":["send_reply"]}}}"#,
        )
        .unwrap();
        assert_eq!(set.identity.as_deref(), Some("me@example.com"));
        assert_eq!(set.max_response_chars, Some(json!(8000)));
        assert_eq!(
            set.agents.as_ref().unwrap()["claude-code"].enabled,
            Some(true)
        );
    }
}
