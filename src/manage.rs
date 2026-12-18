//! CLI commands: setting gw up, adding apps, signing in, status.

use std::fs;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use age::secrecy::ExposeSecret;
use anyhow::{Context, Result, bail, ensure};
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};
use url::Url;

use crate::catalog;
use crate::config::{self, Auth, Config, Server, UseWhen};
use crate::downstream::{self, NeedsSignIn, Stderr};
use crate::home::GwHome;
use crate::index::Index;
use crate::vault::Vault;
use crate::{agents, human, login, packs, sandbox, service, skills, trust};

const GUIDE: &str = include_str!("../templates/guide.md");

/// Google's page that makes a personal app key in one step, with everything preselected.
const GOOGLE_SETUP: &str = "https://console.cloud.google.com/auth/overview/personal?apis=ws,wsmcp,tasksmcp&clientType=desktop&isAgent=true";

pub fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

/// Create gw's folder and secrets file, and connect the AI agents. Safe to run again.
pub fn setup(home: &GwHome, with_agents: bool, use_when: Option<UseWhen>) -> Result<()> {
    home.ensure()?;
    fs::create_dir_all(home.skills())?;
    let first = !home.config().exists();
    if first {
        config::edit(home, |_| Ok(()))?;
    }
    let use_when = match use_when {
        Some(when) => Some(when),
        None if first => ask_use_when(),
        None => None,
    };
    if let Some(when) = use_when {
        config::set_use_when(home, when)?;
    }
    if first || use_when.is_some() {
        println!("{}", use_when_line(Config::load(home)?.use_when));
    }
    if Vault::exists(home) {
        Vault::open(home)?;
        println!("Already set up.");
    } else {
        Vault::init(home)?;
        println!(
            "Secrets go in {} (only you can read it).",
            home.vault().display()
        );
        let brief = home.skills().join("daily-brief.md");
        if !brief.exists() {
            fs::write(brief, catalog::DAILY_BRIEF)?;
        }
    }
    if with_agents {
        agents::run(false)?;
    } else {
        agents::set_auto_connect(home, false);
    }
    println!("Next: `gw add <app>`. See what there is with `gw apps`.");
    Ok(())
}

/// Asked once, at the very first setup, when someone is at the terminal.
fn ask_use_when() -> Option<UseWhen> {
    use std::io::{BufRead, IsTerminal, Write};
    if !(std::io::stdin().is_terminal() && std::io::stdout().is_terminal()) {
        return None;
    }
    println!("When should your agents use gw?");
    println!("  1. Only when you say so: \"gw: what's on my list?\" (default)");
    println!("  2. Whenever a request needs one of your apps");
    print!("1 or 2: ");
    std::io::stdout().flush().ok()?;
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).ok()?;
    Some(match line.trim() {
        "2" => UseWhen::Relevant,
        _ => UseWhen::Asked,
    })
}

pub fn use_when_line(when: UseWhen) -> &'static str {
    match when {
        UseWhen::Asked => {
            "Agents use gw only when you say \"gw\". To change: `gw setup --use-when relevant`."
        }
        UseWhen::Relevant => {
            "Agents use gw whenever a request needs one of your apps. To change: `gw setup --use-when asked`."
        }
    }
}

/// The secrets, once gw is set up.
fn unlock(home: &GwHome) -> Result<Vault> {
    ensure!(Vault::exists(home), "gw isn't set up yet; run `gw setup`");
    Vault::open(home)
}

pub fn list_apps(home: &GwHome, query: &str) -> Result<()> {
    let config = Config::load(home)?;
    let found = catalog::search(query);
    for (name, app) in &found {
        let mark = if config.servers.contains_key(name) {
            "*"
        } else {
            " "
        };
        println!("{mark} {name:<14} {}: {}", app.display_title(), app.about);
    }
    if found.is_empty() {
        println!("Nothing built in for {query:?}.");
    }
    println!("\nAdd one:            gw add NAME [--account work]");
    println!("Any MCP server:     gw add NAME https://example.com/mcp");
    println!("A local one:        gw add NAME -- npx -y some-mcp-server");
    Ok(())
}

