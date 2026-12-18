//! Signing in to remote servers with a browser (OAuth), done by gw itself.
//!
//! The tokens go straight into the vault and are only ever held in memory, so there is
//! no helper process and no token file.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use base64::Engine;
use rmcp::transport::auth::{
    AuthClient, AuthError, AuthorizationManager, CredentialRefreshGuard, CredentialStore,
    OAuthClientConfig, StoredCredentials,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use url::Url;

use crate::config::Server;
use crate::home::GwHome;
use crate::human;
use crate::index::Index;
use crate::vault::Vault;

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);
const REFRESH_WINDOW_SECS: u64 = 300;

/// Process-global per-server refresh locks so concurrent sessions never race on OAuth refreshes.
static REFRESH_LOCKS: LazyLock<std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>> =
    LazyLock::new(Default::default);

fn refresh_lock(id: &str) -> Arc<Mutex<()>> {
    REFRESH_LOCKS
        .lock()
        .unwrap()
        .entry(id.to_owned())
        .or_default()
        .clone()
}

struct ActiveConnect {
    url: String,
    expires_at: Instant,
}

static PENDING_CONNECTS: LazyLock<std::sync::Mutex<HashMap<String, ActiveConnect>>> =
    LazyLock::new(Default::default);

/// An active in-chat OAuth connect link waiting for the user in the background.
#[derive(Debug, Clone)]
pub struct PendingConnect {
    pub url: String,
    pub expires_in_secs: u64,
}

/// Summary of a stored OAuth login's health and metadata.
#[derive(Debug, Clone, Default)]
pub struct LoginHealth {
    #[allow(dead_code)]
    pub connected: bool,
    pub expired: bool,
    pub warning: Option<String>,
    pub expires_at: Option<u64>,
    pub has_refresh_token: bool,
    pub scopes: Vec<String>,
}

/// A signed-in account, as kept in the vault.
#[derive(Clone, Serialize, Deserialize)]
pub struct Login {
    client_id: String,
    client_secret: Option<String>,
    redirect_uri: String,
    credentials: Option<StoredCredentials>,
}

/// The app identity used to sign in, for services that don't hand one out automatically.
#[derive(Debug, PartialEq)]
pub struct App {
    pub id: String,
    pub secret: Option<String>,
}

impl App {
    /// From the JSON file Google lets you download, or plain `id` / `id:secret`.
    pub fn parse(text: &str) -> Result<Self> {
        let text = text.trim();
        if text.starts_with('{') {
            let v: serde_json::Value = serde_json::from_str(text).context("not valid JSON")?;
            let app = [&v["installed"], &v["web"], &v]
                .into_iter()
                .find(|a| a["client_id"].is_string())
                .context("no client_id in this file")?;
            return Ok(Self {
                id: app["client_id"].as_str().unwrap_or_default().into(),
                secret: app["client_secret"].as_str().map(Into::into),
            });
        }
        let (id, secret) = match text.split_once(':') {
            Some((id, secret)) => (id, Some(secret.to_owned())),
            None => (text, None),
        };
        anyhow::ensure!(!id.is_empty(), "empty client id");
        Ok(Self {
            id: id.into(),
            secret,
        })
    }
}

/// Keeps one server's tokens in the vault. Refreshed tokens are saved as they arrive.
struct VaultLogin {
    home: GwHome,
    id: String,
    login: Mutex<Login>,
    acquire_guard: bool,
}

fn store_error(e: impl std::fmt::Display) -> AuthError {
    AuthError::CredentialStoreError(e.to_string())
}

#[async_trait]
impl CredentialStore for VaultLogin {
    async fn load(&self) -> Result<Option<StoredCredentials>, AuthError> {
        Ok(self.login.lock().await.credentials.clone())
    }

