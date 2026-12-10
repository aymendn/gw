//! Apps that can be added by name. The list is `templates/apps.toml`.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::Deserialize;

const APPS: &str = include_str!("../templates/apps.toml");

/// Starter skills, written to `~/.gw/skills` when an app that uses one is added.
const SKILLS: &[(&str, &str)] = &[
    ("gmail", include_str!("../templates/skills/gmail.md")),
    ("calendar", include_str!("../templates/skills/calendar.md")),
    ("ticktick", include_str!("../templates/skills/ticktick.md")),
    ("clickup", include_str!("../templates/skills/clickup.md")),
    ("apify", include_str!("../templates/skills/apify.md")),
    ("youtube", include_str!("../templates/skills/youtube.md")),
];

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub title: String,
    pub about: String,
    /// Extra words to find it by.
    #[serde(default)]
    pub tags: String,
    #[serde(default)]
    pub skill: Option<String>,
    /// Secret name -> how to get it.
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
    /// Becomes `[servers.<name>]`.
    server: toml::Table,
}

pub fn all() -> BTreeMap<String, App> {
    toml::from_str(APPS).expect("the built-in app list is checked by a test")
}

/// Apps matching every word of `query`, best first. An empty query matches all.
pub fn search(query: &str) -> Vec<(String, App)> {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(Into::into)
        .collect();
    let mut hits: Vec<_> = all()
        .into_iter()
        .filter_map(|(name, app)| {
            let title = app.title.to_lowercase();
            let rest = format!("{} {}", app.about, app.tags).to_lowercase();
            let mut score = 0;
            for w in &words {
                score += if name.starts_with(w.as_str()) || title.starts_with(w.as_str()) {
                    3
                } else if name.contains(w.as_str()) || title.contains(w.as_str()) {
                    2
                } else if rest.contains(w.as_str()) {
                    1
                } else {
                    return None;
                };
            }
            Some((score, name, app))
        })
        .collect();
    hits.sort_by(|a, b| (b.0, &a.1).cmp(&(a.0, &b.1)));
    hits.into_iter().map(|(_, name, app)| (name, app)).collect()
}

pub fn get(name: &str) -> Result<App> {
    all().remove(name).with_context(|| {
        format!(
            "no app named {name:?}. See `gw apps`, or add any MCP server with `gw add NAME URL`"
        )
    })
}

impl App {
    /// The server block for one account. Each account gets its own secrets.
    pub fn server(&self, account: Option<&str>) -> Result<toml::Table> {
        let text = fill(&toml::to_string(&self.server)?, account);
        let mut server: toml::Table = text.parse()?;
        if let Some(skill) = &self.skill {
            server.insert("skill".into(), skill.clone().into());
        }
        Ok(server)
    }

    /// How to get the secret `name`.
    pub fn help(&self, name: &str, account: Option<&str>) -> Option<&str> {
        let found = self.secrets.iter().find(|(k, _)| fill(k, account) == name);
        found.map(|(_, help)| help.as_str())
    }
}

fn fill(text: &str, account: Option<&str>) -> String {
    let suffix = account.map(|a| format!("_{a}")).unwrap_or_default();
    text.replace("{_account}", &suffix)
}

pub fn skill(name: &str) -> Option<&'static str> {
    SKILLS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, body)| *body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, valid_id};

    #[test]
    fn every_app_is_valid() {
        let apps = all();
        assert!(apps.len() > 30);
        for (name, app) in &apps {
            assert!(valid_id(name), "{name}");
            for account in [None, Some("work")] {
                let mut root = toml::Table::new();
                let mut servers = toml::Table::new();
                servers.insert(name.clone(), app.server(account).unwrap().into());
                root.insert("servers".into(), servers.into());
                let text = toml::to_string(&root).unwrap();
                let config = Config::parse(&text).unwrap_or_else(|e| panic!("{name}: {e:#}"));
                // Everything it will ask for comes with an explanation.
                for secret in config.servers[name].secret_names() {
                    assert!(app.help(secret, account).is_some(), "{name}: {secret}");
                    assert_eq!(
                        secret.ends_with("_work"),
                        account.is_some(),
                        "{name}: {secret}"
                    );
                }
            }
            if let Some(s) = &app.skill {
                assert!(skill(s).is_some(), "{name}: skill {s}");
            }
        }
    }

    #[test]
    fn search_finds_by_name_and_purpose() {
        let names = |q: &str| search(q).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
        assert_eq!(names("ticktick")[0], "ticktick");
        assert_eq!(names("tick")[0], "ticktick");
        assert!(names("google mail").contains(&"gmail".to_string()));
        assert!(names("zzzz").is_empty());
        assert_eq!(names("").len(), all().len());
    }
}