#[derive(clap::Args)]
pub struct Add {
    /// Apps from `gw apps`, or a new name and its URL
    names: Vec<String>,
    /// Label for a second account, such as `work`
    #[arg(long)]
    account: Option<String>,
    /// For a URL that needs a token: the name to keep it under (you'll be asked for it)
    #[arg(long, value_name = "SECRET")]
    bearer: Option<String>,
    /// For a command: KEY=value, or KEY=secret:NAME for something private
    #[arg(long, value_name = "KEY=VALUE")]
    env: Vec<String>,
    /// Only write the config; don't sign in or connect
    #[arg(long)]
    no_connect: bool,
    /// Command of a local MCP server
    #[arg(last = true)]
    command: Vec<String>,
}

pub async fn add(home: &GwHome, args: Add) -> Result<()> {
    let is_url = |s: &String| s.starts_with("https://") || s.starts_with("http://");
    let account = args.account.as_deref();
    if let Some(a) = account {
        ensure!(
            config::valid_id(a),
            "account labels use letters, digits, '-' and '_'"
        );
    }
    let custom = match (args.names.as_slice(), args.command.as_slice()) {
        ([], []) => return list_apps(home, ""),
        ([word], []) if word == "list" => return list_apps(home, ""),
        ([name], [program, rest @ ..]) => {
            let mut t = toml::Table::new();
            t.insert("command".into(), program.clone().into());
            t.insert("args".into(), rest.to_vec().into());
            Some((name.clone(), t))
        }
        ([url], []) if is_url(url) => Some((name_from(url)?, url_table(url))),
        ([name, url], []) if is_url(url) => Some((name.clone(), url_table(url))),
        (names, []) if !names.iter().any(is_url) => None,
        _ => bail!("use `gw add NAME`, `gw add NAME URL`, or `gw add NAME -- COMMAND`"),
    };
    let mut adding: Vec<(String, toml::Table, Option<&catalog::App>)> = Vec::new();
    match custom {
        Some((name, mut table)) => {
            if let Some(secret) = &args.bearer {
                table.insert("bearer".into(), format!("secret:{secret}").into());
            }
            let mut env = toml::Table::new();
            for pair in &args.env {
                let (k, v) = pair.split_once('=').context("--env takes KEY=VALUE")?;
                env.insert(k.into(), v.into());
            }
            if !env.is_empty() {
                table.insert("env".into(), env.into());
            }
            adding.push((with_account(&name, account), table, None));
        }
        None => {
            for name in &args.names {
                let app = catalog::get(name)?;
                if let Some(repo) = &app.community {
                    println!(
                        "Community server: https://github.com/{repo} — review before granting access."
                    );
                }
                if !args.no_connect {
                    for (i, step) in app.setup.iter().enumerate() {
                        println!("{} {}. {step}", app.title, i + 1);
                    }
                }
                adding.push((with_account(name, account), app.server(account)?, Some(app)));
            }
        }
    }

    unlock(home)?;
    let existing = Config::load(home)?;
    // Adding the same thing again just finishes or rechecks it.
    for (id, table, _) in &adding {
        if let Some(old) = existing.servers.get(id).filter(|s| s.is_enabled()) {
            let new: Server = table.clone().try_into().context("invalid settings")?;
            if trust::fingerprint(&existing, old) != trust::fingerprint(&existing, &new) {
                bail!(
                    "{id} is already there, with other settings. Another account? `--account NAME`. Start over? `gw remove {id}` first."
                );
            }
        }
    }
    for (id, table, app) in adding {
        let known = existing.servers.get(&id).is_some_and(Server::is_enabled);
        let name = catalog::of(&id).filter(|_| app.is_some()).map(|a| a.name);
        if args.no_connect {
            if !known {
                config::set_server(home, &id, &table)?;
            }
            if let Some(name) = name {
                write_notes(home, name)?;
            }
            println!("{id}: added. Connect it with `gw auth {id}`.");
            continue;
        }
        // A new app goes into config.toml only once it works, so giving up halfway
        // (a closed dialog, Ctrl-C, a failed sign-in) leaves nothing half-added behind.
        let config = match known {
            true => Config::load(home)?,
            false => config::with_server(home, &id, &table)?,
        };
        if let Err(e) = connect(home, &config, &id, app, account, false).await {
            if !known {
                forget(home, &id)?;
            }
            return Err(e);
        }
        if !known {
            config::set_server(home, &id, &table)?;
        }
        if let Some(name) = name {
            write_notes(home, name)?;
        }
        if let Some(name) = name
            && app.is_some_and(|a| a.skills.is_some())
            && let Err(e) = packs::add_for_app(home, name, None).await
        {
            println!("{id}: no skills yet ({e:#}). Later: `gw skills add {name}`.");
        }
    }
    Ok(())
}