    async fn save(&self, credentials: StoredCredentials) -> Result<(), AuthError> {
        let mut login = self.login.lock().await;
        login.credentials = Some(credentials);
        let json = serde_json::to_string(&*login).map_err(store_error)?;
        let (home, id) = (self.home.clone(), self.id.clone());
        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut vault = Vault::open(&home)?;
            vault.modify(|data| {
                data.logins.insert(id, json);
                Ok(())
            })
        })
        .await
        .map_err(store_error)?
        .map_err(|e| store_error(format!("{e:#}")))
    }

    async fn clear(&self) -> Result<(), AuthError> {
        self.login.lock().await.credentials = None;
        Ok(())
    }

    async fn acquire_refresh_guard(&self) -> Result<Option<CredentialRefreshGuard>, AuthError> {
        if !self.acquire_guard {
            return Ok(None);
        }
        let guard = refresh_lock(&self.id).lock_owned().await;
        Ok(Some(CredentialRefreshGuard::new(guard)))
    }
}

/// An HTTP client that adds the login's token to each request, refreshing as needed.
pub async fn client(
    home: &GwHome,
    id: &str,
    url: &str,
    login: &str,
) -> Result<AuthClient<reqwest::Client>> {
    let login: Login = serde_json::from_str(login).context("stored login is corrupt")?;
    let config = app_config(&login);
    let mut manager = AuthorizationManager::new(url).await?;
    manager.set_credential_store(VaultLogin {
        home: home.clone(),
        id: id.to_owned(),
        login: Mutex::new(login),
        acquire_guard: true,
    });
    if !manager.initialize_from_store().await? {
        bail!("{id} needs signing in again: run `gw auth {id}`");
    }
    // Again, now with the client secret.
    manager.configure_client(config)?;
    Ok(AuthClient::new(reqwest::Client::new(), manager))
}

/// Proactively refresh a stored OAuth access token when it is within 5 minutes of expiry
/// (or expired) and a valid refresh token is available. Returns `true` if refreshed.
pub async fn refresh_if_needed(home: &GwHome, id: &str, url: &str) -> Result<bool> {
    let _guard = refresh_lock(id).lock_owned().await;
    let stored = {
        let (home, id) = (home.clone(), id.to_owned());
        tokio::task::spawn_blocking(move || -> Result<Option<String>> {
            Ok(Vault::open(&home)?.data.logins.remove(&id))
        })
        .await??
    };
    let Some(login_json) = stored else {
        return Ok(false);
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&login_json) else {
        return Ok(false);
    };
    let creds = &val["credentials"];
    let Some(tokens) = creds.get("token_response").filter(|t| t.is_object()) else {
        return Ok(false);
    };
    let has_refresh = tokens
        .get("refresh_token")
        .is_some_and(|r| !r.is_null() && r.as_str().is_none_or(|s| !s.is_empty()));
    if !has_refresh {
        return Ok(false);
    }
    let Some(received) = creds["token_received_at"].as_u64() else {
        return Ok(false);
    };
    // If the refresh token itself has already expired, we cannot refresh.
    if let Some(refresh_life) = tokens["refresh_token_expires_in"].as_u64()
        && received.saturating_add(refresh_life) <= now
    {
        return Ok(false);
    }
    let Some(expires_in) = tokens["expires_in"].as_u64() else {
        return Ok(false);
    };
    let remaining = received.saturating_add(expires_in).saturating_sub(now);
    if remaining > REFRESH_WINDOW_SECS {
        return Ok(false);
    }

    let login: Login = serde_json::from_str(&login_json).context("stored login is corrupt")?;
    let config = app_config(&login);
    let mut manager = AuthorizationManager::new(url).await?;
    manager.set_credential_store(VaultLogin {
        home: home.clone(),
        id: id.to_owned(),
        login: Mutex::new(login),
        acquire_guard: false,
    });
    if !manager.initialize_from_store().await? {
        return Ok(false);
    }
    manager.configure_client(config)?;
    manager.refresh_token().await?;
    Ok(true)
}

fn app_config(login: &Login) -> OAuthClientConfig {
    let config = OAuthClientConfig::new(&login.client_id, &login.redirect_uri);
    match &login.client_secret {
        Some(secret) => config.with_client_secret(secret),
        None => config,
    }
}

struct PreparedOauth {
    listener: TcpListener,
    listener6: Option<TcpListener>,
    port: u16,
    manager: AuthorizationManager,
    auth_url: Url,
}

