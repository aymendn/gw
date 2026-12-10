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
use crate::config::{self, Auth, Config, Server};
use crate::downstream::{self, NeedsSignIn, Stderr};
use crate::home::GwHome;
use crate::index::Index;
use crate::vault::Vault;
use crate::{agents, human, keystore, login, passphrase, sandbox, service, skills, trust};

const GUIDE: &str = include_str!("../templates/guide.md");

/// Google's page that makes a personal app key in one step, with everything preselected.
const GOOGLE_SETUP: &str = "https://console.cloud.google.com/auth/overview/personal?apis=ws,wsmcp,tasksmcp&clientType=desktop&isAgent=true";

pub fn runtime() -> Result<tokio::runtime::Runtime> {
    Ok(tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?)
}

/// Create the vault and connect the AI agents. Safe to run again.
pub fn setup(home: &GwHome, with_agents: bool) -> Result<()> {
    home.ensure()?;
    fs::create_dir_all(home.skills())?;
    if !home.config().exists() {
        config::edit(home, |_| Ok(()))?;
    }
    if Vault::exists(home) {
        println!("Vault: already there.");
        unlock(home)?;
    } else {
        let keys = keystore::default_store()?;
        let code = passphrase::recovery_code()?;
        let mut vault = Vault::init(home, keys.as_ref(), &code)?;
        println!(
            "Vault: created. This computer opens it by itself (key kept in: {}).",
            keys.name()
        );
        offer_code(&mut vault, &code)?;
    }
    if with_agents {
        agents::run(false)?;
    }
    println!("Next: `gw add <app>`. See what there is with `gw apps`.");
    Ok(())
}

/// Show the recovery code to the person, and remember whether they kept it.
fn offer_code(vault: &mut Vault, code: &age::secrecy::SecretString) -> Result<()> {
    let saved = human::show_code(
        "Your gw recovery code. Keep it in your password manager. You only need it on a new computer, or if this one loses its keychain.",
        code.expose_secret(),
    );
    if saved {
        vault.modify(|data| {
            data.recovery_saved = true;
            Ok(())
        })?;
        println!("Recovery code: saved.");
    } else {
        println!("Recovery code: NOT saved yet. Run `gw vault recovery` to get one.");
    }
    Ok(())
}

/// New recovery code and key. Works for anyone who has forgotten the old one, as long as
/// this computer still opens the vault.
pub fn new_recovery_code(home: &GwHome) -> Result<()> {
    let mut vault = open_approved(
        home,
        "Replace your gw recovery code? The old one stops working.",
    )?;
    let code = passphrase::recovery_code()?;
    vault.rekey(keystore::default_store()?.as_ref(), &code)?;
    offer_code(&mut vault, &code)
}

pub fn change_passphrase(home: &GwHome) -> Result<()> {
    let mut vault = open_approved(
        home,
        "Set your own gw passphrase? It replaces the recovery code.",
    )?;
    vault.rekey(
        keystore::default_store()?.as_ref(),
        &passphrase::choose_new()?,
    )?;
    vault.modify(|data| {
        data.recovery_saved = true;
        Ok(())
    })?;
    println!("Done. Your old recovery code or passphrase no longer works.");
    Ok(())
}

fn open_approved(home: &GwHome, question: &str) -> Result<Vault> {
    let keys = keystore::default_store()?;
    let vault = Vault::open(home, keys.as_ref(), passphrase::existing)?;
    ensure!(
        human::approve(question) == human::Answer::Approved,
        "not approved"
    );
    Ok(vault)
}