fn with_account(name: &str, account: Option<&str>) -> String {
    match account {
        Some(a) => format!("{name}-{a}"),
        None => name.to_owned(),
    }
}

fn url_table(url: &str) -> toml::Table {
    toml::Table::from_iter([("url".to_owned(), url.into())])
}

/// `https://mcp.example.com/x` -> `example`
fn name_from(url: &str) -> Result<String> {
    let url = Url::parse(url)?;
    let host = url.host_str().context("URL has no host")?;
    let mut parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 1 {
        parts.pop();
    }
    let name = parts
        .into_iter()
        .rfind(|p| !matches!(*p, "www" | "mcp" | "api" | "co" | "com"))
        .unwrap_or("app");
    Ok(name.to_owned())
}

/// Starter notes on an app, unless there are some.
fn write_notes(home: &GwHome, name: &str) -> Result<()> {
    if let Some(body) = catalog::notes(name)
        && skills::find(home, name).is_none()
    {
        fs::create_dir_all(home.skills())?;
        fs::write(home.skills().join(format!("{name}.md")), body)?;
    }
    Ok(())
}

/// Approval, secrets, sign-in, first connection. Everything the person must do happens
/// in dialogs and the browser, so an agent can run this for them.
async fn connect(
    home: &GwHome,
    config: &Config,
    id: &str,
    app: Option<&catalog::App>,
    account: Option<&str>,
    sign_in_again: bool,
) -> Result<()> {
    let server = config.server(id)?;
    let mut vault = unlock(home)?;
    trust::check(config, id, server, &mut vault)?;
    for name in server.secret_names() {
        if vault.data.secrets.contains_key(name) {
            continue;
        }
        let value = if name.starts_with("google_client") {
            google_client(id).await?
        } else {
            let help = app.and_then(|a| a.help(name, account)).unwrap_or("");
            human::secret(format!("{id} needs {name}\n{help}").trim())
                .with_context(|| {
                    format!(
                        "no value given for {name}; run `gw secret set {name}`, then `gw auth {id}`"
                    )
                })?
                .expose_secret()
                .to_owned()
        };
        vault.modify(|data| Ok(data.secrets.insert(name.to_owned(), value)))?;
    }

    service::release(home, id)?;
    // With its own app key, sign-in is certainly needed; otherwise see what the server says.
    let has_login = vault.data.logins.contains_key(id);
    let must = server.oauth.is_some() && !has_login;
    if server.uses_browser() && (must || sign_in_again) {
        sign_in(home, id, server, &vault).await?;
    }
    let mut result = downstream::start(home, config, id, server, Stderr::Log).await;
    if server.uses_browser() && result.as_ref().is_err_and(|e| e.is::<NeedsSignIn>()) {
        sign_in(home, id, server, &vault).await?;
        result = downstream::start(home, config, id, server, Stderr::Log).await;
    }
    let running = result?;
    println!("{id}: {}", ready(&running));
    downstream::stop(running).await;
    Ok(())
}