async fn prepare_oauth(
    home: &GwHome,
    id: &str,
    server: &Server,
    app: Option<App>,
) -> Result<PreparedOauth> {
    let url = server.url.as_deref().context("not a remote server")?;
    let oauth = server.oauth.clone().unwrap_or_default();

    let listener = TcpListener::bind(("127.0.0.1", oauth.port.unwrap_or(0)))
        .await
        .context("opening a local port for the sign-in")?;
    let port = listener.local_addr()?.port();
    // `localhost` is what most services accept; browsers may try IPv6 first.
    let listener6 = TcpListener::bind(("::1", port)).await.ok();
    let redirect_uri = format!("http://localhost:{port}/callback");

    let mut manager = AuthorizationManager::new(url).await?;
    let found = manager
        .resolve_metadata()
        .await
        .with_context(|| format!("{id} doesn't offer browser sign-in (it may need a token)"))?;
    manager.set_metadata(found.metadata);
    let scopes = match oauth.scopes.is_empty() {
        true => manager.select_initial_scopes(&[]).await,
        false => oauth.scopes.clone(),
    };
    let scopes: Vec<&str> = scopes.iter().map(String::as_str).collect();

    let login = match app {
        Some(app) => Login {
            client_id: app.id,
            client_secret: app.secret,
            redirect_uri,
            credentials: None,
        },
        None => {
            let app = manager
                .register_client("gw", &redirect_uri, &scopes)
                .await
                .with_context(|| {
                    format!("{id} won't let gw sign in by itself; it needs its own app or a token")
                })?;
            Login {
                client_id: app.client_id,
                client_secret: app.client_secret,
                redirect_uri,
                credentials: None,
            }
        }
    };
    manager.configure_client(app_config(&login))?;
    manager.set_credential_store(VaultLogin {
        home: home.clone(),
        id: id.to_owned(),
        login: Mutex::new(login),
        acquire_guard: true,
    });

    let mut page = Url::parse(&manager.get_authorization_url(&scopes).await?)?;
    if page.host_str() == Some("accounts.google.com") {
        // Or Google asks again every hour. Let people pick among several accounts too.
        page.query_pairs_mut()
            .append_pair("access_type", "offline")
            .append_pair("prompt", "select_account consent");
    }
    Ok(PreparedOauth {
        listener,
        listener6,
        port,
        manager,
        auth_url: page,
    })
}

/// Open the browser, wait for the person to sign in, keep the tokens.
pub async fn sign_in(home: &GwHome, id: &str, server: &Server, app: Option<App>) -> Result<()> {
    let PreparedOauth {
        listener,
        listener6,
        manager,
        auth_url,
        ..
    } = prepare_oauth(home, id, server, app).await?;
    let callback = human::with_link(&format!("Sign in to {id}"), auth_url.as_str(), async {
        let callback = wait_for_callback(listener, listener6);
        match tokio::time::timeout(SIGN_IN_TIMEOUT, callback).await {
            Ok(callback) => callback,
            Err(_) => bail!("nobody signed in within 5 minutes; run `gw auth {id}` to try again"),
        }
    })
    .await?;
    let Callback {
        code,
        state,
        issuer,
    } = callback;
    manager
        .exchange_code_for_token_with_issuer(&code, &state, issuer.as_deref())
        .await
        .context("finishing the sign-in")?;
    Index::clear_problem(home, id);
    save_identity_from_vault(home, id).await;
    Ok(())
}

