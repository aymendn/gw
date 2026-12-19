//! `~/.gw/config.toml`: servers and rules. Secrets only appear as `secret:<name>`.

use std::collections::BTreeMap;
use std::path::{Component, Path};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};

use crate::home::GwHome;

const SECRET_PREFIX: &str = "secret:";

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// Stop a local server after this long without a call.
    pub idle_minutes: u64,
    /// Stop a remote HTTP server after this long without a call.
    pub remote_idle_minutes: u64,
    /// Exit the whole service after this long with no clients connected.
    pub exit_minutes: u64,
    /// Maximum characters returned from a single tool call before truncating.
    pub max_response_chars: usize,
    /// What write tools do when they have no rule of their own.
    pub confirm: ConfirmMode,
    /// When agents should reach for gw.
    pub use_when: UseWhen,
    /// Extra folders searched first for server commands.
    pub path: Vec<String>,
    /// Local firewall settings (secret scanning, untrusted framing, taint tracking).
    #[serde(default)]
    pub firewall: FirewallConfig,
    pub servers: BTreeMap<String, Server>,
}

/// Local firewall configuration (`[firewall]` in `config.toml`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct FirewallConfig {
    /// Master switch for the local firewall.
    pub enabled: bool,
    /// Block outbound tool arguments containing stored secrets or common token patterns.
    pub block_secret_egress: bool,
    /// Redact stored secrets and common token patterns from inbound tool responses.
    pub redact_secret_ingress: bool,
    /// Wrap read-tool responses in explicit untrusted-data framing markers.
    pub frame_untrusted_output: bool,
    /// Escalate otherwise allowed write tools to require confirmation after reading external data.
    pub taint_confirm_writes: bool,
    /// How long a session stays tainted after reading untrusted external data (in seconds).
    pub taint_ttl_secs: u64,
}

impl Default for FirewallConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            block_secret_egress: true,
            redact_secret_ingress: true,
            frame_untrusted_output: true,
            taint_confirm_writes: true,
            taint_ttl_secs: 600,
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            idle_minutes: 10,
            remote_idle_minutes: 60,
            exit_minutes: 15,
            max_response_chars: 16_000,
            confirm: ConfirmMode::Deny,
            use_when: UseWhen::Asked,
            path: Vec::new(),
            firewall: FirewallConfig::default(),
            servers: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConfirmMode {
    /// Ask the person before each write.
    Dialog,
    /// Read-only gateway (the default): write tools are hidden, as if they didn't exist.
    Deny,
    /// Auto-accept: write tools run without asking. Dangerous.
    Off,
}

impl ConfirmMode {
    pub fn name(self) -> &'static str {
        match self {
            ConfirmMode::Dialog => "dialog",
            ConfirmMode::Deny => "deny",
            ConfirmMode::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, clap::ValueEnum)]
#[serde(rename_all = "lowercase")]
pub enum UseWhen {
    /// Only when the person's message says gw or the gateway.
    Asked,
    /// Whenever a request needs one of the person's apps.
    Relevant,
}

impl UseWhen {
    pub fn name(self) -> &'static str {
        match self {
            UseWhen::Asked => "asked",
            UseWhen::Relevant => "relevant",
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Server {
    pub enabled: Option<bool>,
    /// Optional presentation metadata shared by accounts of an app.
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub icon_url: Option<String>,
    /// What the person calls this account (`work`), when an app has several.
    pub alias: Option<String>,
    /// Human account identifier (e.g. `aymendnb@gmail.com` or workspace name).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
    /// The account used when an agent doesn't say which.
    pub default: Option<bool>,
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
    /// Only for services that need more than plain browser sign-in.
    pub oauth: Option<Oauth>,

    // Rules: tool names or patterns (`*` allowed). A tool's exact name beats a pattern;
    // then deny > confirm > allow > automatic.
    pub allow: Vec<String>,
    pub confirm: Vec<String>,
    pub deny: Vec<String>,
    /// Argument-scoped rules (`[[servers.<id>.rules]]`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<ToolRule>,
    /// Per-agent policy overrides, keyed by client name (e.g. `claude-code`, `cursor`).
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, AgentPolicy>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_response_chars: Option<usize>,
    pub start_timeout_secs: Option<u64>,
    pub call_timeout_secs: Option<u64>,
    pub auth: Option<Auth>,
}

/// Per-agent overrides for a single server.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct AgentPolicy {
    pub enabled: Option<bool>,
    pub mode: Option<ConfirmMode>,
    pub allow: Vec<String>,
    pub confirm: Vec<String>,
    pub deny: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<ToolRule>,
}

/// Effect of an argument-scoped [`ToolRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleEffect {
    Allow,
    Confirm,
    Deny,
}