fn ready(running: &downstream::Running) -> String {
    let skills = match running.skills {
        0 => String::new(),
        n => format!(" and {n} skill(s) of its own"),
    };
    format!("ready, {} tools{skills}.", running.tools.len())
}

async fn sign_in(home: &GwHome, id: &str, server: &Server, vault: &Vault) -> Result<()> {
    let app = match server.oauth.as_ref().and_then(|o| o.client.as_deref()) {
        Some(reference) => Some(login::App::parse(&config::resolve(
            reference,
            &vault.data.secrets,
        )?)?),
        None => None,
    };
    login::sign_in(home, id, server, app).await
}

/// Walk the person through Google's one-page setup and pick up the file it downloads.
async fn google_client(id: &str) -> Result<String> {
    println!(
        "{id}: Google needs a one-time step for each account. On the page below:
  1. Check the account at the top right is the one to connect.
  2. Choose \"Create a new project\", agree, and continue until you see \"Download JSON\".
  3. Download it. gw picks the file up by itself.
"
    );
    let since = SystemTime::now() - Duration::from_secs(5);
    let folder = dirs::download_dir().context("no Downloads folder")?;
    let (path, text) = human::with_link("Google's setup page", GOOGLE_SETUP, async {
        for _ in 0..600 {
            if let Some(found) = downloaded_client(&folder, since) {
                return Ok(found);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        bail!(
            "no file arrived within 10 minutes. With the downloaded file: `gw secret set google_client --file FILE`, then `gw auth {id}`"
        )
    })
    .await?;
    println!("Got it. You can delete {}.", path.display());
    Ok(text)
}

fn downloaded_client(folder: &PathBuf, since: SystemTime) -> Option<(PathBuf, String)> {
    fs::read_dir(folder).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().to_string_lossy().into_owned();
        let fresh = entry.metadata().ok()?.modified().ok()? >= since;
        if !fresh || !name.starts_with("client_secret") || !name.ends_with(".json") {
            return None;
        }
        let text = fs::read_to_string(entry.path()).ok()?;
        login::App::parse(&text).ok()?;
        Some((entry.path(), text))
    })
}

/// Forget a server: its config, tokens and sign-in. Named secrets stay.
pub fn remove(home: &GwHome, id: &str) -> Result<()> {
    service::release(home, id)?;
    let found = config::remove_server(home, id)?;
    forget(home, id)?;
    ensure!(found, "no server named {id}");
    println!("Removed {id}.");
    Ok(())
}

/// Its tokens, sign-in and approval.
fn forget(home: &GwHome, id: &str) -> Result<()> {
    unlock(home)?.modify(|data| {
        data.files.remove(id);
        data.logins.remove(id);
        data.approved.remove(id);
        Ok(())
    })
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
        println!("Nothing added yet. See `gw apps`.");
    }
    let mut failed = 0;
    for id in ids {
        service::release(home, id)?;
        match downstream::start(home, &config, id, config.server(id)?, Stderr::Log).await {
            Ok(running) => {
                println!("{id}: {}", ready(&running));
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

/// Sign in (again).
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
            let call = running.call(params);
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
                Err(_) => Err(anyhow::anyhow!("sign-in timed out")),
            };
            downstream::stop(running).await;
            outcome
        }
        _ => {
            // The app's own hints on where to find its keys, if it is a built-in one.
            let found = catalog::of(id);
            let account = found.and_then(|a| a.account);
            connect(home, &config, id, found.map(|a| a.app), account, true).await
        }
    }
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
    /// Skills it has, notes included.
    pub skills: usize,
    /// Why it won't work right now, if gw knows.
    pub problem: Option<String>,
}