/// Start a background OAuth listener and return a short local link the user can click in chat.
/// Does NOT auto-open the browser. Repeated calls within the 5-minute window reuse the active link.
pub async fn start_connect_link(
    home: &GwHome,
    id: &str,
    server: &Server,
    app: Option<App>,
) -> Result<PendingConnect> {
    {
        let mut pending = PENDING_CONNECTS.lock().unwrap();
        let now = Instant::now();
        if let Some(active) = pending.get(id) {
            if active.expires_at > now {
                return Ok(PendingConnect {
                    url: active.url.clone(),
                    expires_in_secs: active.expires_at.saturating_duration_since(now).as_secs(),
                });
            }
            pending.remove(id);
        }
    }

    let PreparedOauth {
        listener,
        listener6,
        port,
        manager,
        auth_url,
    } = prepare_oauth(home, id, server, app).await?;

    let nonce = random_nonce_hex();
    let connect_path = format!("/connect/{nonce}");
    let connect_url = format!("http://127.0.0.1:{port}{connect_path}");
    let expires_at = Instant::now() + SIGN_IN_TIMEOUT;

    PENDING_CONNECTS.lock().unwrap().insert(
        id.to_owned(),
        ActiveConnect {
            url: connect_url.clone(),
            expires_at,
        },
    );

    let bg_home = home.clone();
    let bg_id = id.to_owned();
    let bg_url = connect_url.clone();
    let auth_url_str = auth_url.to_string();

    tokio::spawn(async move {
        let _ = tokio::time::timeout(
            SIGN_IN_TIMEOUT,
            serve_connect_link(
                &bg_home,
                &bg_id,
                listener,
                listener6,
                &connect_path,
                &auth_url_str,
                manager,
            ),
        )
        .await;
        let mut pending = PENDING_CONNECTS.lock().unwrap();
        if pending.get(&bg_id).is_some_and(|a| a.url == bg_url) {
            pending.remove(&bg_id);
        }
    });

    Ok(PendingConnect {
        url: connect_url,
        expires_in_secs: SIGN_IN_TIMEOUT.as_secs(),
    })
}

async fn serve_connect_link(
    home: &GwHome,
    id: &str,
    v4: TcpListener,
    v6: Option<TcpListener>,
    connect_path: &str,
    auth_url: &str,
    manager: AuthorizationManager,
) {
    loop {
        let stream = match &v6 {
            Some(v6) => tokio::select! {
                conn = v4.accept() => conn,
                conn = v6.accept() => conn,
            },
            None => v4.accept().await,
        };
        let Ok((stream, _)) = stream else {
            break;
        };
        let handled = tokio::time::timeout(
            Duration::from_secs(10),
            handle_connect_request(stream, connect_path, auth_url, id, &manager),
        )
        .await;
        if let Ok(Ok(true)) = handled {
            Index::clear_problem(home, id);
            save_identity_from_vault(home, id).await;
            break;
        }
    }
}

/// Returns `Ok(true)` once the OAuth callback completed (success or refusal).
async fn handle_connect_request(
    stream: TcpStream,
    connect_path: &str,
    auth_url: &str,
    id: &str,
    manager: &AuthorizationManager,
) -> Result<bool> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).await?;
    let path = line.split(' ').nth(1).unwrap_or("/");
    let url = Url::parse("http://localhost")?.join(path)?;
    if url.path() == connect_path {
        let reply = format!(
            "HTTP/1.1 302 Found\r\nLocation: {auth_url}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        stream.get_mut().write_all(reply.as_bytes()).await?;
        stream.get_mut().shutdown().await?;
        return Ok(false);
    }
    let get = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    let (done, status, text) = match (url.path(), get("code"), get("state"), get("error")) {
        ("/callback", Some(code), Some(state), _) => {
            let issuer = get("iss");
            match manager
                .exchange_code_for_token_with_issuer(&code, &state, issuer.as_deref())
                .await
            {
                Ok(_) => (
                    true,
                    "200 OK",
                    format!(
                        "Connected {id} to gw. You can close this tab and return to your chat."
                    ),
                ),
                Err(_) => (
                    true,
                    "200 OK",
                    format!(
                        "Could not finish connecting {id}. You can close this tab and try again."
                    ),
                ),
            }
        }
        ("/callback", _, _, Some(_)) => (
            true,
            "200 OK",
            "The sign-in did not work. You can close this tab.".to_owned(),
        ),
        _ => (false, "404 Not Found", String::new()),
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>gw</title><body style=\"font:18px system-ui;margin:20vh auto;text-align:center\">{text}"
    );
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.get_mut().write_all(reply.as_bytes()).await?;
    stream.get_mut().shutdown().await?;
    Ok(done)
}