/// Ask for the recovery code now if needed, while there is a person around.
fn unlock(home: &GwHome) -> Result<Vault> {
    let keys = keystore::default_store()?;
    ensure!(Vault::exists(home), "gw isn't set up yet; run `gw setup`");
    Vault::open(home, keys.as_ref(), passphrase::existing)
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
        println!("{mark} {name:<14} {}: {}", app.title, app.about);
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
    let mut adding: Vec<(String, toml::Table, Option<catalog::App>)> = Vec::new();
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
        if !known {
            config::set_server(home, &id, &table)?;
        }
        if let Some(skill) = app.as_ref().and_then(|a| a.skill.as_deref()) {
            write_skill(home, skill)?;
        }
        if args.no_connect {
            println!("{id}: added. Connect it with `gw auth {id}`.");
            continue;
        }
        connect(home, &id, app.as_ref(), account, !known, false).await?;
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

fn write_skill(home: &GwHome, name: &str) -> Result<()> {
    let path = home.skills().join(format!("{name}.md"));
    if let Some(body) = catalog::skill(name)
        && !path.exists()
    {
        fs::create_dir_all(home.skills())?;
        fs::write(path, body)?;
    }
    Ok(())
}

/// Approval, secrets, sign-in, first connection. Everything the person must do happens
/// in dialogs and the browser, so an agent can run this for them.
async fn connect(
    home: &GwHome,
    id: &str,
    app: Option<&catalog::App>,
    account: Option<&str>,
    just_added: bool,
    sign_in_again: bool,
) -> Result<()> {
    let config = Config::load(home)?;
    let server = config.server(id)?;
    let mut vault = unlock(home)?;
    if let Err(e) = trust::check(&config, id, server, &mut vault) {
        // Declined: leave no trace of it.
        if just_added {
            config::remove_server(home, id)?;
        }
        return Err(e);
    }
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
    let mut result = downstream::start(home, &config, id, server, Stderr::Log).await;
    if server.uses_browser() && result.as_ref().is_err_and(|e| e.is::<NeedsSignIn>()) {
        sign_in(home, id, server, &vault).await?;
        result = downstream::start(home, &config, id, server, Stderr::Log).await;
    }
    let running = result?;
    println!("{id}: ready, {} tools.", running.tools.len());
    downstream::stop(running).await;
    Ok(())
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
        "{id}: Google needs a one-time step for each account. In the page that just opened:
  1. Check the account at the top right is the one to connect.
  2. Choose \"Create a new project\", agree, and continue until you see \"Download JSON\".
  3. Download it. gw picks the file up by itself.
If no page opened: {GOOGLE_SETUP}"
    );
    let since = SystemTime::now() - Duration::from_secs(5);
    human::open_browser(GOOGLE_SETUP);
    let folder = dirs::download_dir().context("no Downloads folder")?;
    for _ in 0..600 {
        if let Some((path, text)) = downloaded_client(&folder, since) {
            println!("Got it. You can delete {}.", path.display());
            return Ok(text);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    bail!(
        "no file arrived within 10 minutes. With the downloaded file: `gw secret set google_client --file FILE`, then `gw auth {id}`"
    )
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
    let mut vault = unlock(home)?;
    let found = config::remove_server(home, id)?;
    vault.modify(|data| {
        data.files.remove(id);
        data.logins.remove(id);
        data.approved.remove(id);
        Ok(())
    })?;
    ensure!(found, "no server named {id}");
    println!("Removed {id}.");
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
        println!("Nothing added yet. See `gw apps`.");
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
            let all = catalog::all();
            let (name, account) = match id.split_once('-') {
                Some((name, account)) if !all.contains_key(id) => (name, Some(account)),
                _ => (id, None),
            };
            connect(home, id, all.get(name), account, false, true).await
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

/// Things worth fixing, in plain words.
pub fn notices(home: &GwHome) -> Vec<String> {
    if !Vault::exists(home) {
        return vec!["gw isn't set up yet. Run `gw setup`.".into()];
    }
    let mut out = Vec::new();
    match keystore::default_store() {
        Ok(keys) => match Vault::open(home, keys.as_ref(), passphrase::without_prompt) {
            Ok(vault) if !vault.data.recovery_saved => {
                out.push("No recovery code saved yet. Run `gw vault recovery`.".into());
            }
            Ok(_) => {}
            Err(e) => out.push(format!("{e:#}.")),
        },
        Err(e) => out.push(format!("Key storage: {e:#}.")),
    }
    out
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
            .map_or("not indexed".into(), |n| format!("{n} tools"));
        println!("  {:<20} {:<12} {}", s.id, s.state, tools);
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