pub struct Overview {
    pub service: String,
    pub servers: Vec<ServerRow>,
}

pub fn overview(home: &GwHome) -> Result<Overview> {
    let config = Config::load(home)?;
    let index = Index::load(home);
    let live = service::ask(home, json!({"cmd": "status"}))?;
    let running = live.as_ref().map_or(&Value::Null, |v| &v["running"]);
    let vault = Vault::open(home).ok();
    let secrets = vault.as_ref().map(|v| &v.data.secrets);
    let logins = vault.as_ref().map(|v| &v.data.logins);
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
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
            let has = skills::for_server(home, &config, &index, id);
            ServerRow {
                id: id.clone(),
                enabled: s.is_enabled(),
                running: status.is_some(),
                state,
                tools: index.servers.get(id).map(Vec::len),
                skills: has.notes.len() + has.skills.len() + has.offered.len(),
                problem: s
                    .is_enabled()
                    .then(|| index.problem_with_logins(id, s, secrets, logins, now))
                    .flatten()
                    .filter(|_| status.is_none()),
            }
        })
        .collect();
    Ok(Overview { service, servers })
}

/// Things worth fixing, in plain words.
pub fn notices(home: &GwHome) -> Vec<String> {
    if !Vault::exists(home) {
        return vec!["gw isn't set up yet. Run `gw setup`.".into()];
    }
    let vault = match Vault::open(home) {
        Ok(vault) => vault,
        Err(e) => return vec![format!("{e:#}.")],
    };
    let config = Config::load(home).unwrap_or_default();
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    vault
        .data
        .logins
        .iter()
        .filter(|(id, _)| config.servers.get(*id).is_some_and(Server::is_enabled))
        .filter_map(|(id, json)| {
            let why = login::expiry_warning(json, now)?;
            Some(format!(
                "{id}: {why}. Reconnect in `gw ui` or run `gw auth {id}`."
            ))
        })
        .collect()
}

pub fn status(home: &GwHome) -> Result<()> {
    for notice in notices(home) {
        println!("! {notice}");
    }
    let o = overview(home)?;
    println!("service: {}", o.service);
    for s in o.servers {
        let tools = s
            .tools
            .map_or("not cached yet".into(), |n| format!("{n} tools"));
        match &s.problem {
            Some(problem) => println!(
                "  {:<20} {:<12} {tools:<14} NOT READY: {problem}",
                s.id, s.state
            ),
            None => println!("  {:<20} {:<12} {tools}", s.id, s.state),
        }
    }
    Ok(())
}

/// Instructions for AI agents, followed by how things stand here.
pub fn guide(home: &GwHome) -> Result<()> {
    println!("{}\n## Right now on this machine\n", GUIDE.trim());
    status(home)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_urls() {
        for (url, name) in [
            ("https://mcp.notion.com/mcp", "notion"),
            ("https://example.com", "example"),
            ("https://api.shop.co.uk/x", "shop"),
            ("http://localhost:8080/mcp", "localhost"),
        ] {
            assert_eq!(name_from(url).unwrap(), name, "{url}");
        }
    }

    #[test]
    fn picks_up_only_a_fresh_google_file() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_path_buf();
        let start = SystemTime::now() - Duration::from_secs(1);
        fs::write(folder.join("client_secret_bad.json"), "{}").unwrap();
        fs::write(
            folder.join("other.json"),
            r#"{"installed":{"client_id":"x"}}"#,
        )
        .unwrap();
        assert!(downloaded_client(&folder, start).is_none());
        let good = folder.join("client_secret_1.json");
        fs::write(
            &good,
            r#"{"installed":{"client_id":"x","client_secret":"y"}}"#,
        )
        .unwrap();
        assert_eq!(downloaded_client(&folder, start).unwrap().0, good);
        let later = SystemTime::now() + Duration::from_secs(60);
        assert!(downloaded_client(&folder, later).is_none());
    }
}