/// An argument-scoped permission rule for a tool or glob pattern.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolRule {
    /// Exact tool name or glob pattern (same `*` syntax as `allow`/`confirm`/`deny`).
    pub tool: String,
    pub effect: RuleEffect,
    /// Predicates keyed by JSON pointer (e.g. `"/to"`, `"/repo"`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub when: BTreeMap<String, ArgPredicate>,
}

/// Deterministic predicate evaluated against a JSON argument value.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ArgPredicate {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eq: Option<String>,
    #[serde(rename = "in", skip_serializing_if = "Option::is_none")]
    pub in_list: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glob: Option<String>,
}

impl ArgPredicate {
    pub fn is_empty(&self) -> bool {
        self.eq.is_none()
            && self.in_list.is_none()
            && self.prefix.is_none()
            && self.suffix.is_none()
            && self.glob.is_none()
    }
}

/// Extras for browser sign-in to a remote server.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields, default)]
pub struct Oauth {
    /// `secret:<name>` holding the app's client id (and secret), for services that don't
    /// register gw automatically.
    pub client: Option<String>,
    /// Permissions to ask for. Empty: whatever the service suggests.
    pub scopes: Vec<String>,
    /// Fixed local port for the redirect, if the app was registered with one.
    pub port: Option<u16>,
}

