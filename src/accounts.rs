//! Several accounts of one app, like `gmail` and `gmail-work`.
//!
//! Agents name the app (`gmail.search_threads`) and, when it matters, the account: by
//! its alias (`work`), its label or its id. Without one, gw uses the app's default
//! account; with several and no default it refuses and tells the agent to ask.

use anyhow::{Result, anyhow, bail};

use crate::catalog;
use crate::config::Config;

/// The app an id belongs to: `gmail-work` -> `gmail`. Other servers are their own app.
pub fn app_of(id: &str) -> &str {
    catalog::of(id).map_or(id, |a| a.name)
}

/// The enabled accounts of `app`, by id.
pub fn of<'a>(config: &'a Config, app: &str) -> Vec<&'a str> {
    config
        .enabled()
        .map(|(id, _)| id.as_str())
        .filter(|id| app_of(id) == app)
        .collect()
}

/// The one marked `default = true`, if exactly one is.
pub fn default_of<'a>(config: &Config, accounts: &[&'a str]) -> Option<&'a str> {
    let mut defaults = accounts
        .iter()
        .filter(|id| config.servers[**id].default == Some(true));
    match (defaults.next(), defaults.next()) {
        (Some(one), None) => Some(one),
        _ => None,
    }
}

fn answers_to(config: &Config, id: &str, name: &str) -> bool {
    let server = &config.servers[id];
    id == name
        || server
            .alias
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(name))
        || catalog::of(id).and_then(|a| a.account) == Some(name)
        || (name == "default" && server.default == Some(true))
}

/// `gmail` (alias `personal`, default)
pub fn describe(config: &Config, id: &str) -> String {
    let server = &config.servers[id];
    let mut notes = Vec::new();
    match (&server.alias, catalog::of(id).and_then(|a| a.account)) {
        (Some(alias), _) => notes.push(format!("alias `{alias}`")),
        (None, Some(label)) => notes.push(format!("account `{label}`")),
        (None, None) => {}
    }
    if server.default == Some(true) {
        notes.push("default".into());
    }
    match notes.is_empty() {
        true => format!("`{id}`"),
        false => format!("`{id}` ({})", notes.join(", ")),
    }
}

fn list(config: &Config, accounts: &[&str]) -> String {
    accounts
        .iter()
        .map(|id| describe(config, id))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Which server `service` means, given the `account` the agent named, if any.
pub fn resolve(config: &Config, service: &str, account: Option<&str>) -> Result<String> {
    let known = config.servers.contains_key(service);
    // `work.search_threads`, when `work` is an alias.
    if !known
        && account.is_none()
        && let Some((id, _)) = config.enabled().find(|(_, s)| {
            s.alias
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(service))
        })
    {
        return Ok(id.clone());
    }
    let app = app_of(service);
    let accounts = of(config, app);
    if let Some(want) = account {
        return accounts
            .iter()
            .find(|id| answers_to(config, id, want))
            .map(|id| id.to_string())
            .ok_or_else(|| {
                anyhow!(
                    "{app} has no account {want:?}. Its accounts: {}",
                    list(config, &accounts)
                )
            });
    }
    if service == app && accounts.len() > 1 {
        if let Some(id) = default_of(config, &accounts) {
            return Ok(id.to_owned());
        }
        bail!(
            "The user has {} {app} accounts and none is the default: {}. Unless the user already \
             said which, ask them, then call again with `account` set to its alias or id.",
            accounts.len(),
            list(config, &accounts)
        );
    }
    // `gmail` when only `gmail-work` exists.
    if !known && let [only] = accounts[..] {
        return Ok(only.to_owned());
    }
    config.server(service)?;
    Ok(service.to_owned())
}

/// Aliases are unique, and each app has at most one default.
pub fn check(config: &Config) -> Result<()> {
    let mut seen: Vec<(String, &str)> = Vec::new();
    for (id, server) in &config.servers {
        if let Some(alias) = &server.alias {
            anyhow::ensure!(
                crate::config::valid_id(alias),
                "server {id}: alias {alias:?} may only use letters, digits, '-' and '_'"
            );
            let lower = alias.to_lowercase();
            if let Some((_, other)) = seen.iter().find(|(a, _)| *a == lower) {
                bail!("alias {alias:?} is used by both {other} and {id}");
            }
            if config.servers.contains_key(alias.as_str()) && alias != id {
                bail!("server {id}: alias {alias:?} is already the name of another app");
            }
            seen.push((lower, id));
        }
    }
    let mut apps: Vec<&str> = Vec::new();
    for (id, server) in &config.servers {
        if server.default == Some(true) {
            let app = app_of(id);
            anyhow::ensure!(
                !apps.contains(&app),
                "only one {app} account can be the default"
            );
            apps.push(app);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> Config {
        Config::parse(text).unwrap()
    }

    const TWO: &str = r#"
        [servers.gmail]
        url = "https://gmailmcp.googleapis.com/mcp/v1"
        alias = "personal"
        [servers.gmail-work]
        url = "https://gmailmcp.googleapis.com/mcp/v1"
        alias = "work"
    "#;

    #[test]
    fn names_an_account_by_alias_label_or_id() {
        let c = config(TWO);
        assert_eq!(resolve(&c, "gmail", Some("work")).unwrap(), "gmail-work");
        assert_eq!(resolve(&c, "gmail", Some("Personal")).unwrap(), "gmail");
        assert_eq!(
            resolve(&c, "gmail", Some("gmail-work")).unwrap(),
            "gmail-work"
        );
        assert_eq!(resolve(&c, "work", None).unwrap(), "gmail-work");
        assert_eq!(resolve(&c, "gmail-work", None).unwrap(), "gmail-work");
        assert!(resolve(&c, "gmail", Some("school")).is_err());
    }

    #[test]
    fn without_a_default_it_asks() {
        let c = config(TWO);
        let err = resolve(&c, "gmail", None).unwrap_err().to_string();
        assert!(err.contains("ask them"), "{err}");
        assert!(err.contains("`gmail-work` (alias `work`)"), "{err}");
        let c = config(&TWO.replace("alias = \"work\"", "alias = \"work\"\ndefault = true"));
        assert_eq!(resolve(&c, "gmail", None).unwrap(), "gmail-work");
    }

    #[test]
    fn one_account_needs_no_name() {
        let c = config(
            r#"[servers.gmail-work]
            url = "https://gmailmcp.googleapis.com/mcp/v1""#,
        );
        assert_eq!(resolve(&c, "gmail", None).unwrap(), "gmail-work");
    }

    #[test]
    fn rejects_clashing_aliases_and_two_defaults() {
        let clash = TWO.replace("alias = \"work\"", "alias = \"personal\"");
        assert!(Config::parse(&clash).is_err());
        let both = TWO
            .replace("alias = \"personal\"", "default = true")
            .replace("alias = \"work\"", "default = true");
        assert!(Config::parse(&both).is_err());
    }
}