async fn save_identity_from_vault(home: &GwHome, id: &str) {
    let (home_bg, id_bg) = (home.clone(), id.to_owned());
    let ident = tokio::task::spawn_blocking(move || -> Option<String> {
        let vault = Vault::open(&home_bg).ok()?;
        let json = vault.data.logins.get(&id_bg)?;
        extract_identity(json)
    })
    .await
    .ok()
    .flatten();
    if let Some(ident) = ident {
        Index::set_identity(home, id, &ident);
    }
}

fn random_nonce_hex() -> String {
    use std::io::Read;
    let mut bytes = [0u8; 16];
    let filled = std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !filled {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        bytes.copy_from_slice(&nanos.to_le_bytes());
    }
    let mut hex = String::with_capacity(32);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

struct Callback {
    code: String,
    state: String,
    issuer: Option<String>,
}

async fn wait_for_callback(v4: TcpListener, v6: Option<TcpListener>) -> Result<Callback> {
    loop {
        let stream = match &v6 {
            Some(v6) => tokio::select! {
                conn = v4.accept() => conn,
                conn = v6.accept() => conn,
            },
            None => v4.accept().await,
        };
        let (stream, _) = stream?;
        // Browsers open spare connections that may never send anything.
        let handled = tokio::time::timeout(Duration::from_secs(5), handle(stream)).await;
        if let Ok(Ok(Some(result))) = handled {
            return result;
        }
    }
}

/// `None` for anything that isn't the sign-in coming back.
async fn handle(stream: TcpStream) -> Result<Option<Result<Callback>>> {
    let mut stream = BufReader::new(stream);
    let mut line = String::new();
    stream.read_line(&mut line).await?;
    let path = line.split(' ').nth(1).unwrap_or("/");
    let url = Url::parse("http://localhost")?.join(path)?;
    let get = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    let result = match (url.path(), get("code"), get("state"), get("error")) {
        ("/callback", Some(code), Some(state), _) => Some(Ok(Callback {
            code,
            state,
            issuer: get("iss"),
        })),
        ("/callback", _, _, Some(error)) => {
            let detail = get("error_description").unwrap_or_default();
            Some(Err(anyhow::anyhow!(
                "the sign-in was refused: {error} {detail}"
            )))
        }
        _ => None,
    };
    let (status, text) = match &result {
        Some(Ok(_)) => ("200 OK", "Signed in. You can close this tab."),
        Some(Err(_)) => (
            "200 OK",
            "The sign-in did not work. You can close this tab.",
        ),
        None => ("404 Not Found", ""),
    };
    let body = format!(
        "<!doctype html><meta charset=utf-8><title>gw</title><body style=\"font:18px system-ui;margin:20vh auto;text-align:center\">{text}"
    );
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.get_mut().write_all(reply.as_bytes()).await?;
    stream.get_mut().shutdown().await?;
    Ok(result)
}

/// Warn this long before a sign-in stops working.
const WARN_BEFORE_SECS: u64 = 3 * 24 * 3600;

/// Why a stored sign-in has stopped working, or is about to: `None` while it's fine.
///
/// Access tokens that can be refreshed are fine however short-lived they are. What ends a
/// sign-in is a refresh token with a lifetime the service announced
/// (`refresh_token_expires_in`, as Google sends for time-limited access), or an access
/// token that can't be refreshed at all.
pub fn expiry_warning(login_json: &str, now: u64) -> Option<String> {
    let login: serde_json::Value = serde_json::from_str(login_json).ok()?;
    let creds = &login["credentials"];
    let Some(tokens) = creds.get("token_response").filter(|t| t.is_object()) else {
        return Some("not signed in".into());
    };
    let received = creds["token_received_at"].as_u64()?;
    let lifetime = match tokens.get("refresh_token") {
        Some(r) if !r.is_null() => tokens["refresh_token_expires_in"].as_u64()?,
        _ => tokens["expires_in"].as_u64()?,
    };
    let left = (received + lifetime).saturating_sub(now);
    match left {
        0 => Some("sign-in expired".into()),
        s if s < WARN_BEFORE_SECS => Some(format!("sign-in expires in {}", human_span(s))),
        _ => None,
    }
}

/// Inspect a stored login's health: whether connected, expired, expiry timestamp, refresh
/// token presence, scopes, and human-readable warning.
pub fn health(login_json: &str, now: u64) -> LoginHealth {
    let Ok(login) = serde_json::from_str::<serde_json::Value>(login_json) else {
        return LoginHealth::default();
    };
    let creds = &login["credentials"];
    let Some(tokens) = creds.get("token_response").filter(|t| t.is_object()) else {
        return LoginHealth {
            connected: false,
            expired: false,
            warning: Some("not signed in".into()),
            ..Default::default()
        };
    };
    let has_refresh_token = tokens
        .get("refresh_token")
        .is_some_and(|r| !r.is_null() && r.as_str().is_none_or(|s| !s.is_empty()));
    let received = creds["token_received_at"].as_u64();
    let lifetime = if has_refresh_token {
        tokens["refresh_token_expires_in"].as_u64()
    } else {
        tokens["expires_in"].as_u64()
    };
    let expires_at = received.zip(lifetime).map(|(r, l)| r.saturating_add(l));
    let expired = expires_at.is_some_and(|exp| exp <= now);
    let scopes = extract_scopes(creds, tokens);
    LoginHealth {
        connected: true,
        expired,
        warning: expiry_warning(login_json, now),
        expires_at,
        has_refresh_token,
        scopes,
    }
}

fn extract_scopes(creds: &serde_json::Value, tokens: &serde_json::Value) -> Vec<String> {
    if let Some(s) = tokens["scope"].as_str() {
        return s.split_whitespace().map(str::to_owned).collect();
    }
    for arr in [tokens.get("scopes"), creds.get("granted_scopes")] {
        if let Some(items) = arr.and_then(|v| v.as_array()) {
            let scopes: Vec<String> = items
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            if !scopes.is_empty() {
                return scopes;
            }
        }
    }
    Vec::new()
}

/// Best-effort extraction of a human-readable account identity (email or workspace name)
/// from a stored OAuth login JSON. Never panics, never logs tokens.
pub fn extract_identity(login_json: &str) -> Option<String> {
    let login: serde_json::Value = serde_json::from_str(login_json).ok()?;
    let tokens = login["credentials"]
        .get("token_response")
        .filter(|t| t.is_object())?;

    // 1. JWT id_token payload (email / preferred_username / name).
    let id_token = tokens
        .get("id_token")
        .or_else(|| tokens.get("extra_fields").and_then(|e| e.get("id_token")))
        .and_then(|v| v.as_str());
    if let Some(jwt) = id_token
        && let Some(payload) = jwt.split('.').nth(1)
        && let Ok(bytes) =
            base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(payload.trim_end_matches('='))
        && let Ok(claims) = serde_json::from_slice::<serde_json::Value>(&bytes)
    {
        for key in ["email", "preferred_username", "name"] {
            if let Some(val) = non_empty_str(&claims[key]) {
                return Some(val);
            }
        }
    }

    // 2. Direct token_response fields (Notion, Slack, generic OAuth providers).
    let roots = [Some(tokens), tokens.get("extra_fields")];
    for root in roots.into_iter().flatten() {
        let candidates = [
            &root["owner"]["user"]["person"]["email"],
            &root["workspace_name"],
            &root["email"],
            &root["account_email"],
            &root["user"]["email"],
            &root["team"]["name"],
        ];
        for candidate in candidates {
            if let Some(val) = non_empty_str(candidate) {
                return Some(val);
            }
        }
    }
    None
}

fn non_empty_str(v: &serde_json::Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn human_span(secs: u64) -> String {
    let plural = |n: u64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    match secs {
        s if s >= 2 * 86_400 => plural(s / 86_400, "day"),
        s if s >= 3_600 => plural(s / 3_600, "hour"),
        s => plural((s / 60).max(1), "minute"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_formats() {
        let app = |id: &str, secret: Option<&str>| App {
            id: id.into(),
            secret: secret.map(Into::into),
        };
        let google = r#"{"installed":{"client_id":"a.apps","client_secret":"s","auth_uri":"x"}}"#;
        assert_eq!(App::parse(google).unwrap(), app("a.apps", Some("s")));
        assert_eq!(App::parse("abc:def\n").unwrap(), app("abc", Some("def")));
        assert_eq!(App::parse("abc").unwrap(), app("abc", None));
        assert!(App::parse("{\"x\":1}").is_err());
        assert!(App::parse("").is_err());
    }

    #[test]
    fn warns_before_a_sign_in_ends() {
        let day = 86_400;
        let login = |tokens: serde_json::Value| {
            serde_json::json!({"client_id": "c", "credentials": {
                "client_id": "c", "token_response": tokens, "token_received_at": 1000}})
            .to_string()
        };
        let warn = |json: &str, now| expiry_warning(json, now);
        // Refreshable with no announced end: fine, even long after the access token.
        let forever = login(
            serde_json::json!({"access_token": "a", "token_type": "bearer",
            "expires_in": 3600, "refresh_token": "r"}),
        );
        assert_eq!(warn(&forever, 1000 + 30 * day), None);
        // Google-style time-limited access: warned in the last three days.
        let week = login(
            serde_json::json!({"access_token": "a", "token_type": "bearer",
            "expires_in": 3600, "refresh_token": "r", "refresh_token_expires_in": 7 * day}),
        );
        assert_eq!(warn(&week, 1000 + 3 * day), None);
        assert_eq!(
            warn(&week, 1000 + 5 * day).unwrap(),
            "sign-in expires in 2 days"
        );
        assert_eq!(warn(&week, 1000 + 7 * day).unwrap(), "sign-in expired");
        // No refresh token: the access token is all there is.
        let once = login(
            serde_json::json!({"access_token": "a", "token_type": "bearer",
            "expires_in": 3600}),
        );
        assert_eq!(
            warn(&once, 1000 + 1800).unwrap(),
            "sign-in expires in 30 minutes"
        );
        let none = serde_json::json!({"client_id": "c", "credentials": null}).to_string();
        assert_eq!(warn(&none, 0).unwrap(), "not signed in");

        // LoginHealth check.
        let h = health(&week, 1000 + 7 * day);
        assert!(h.connected);
        assert!(h.expired);
        assert!(h.has_refresh_token);
        assert_eq!(h.expires_at, Some(1000 + 7 * day));

        let with_scopes = login(serde_json::json!({
            "access_token": "a",
            "token_type": "bearer",
            "expires_in": 3600,
            "refresh_token": "r",
            "scope": "openid email profile"
        }));
        let h = health(&with_scopes, 1100);
        assert!(h.connected);
        assert!(!h.expired);
        assert_eq!(h.scopes, vec!["openid", "email", "profile"]);
    }

    #[test]
    fn extracts_identity_from_jwt_and_provider_fields() {
        let header = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(r#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(r#"{"sub":"123","email":"aymendnb@gmail.com","name":"Aymen"}"#);
        let jwt = format!("{header}.{payload}.sig");
        let google_login = serde_json::json!({
            "client_id": "c",
            "credentials": {
                "client_id": "c",
                "token_response": {
                    "access_token": "tok",
                    "id_token": jwt
                }
            }
        })
        .to_string();
        assert_eq!(
            extract_identity(&google_login).as_deref(),
            Some("aymendnb@gmail.com")
        );

        let notion_login = serde_json::json!({
            "client_id": "c",
            "credentials": {
                "client_id": "c",
                "token_response": {
                    "access_token": "tok",
                    "workspace_name": "Acme HQ",
                    "owner": {
                        "user": {
                            "person": { "email": "alice@acme.io" }
                        }
                    }
                }
            }
        })
        .to_string();
        assert_eq!(
            extract_identity(&notion_login).as_deref(),
            Some("alice@acme.io")
        );

        let workspace_only = serde_json::json!({
            "client_id": "c",
            "credentials": {
                "client_id": "c",
                "token_response": {
                    "access_token": "tok",
                    "workspace_name": "Acme HQ"
                }
            }
        })
        .to_string();
        assert_eq!(
            extract_identity(&workspace_only).as_deref(),
            Some("Acme HQ")
        );

        assert_eq!(extract_identity("not json"), None);
    }
}
