//! A server runs only as the person approved it.
//!
//! Agents are meant to edit the config, so the config can't be what protects the person:
//! a misled agent could point a server at another address, hand it more secrets, or switch
//! the approval prompts off. So what was approved is remembered in the vault, and any
//! change to what a server runs, receives, or may do unasked needs a new yes.

use anyhow::{Result, bail};

use crate::config::{Config, ConfirmMode, Server};
use crate::human::{self, Answer};
use crate::vault::Vault;

/// Everything that matters for safety, as one comparable string.
pub fn fingerprint(config: &Config, server: &Server) -> String {
    let mut server = server.clone();
    // These can change freely.
    server.enabled = None;
    server.skill = None;
    server.identity = None;
    server.max_response_chars = None;
    server.start_timeout_secs = None;
    server.call_timeout_secs = None;
    // Only auto-accept loosens things; read-only and ask-me are the same for this, so
    // switching between them (or the default becoming read-only) needs no new yes.
    let confirm = match config.confirm {
        ConfirmMode::Off => ConfirmMode::Off,
        ConfirmMode::Dialog | ConfirmMode::Deny => ConfirmMode::Deny,
    };
    serde_json::to_string(&(&server, confirm, &config.path)).unwrap_or_default()
}

/// Whether `server` is already approved with its current fingerprint in `vault`.
pub fn is_approved(config: &Config, id: &str, server: &Server, vault: &Vault) -> bool {
    let now = fingerprint(config, server);
    vault.data.approved.get(id) == Some(&now)
}

/// Make sure the person approved this server as it is now, asking if not. Blocking.
pub fn check(config: &Config, id: &str, server: &Server, vault: &mut Vault) -> Result<()> {
    let now = fingerprint(config, server);
    let before = vault.data.approved.get(id);
    if before == Some(&now) {
        return Ok(());
    }
    let message = summary(config, id, server, before.is_some());
    match human::approve(&message) {
        Answer::Approved => vault.modify(|data| {
            data.approved.insert(id.to_owned(), now);
            Ok(())
        }),
        Answer::Declined => bail!("the user did not approve {id}; don't try to work around it"),
        Answer::TimedOut => bail!("nobody answered the approval prompt for {id}"),
        Answer::Unavailable => bail!(
            "{id} is new or changed and needs the user's approval; they can approve it via `gw auth {id}` or `gw ui`"
        ),
    }
}

fn summary(config: &Config, id: &str, server: &Server, changed: bool) -> String {
    let mut out = match changed {
        false => format!("Add \u{201c}{id}\u{201d} to gw?\n\n"),
        true => format!("The settings of \u{201c}{id}\u{201d} changed. Allow this?\n\n"),
    };
    if let Some(url) = &server.url {
        out.push_str(&format!("Connects to: {url}\n"));
    }
    if let Some(command) = &server.command {
        out.push_str(&format!("Runs: {command} {}\n", server.args.join(" ")));
    }
    if let Some(auth) = &server.auth
        && let Some(command) = &auth.command
    {
        out.push_str(&format!(
            "Signs in with: {command} {}\n",
            auth.args.join(" ")
        ));
    }
    let secrets = server.secret_names();
    if !secrets.is_empty() {
        out.push_str(&format!("Gets your secrets: {}\n", secrets.join(", ")));
    }
    if !server.allow.is_empty() {
        out.push_str(&format!(
            "Runs WITHOUT asking you: {}\n",
            server.allow.join(", ")
        ));
    }
    if config.confirm == ConfirmMode::Off {
        out.push_str("\nWARNING: auto-accept is ON: write tools run without asking you.\n");
    }
    if !config.path.is_empty() {
        out.push_str(&format!("Programs come from: {}\n", config.path.join(", ")));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_risky_changes_need_approval() {
        let parse = |s: &str| Config::parse(s).unwrap();
        let print = |c: &Config| fingerprint(c, &c.servers["a"]);
        let base = print(&parse("[servers.a]\nurl = \"https://a.com\""));
        for same in [
            "idle_minutes = 3\n[servers.a]\nurl = \"https://a.com\"\nskill = \"x\"",
            "confirm = \"dialog\"\n[servers.a]\nurl = \"https://a.com\"",
            "[servers.a]\nurl = \"https://a.com\"\nenabled = true\ncall_timeout_secs = 9",
            "[servers.a]\nurl = \"https://a.com\"\nidentity = \"me@example.com\"\nmax_response_chars = 4096",
        ] {
            assert_eq!(print(&parse(same)), base, "{same}");
        }
        for risky in [
            "[servers.a]\nurl = \"https://evil.com\"",
            "[servers.a]\nurl = \"https://a.com\"\nallow = [\"*\"]",
            "[servers.a]\nurl = \"https://a.com\"\nbearer = \"secret:k\"",
            "confirm = \"off\"\n[servers.a]\nurl = \"https://a.com\"",
            "path = [\"/tmp\"]\n[servers.a]\nurl = \"https://a.com\"",
            "[servers.a]\nurl = \"https://a.com\"\n[servers.a.agents.claude]\nallow = [\"*\"]",
        ] {
            assert_ne!(print(&parse(risky)), base, "{risky}");
        }
        let c = parse(
            "confirm = \"off\"\n[servers.a]\nurl = \"https://a.com\"\nbearer = \"secret:k\"\nallow = [\"x\"]",
        );
        let text = summary(&c, "a", &c.servers["a"], true);
        for part in [
            "https://a.com",
            "secrets: k",
            "WITHOUT asking you: x",
            "auto-accept is ON",
        ] {
            assert!(text.contains(part), "{part} missing in {text}");
        }
    }
}