/// How `gw auth <server>` signs in. Without this, it starts the server and waits.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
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

    /// Names of the secrets this server receives.
    pub fn secret_names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self
            .env
            .values()
            .chain(self.headers.values())
            .chain(self.files.values())
            .chain(&self.bearer)
            .chain(self.oauth.iter().filter_map(|o| o.client.as_ref()))
            .filter_map(|v| v.strip_prefix(SECRET_PREFIX))
            .collect();
        names.sort();
        names.dedup();
        names
    }

    /// A remote server without a token signs in through the browser.
    pub fn uses_browser(&self) -> bool {
        self.url.is_some() && self.bearer.is_none() && self.headers.is_empty()
    }

    fn validate(&self) -> Result<()> {
        ensure!(
            self.command.is_some() != self.url.is_some(),
            "set exactly one of `command` (local) or `url` (remote)"
        );
        if let Some(url) = &self.url {
            let parsed = url::Url::parse(url).context("`url` is not a valid address")?;
            let local = matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
            ensure!(
                parsed.scheme() == "https" || (parsed.scheme() == "http" && local),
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
        if let Some(client) = self.oauth.as_ref().and_then(|o| o.client.as_ref()) {
            ensure!(
                client.starts_with(SECRET_PREFIX),
                "`oauth.client` must be `secret:<name>`"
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
        for rule in self
            .rules
            .iter()
            .chain(self.agents.values().flat_map(|a| &a.rules))
        {
            ensure!(
                !rule.tool.is_empty(),
                "`rules` entry must have a non-empty `tool`"
            );
            for (ptr, pred) in &rule.when {
                ensure!(
                    ptr.starts_with('/'),
                    "rule `when` key {ptr:?} must be a JSON pointer starting with '/'"
                );
                ensure!(
                    !pred.is_empty(),
                    "rule `when` predicate for {ptr:?} must set at least one condition"
                );
            }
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
        crate::accounts::check(&config)?;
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

const HEADER: &str = include_str!("../templates/config.toml");

/// Change `config.toml`, keeping comments and layout. Nothing is written unless the
/// result is a valid config.
pub fn edit(
    home: &GwHome,
    change: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
) -> Result<()> {
    home.ensure()?;
    // An agent may well run several `gw add` at once.
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(home.root().join("config.lock"))?;
    lock.lock()?;
    let path = home.config();
    let text = match std::fs::read_to_string(&path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => HEADER.to_owned(),
        other => other.with_context(|| format!("reading {}", path.display()))?,
    };
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .with_context(|| format!("in {}", path.display()))?;
    change(&mut doc)?;
    let text = doc.to_string();
    Config::parse(&text)?;
    crate::vault::atomic_write(&path, text.as_bytes())?;
    crate::agents::refresh_skills(home);
    Ok(())
}

/// Set `use_when`.
pub fn set_use_when(home: &GwHome, when: UseWhen) -> Result<()> {
    edit(home, |doc| {
        let new = !doc.contains_key("use_when");
        doc.insert("use_when", toml_edit::value(when.name()));
        if new && let Some(mut key) = doc.key_mut("use_when") {
            key.leaf_decor_mut().set_prefix(
                "\n# When agents use gw: \"asked\" only when your message says gw or the gateway,\n\
                 # \"relevant\" whenever a request needs one of your apps.\n",
            );
        }
        Ok(())
    })
}

/// Add or replace `[servers.<id>]`.
pub fn set_server(home: &GwHome, id: &str, server: &toml::Table) -> Result<()> {
    ensure!(
        valid_id(id),
        "name {id:?} may only use letters, digits, '-' and '_'"
    );
    // Through TOML text, the one form both libraries share.
    let mut root = toml::Table::new();
    root.insert(id.to_owned(), toml::Value::Table(server.clone()));
    let block: toml_edit::DocumentMut = toml::to_string(&root)?.parse()?;
    edit(home, |doc| {
        let servers = doc
            .entry("servers")
            .or_insert_with(|| {
                let mut t = toml_edit::Table::new();
                t.set_implicit(true);
                toml_edit::Item::Table(t)
            })
            .as_table_mut()
            .context("`servers` in config.toml is not a table")?;
        let item = block.get(id).context("empty server")?;
        servers.insert(id, item.clone());
        Ok(())
    })
}

/// The config as it would be with `[servers.<id>]` set, without writing it: a new app
/// is only saved once it works.
pub fn with_server(home: &GwHome, id: &str, server: &toml::Table) -> Result<Config> {
    ensure!(
        valid_id(id),
        "name {id:?} may only use letters, digits, '-' and '_'"
    );
    let server: Server = server.clone().try_into().context("invalid settings")?;
    server.validate()?;
    let mut config = Config::load(home)?;
    config.servers.insert(id.to_owned(), server);
    Ok(config)
}

/// Returns whether it was there.
pub fn remove_server(home: &GwHome, id: &str) -> Result<bool> {
    let mut found = false;
    edit(home, |doc| {
        if let Some(servers) = doc.get_mut("servers").and_then(|s| s.as_table_mut()) {
            found = servers.remove(id).is_some();
        }
        Ok(())
    })?;
    Ok(found)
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
        assert_eq!(c.server("clickup").unwrap().secret_names(), ["clickup"]);

        let secrets = BTreeMap::from([("clickup".to_string(), "pk".to_string())]);
        assert_eq!(resolve("secret:clickup", &secrets).unwrap(), "pk");
        assert_eq!(resolve("plain", &secrets).unwrap(), "plain");
        assert!(resolve("secret:nope", &secrets).is_err());
    }

    #[test]
    fn editing_keeps_comments_and_refuses_bad_results() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        let table = |s: &str| s.parse::<toml::Table>().unwrap();
        set_server(
            &home,
            "a",
            &table("url = \"https://a.com\"\n[oauth]\nscopes = [\"x\"]"),
        )
        .unwrap();
        let text = std::fs::read_to_string(home.config()).unwrap();
        assert!(text.starts_with("# gw config"), "{text}");
        assert!(text.contains("[servers.a]"), "{text}");
        std::fs::write(
            home.config(),
            format!("{text}\n# my note\n[servers.b]\ncommand = \"x\" # why\n"),
        )
        .unwrap();

        set_server(&home, "a", &table("url = \"https://a2.com\"")).unwrap();
        let text = std::fs::read_to_string(home.config()).unwrap();
        assert!(
            text.contains("# my note") && text.contains("# why"),
            "{text}"
        );
        let c = Config::load(&home).unwrap();
        assert_eq!(c.servers["a"].url.as_deref(), Some("https://a2.com"));
        assert!(c.servers["a"].oauth.is_none());

        assert!(set_server(&home, "c", &table("url = \"http://a.com\"")).is_err());
        assert!(set_server(&home, "../c", &table("url = \"https://a.com\"")).is_err());
        assert_eq!(std::fs::read_to_string(home.config()).unwrap(), text);

        assert!(remove_server(&home, "a").unwrap());
        assert!(!remove_server(&home, "a").unwrap());
        assert_eq!(Config::load(&home).unwrap().servers.len(), 1);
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
            "[servers.a]\nurl = \"http://localhost.example.com\"",
            "[servers.a]\nurl = \"nonsense\"",
            "[servers.a]\ncommand = \"a\"\ntypo = 1",
        ] {
            assert!(Config::parse(bad).is_err(), "should reject: {bad}");
        }
    }

    #[test]
    fn parses_new_fields_and_agent_policies() {
        let def = Config::default();
        assert_eq!(def.remote_idle_minutes, 60);
        assert_eq!(def.max_response_chars, 16_000);

        let c = Config::parse(
            r#"
            remote_idle_minutes = 90
            max_response_chars = 32000

            [servers.gmail]
            url = "https://gmailmcp.googleapis.com/mcp/v1"
            identity = "aymendnb@gmail.com"
            max_response_chars = 8000

            [servers.gmail.agents.claude-code]
            enabled = true
            mode = "dialog"
            allow = ["create_draft"]
            confirm = ["send_*"]
            deny = ["delete_*"]

            [servers.gmail.agents.cursor]
            enabled = false
            "#,
        )
        .unwrap();

        assert_eq!(c.remote_idle_minutes, 90);
        assert_eq!(c.max_response_chars, 32_000);
        let gmail = &c.servers["gmail"];
        assert_eq!(gmail.identity.as_deref(), Some("aymendnb@gmail.com"));
        assert_eq!(gmail.max_response_chars, Some(8_000));
        let claude = &gmail.agents["claude-code"];
        assert_eq!(claude.enabled, Some(true));
        assert_eq!(claude.mode, Some(ConfirmMode::Dialog));
        assert_eq!(claude.allow, ["create_draft"]);
        assert_eq!(claude.confirm, ["send_*"]);
        assert_eq!(claude.deny, ["delete_*"]);
        assert_eq!(gmail.agents["cursor"].enabled, Some(false));

        // Unknown field inside AgentPolicy is rejected.
        assert!(
            Config::parse(
                "[servers.a]\nurl = \"https://a.com\"\n[servers.a.agents.claude]\nunknown = 1"
            )
            .is_err()
        );
    }

    #[test]
    fn parses_firewall_config_with_backward_compatible_defaults() {
        let def = Config::parse("").unwrap();
        assert_eq!(
            def.firewall,
            FirewallConfig {
                enabled: true,
                block_secret_egress: true,
                redact_secret_ingress: true,
                frame_untrusted_output: true,
                taint_confirm_writes: true,
                taint_ttl_secs: 600,
            }
        );

        let custom = Config::parse(
            r#"
            [firewall]
            enabled = true
            block_secret_egress = false
            redact_secret_ingress = true
            frame_untrusted_output = false
            taint_confirm_writes = false
            taint_ttl_secs = 120
            "#,
        )
        .unwrap();
        assert!(custom.firewall.enabled);
        assert!(!custom.firewall.block_secret_egress);
        assert!(custom.firewall.redact_secret_ingress);
        assert!(!custom.firewall.frame_untrusted_output);
        assert!(!custom.firewall.taint_confirm_writes);
        assert_eq!(custom.firewall.taint_ttl_secs, 120);

        // Partial [firewall] keeps defaults for omitted fields.
        let partial = Config::parse("[firewall]\ntaint_ttl_secs = 30\n").unwrap();
        assert!(partial.firewall.enabled);
        assert!(partial.firewall.block_secret_egress);
        assert_eq!(partial.firewall.taint_ttl_secs, 30);

        // Unknown field inside [firewall] is rejected.
        assert!(Config::parse("[firewall]\nunknown = true\n").is_err());
    }

    #[test]
    fn parses_argument_scoped_tool_rules() {
        let c = Config::parse(
            r#"
            [servers.gmail]
            url = "https://gmailmcp.googleapis.com/mcp/v1"

            [[servers.gmail.rules]]
            tool = "send_gmail_message"
            effect = "allow"
            when = { "/to" = { suffix = "@company.com" } }

            [[servers.gmail.rules]]
            tool = "send_*"
            effect = "deny"
            when = { "/to" = { in = ["ceo@company.com", "board@company.com"] } }

            [[servers.gmail.agents.claude.rules]]
            tool = "send_gmail_message"
            effect = "confirm"
            when = { "/subject" = { prefix = "[EXTERNAL]", glob = "*urgent*" } }
            "#,
        )
        .unwrap();

        let gmail = &c.servers["gmail"];
        assert_eq!(gmail.rules.len(), 2);
        assert_eq!(gmail.rules[0].tool, "send_gmail_message");
        assert_eq!(gmail.rules[0].effect, RuleEffect::Allow);
        assert_eq!(
            gmail.rules[0].when["/to"].suffix.as_deref(),
            Some("@company.com")
        );
        assert_eq!(gmail.rules[1].effect, RuleEffect::Deny);
        assert_eq!(
            gmail.rules[1].when["/to"].in_list.as_deref(),
            Some(
                &[
                    "ceo@company.com".to_string(),
                    "board@company.com".to_string()
                ][..]
            )
        );

        let claude = &gmail.agents["claude"];
        assert_eq!(claude.rules.len(), 1);
        assert_eq!(claude.rules[0].effect, RuleEffect::Confirm);
        assert_eq!(
            claude.rules[0].when["/subject"].prefix.as_deref(),
            Some("[EXTERNAL]")
        );
        assert_eq!(
            claude.rules[0].when["/subject"].glob.as_deref(),
            Some("*urgent*")
        );

        // Invalid rules are rejected.
        for bad in [
            "[servers.a]\nurl = \"https://a.com\"\n[[servers.a.rules]]\ntool = \"\"\neffect = \"allow\"",
            "[servers.a]\nurl = \"https://a.com\"\n[[servers.a.rules]]\ntool = \"x\"\neffect = \"allow\"\nwhen = { \"to\" = { eq = \"a\" } }",
            "[servers.a]\nurl = \"https://a.com\"\n[[servers.a.rules]]\ntool = \"x\"\neffect = \"allow\"\nwhen = { \"/to\" = {} }",
            "[servers.a]\nurl = \"https://a.com\"\n[[servers.a.rules]]\ntool = \"x\"\neffect = \"allow\"\nwhen = { \"/to\" = { bogus = \"a\" } }",
        ] {
            assert!(Config::parse(bad).is_err(), "should reject: {bad}");
        }
    }
}
