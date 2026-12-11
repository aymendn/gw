//! Signing in to remote servers with a browser (OAuth), done by gw itself.
//!
//! The tokens go straight into the vault and are only ever held in memory, so there is
//! no helper process and no token file.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use async_trait::async_trait;
use rmcp::transport::auth::{
    AuthClient, AuthError, AuthorizationManager, CredentialStore, OAuthClientConfig,
    StoredCredentials,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;
use url::Url;

use crate::config::Server;
use crate::home::GwHome;
use crate::human;
use crate::vault::Vault;

const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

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
    });
    if !manager.initialize_from_store().await? {
        bail!("{id} needs signing in again: run `gw auth {id}`");
    }
    // Again, now with the client secret.
    manager.configure_client(config)?;
    Ok(AuthClient::new(reqwest::Client::new(), manager))
}

fn app_config(login: &Login) -> OAuthClientConfig {
    let config = OAuthClientConfig::new(&login.client_id, &login.redirect_uri);
    match &login.client_secret {
        Some(secret) => config.with_client_secret(secret),
        None => config,
    }
}

/// Open the browser, wait for the person to sign in, keep the tokens.
pub async fn sign_in(home: &GwHome, id: &str, server: &Server, app: Option<App>) -> Result<()> {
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
    });

    let mut page = Url::parse(&manager.get_authorization_url(&scopes).await?)?;
    if page.host_str() == Some("accounts.google.com") {
        // Or Google asks again every hour. Let people pick among several accounts too.
        page.query_pairs_mut()
            .append_pair("access_type", "offline")
            .append_pair("prompt", "select_account consent");
    }
    let callback = human::with_link(&format!("Sign in to {id}"), page.as_str(), async {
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
    Ok(())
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
    }
}
