//! `~/.gw/config.toml`: servers and rules. Secrets only appear as `secret:<name>`.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;

use crate::home::GwHome;

const SECRET_PREFIX: &str = "secret:";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Stop a server after this long without a call.
    pub idle_minutes: u64,
    /// Exit the whole service after this long with no clients connected.
    pub exit_minutes: u64,
    /// What happens when a tool needs confirmation.
    pub confirm: ConfirmMode,
    /// Extra folders searched first for server commands.
    pub path: Vec<String>,
    pub servers: BTreeMap<String, Server>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            idle_minutes: 10,
            exit_minutes: 15,
            confirm: ConfirmMode::Dialog,
            path: Vec::new(),
            servers: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfirmMode {
    /// Ask the person with a native dialog.
    Dialog,
    /// Refuse anything that would need confirmation (read-only gateway).
    Deny,
    /// Never ask.
    Off,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Server {
    pub enabled: Option<bool>,
    /// Skill file to use; defaults to the server's own name.
    pub skill: Option<String>,

    // A local server...
    pub command: Option<String>,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    /// Files written into the server's HOME before it starts: path -> `secret:<name>`.
    pub files: BTreeMap<String, String>,

    // ...or a remote one.
    pub url: Option<String>,
    pub bearer: Option<String>,
    pub headers: BTreeMap<String, String>,

    // Rules: tool name patterns (`*` allowed). deny > confirm > allow > automatic.
    pub allow: Vec<String>,
    pub confirm: Vec<String>,
    pub deny: Vec<String>,

    pub start_timeout_secs: Option<u64>,
    pub call_timeout_secs: Option<u64>,
    pub auth: Option<Auth>,
}

/// How `gw auth <server>` signs in. Without this, it starts the server and waits.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Auth {
    /// Run this command in the server's HOME (for example `npx some-server auth`)...
    pub command: Option<String>,
    pub args: Vec<String>,
    /// ...or start the server and call this tool.
    pub tool: Option<String>,
    pub tool_args: Option<toml::Table>,
}

impl Server {
    pub fn is_enabled(&self) -> bool {
        self.enabled.unwrap_or(true)
    }

    pub fn needs_secrets(&self) -> bool {
        !self.files.is_empty()
            || self
                .env
                .values()
                .chain(self.headers.values())
                .chain(&self.bearer)
                .any(|v| v.starts_with(SECRET_PREFIX))
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.command.is_some() != self.url.is_some(),
            "set exactly one of `command` (local) or `url` (remote)"
        );
        if let Some(url) = &self.url {
            let local = ["http://127.0.0.1", "http://localhost", "http://[::1]"]
                .iter()
                .any(|p| url.starts_with(p));
            ensure!(
                url.starts_with("https://") || local,
                "`url` must use https (plain http would leak the token)"
            );
        }
        // Arguments are visible to every process on the machine (`ps`).
        for arg in self
            .args
            .iter()
            .chain(self.auth.iter().flat_map(|a| &a.args))
        {
            ensure!(
                !arg.contains(SECRET_PREFIX),
                "secrets can't go in `args` (visible to other programs); use `env` or `files`"
            );
        }
        for (path, value) in &self.files {
            ensure!(
                safe_relative(Path::new(path)),
                "`files` path {path:?} must be relative, without `..`"
            );
            ensure!(
                value.starts_with(SECRET_PREFIX),
                "`files` value for {path:?} must be `secret:<name>`"
            );
        }
        Ok(())
    }
}

pub fn safe_relative(path: &Path) -> bool {
    path.components().next().is_some()
        && path.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Server ids become folder names and tool prefixes.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

impl Config {
    /// A missing file is an empty config.
    pub fn load(home: &GwHome) -> Result<Self> {
        let path = home.config();
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).with_context(|| format!("in {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn parse(text: &str) -> Result<Self> {
        let config: Self = toml::from_str(text)?;
        for (id, server) in &config.servers {
            ensure!(
                valid_id(id),
                "server name {id:?} may only use letters, digits, '-' and '_'"
            );
            server.validate().with_context(|| format!("server {id}"))?;
        }
        Ok(config)
    }

    pub fn enabled(&self) -> impl Iterator<Item = (&String, &Server)> {
        self.servers.iter().filter(|(_, s)| s.is_enabled())
    }

    pub fn server(&self, id: &str) -> Result<&Server> {
        match self.servers.get(id) {
            Some(s) if s.is_enabled() => Ok(s),
            Some(_) => bail!("server {id} is disabled in config.toml"),
            None => bail!("no server named {id} in config.toml"),
        }
    }
}

/// Replace `secret:<name>` with the secret's value; other values pass through.
pub fn resolve(value: &str, secrets: &BTreeMap<String, String>) -> Result<String> {
    match value.strip_prefix(SECRET_PREFIX) {
        None => Ok(value.to_owned()),
        Some(name) => secrets
            .get(name)
            .cloned()
            .with_context(|| format!("no secret named {name} (run `gw secret set {name}`)")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_resolves() {
        let c = Config::parse(
            r#"
            [servers.clickup]
            command = "npx"
            args = ["-y", "x"]
            env = { TOKEN = "secret:clickup" }
            [servers.off]
            enabled = false
            url = "https://example.com/mcp"
            "#,
        )
        .unwrap();
        assert_eq!(c.idle_minutes, 10);
        assert_eq!(c.enabled().count(), 1);
        assert!(c.server("off").is_err());
        assert!(c.server("clickup").unwrap().needs_secrets());

        let secrets = BTreeMap::from([("clickup".to_string(), "pk".to_string())]);
        assert_eq!(resolve("secret:clickup", &secrets).unwrap(), "pk");
        assert_eq!(resolve("plain", &secrets).unwrap(), "plain");
        assert!(resolve("secret:nope", &secrets).is_err());
    }

    #[test]
    fn starter_config_is_valid_and_all_off() {
        let c = Config::parse(include_str!("../templates/config.toml")).unwrap();
        assert_eq!(c.servers.len(), 6);
        assert_eq!(c.enabled().count(), 0);
    }

    #[test]
    fn rejects_unsafe_config() {
        for bad in [
            "[servers.\"../x\"]\ncommand = \"a\"",
            "[servers.a]\ncommand = \"a\"\nurl = \"https://b\"",
            "[servers.a]\nargs = [\"x\"]",
            "[servers.a]\ncommand = \"a\"\nargs = [\"--key=secret:k\"]",
            "[servers.a]\ncommand = \"a\"\nfiles = { \"../x\" = \"secret:k\" }",
            "[servers.a]\ncommand = \"a\"\nfiles = { \"/x\" = \"secret:k\" }",
            "[servers.a]\nurl = \"http://example.com\"",
            "[servers.a]\ncommand = \"a\"\ntypo = 1",
        ] {
            assert!(Config::parse(bad).is_err(), "should reject: {bad}");
        }
    }
}
