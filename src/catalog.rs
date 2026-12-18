//! Apps that can be added by name. The list is `templates/apps.toml`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use anyhow::{Context, Result};
use serde::Deserialize;

const APPS: &str = include_str!("../templates/apps.toml");

/// Starter notes, written to `~/.gw/skills` when the app is added.
const NOTES: &[(&str, &str)] = &[
    ("gmail", include_str!("../templates/skills/gmail.md")),
    ("calendar", include_str!("../templates/skills/calendar.md")),
    ("ticktick", include_str!("../templates/skills/ticktick.md")),
    ("clickup", include_str!("../templates/skills/clickup.md")),
    ("notion", include_str!("../templates/skills/notion.md")),
    ("apify", include_str!("../templates/skills/apify.md")),
    ("youtube", include_str!("../templates/skills/youtube.md")),
];

/// A general skill to start with, and to show what one looks like.
pub const DAILY_BRIEF: &str = include_str!("../templates/skills/daily-brief.md");

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub title: String,
    pub about: String,
    /// GitHub owner/repository for third-party implementations.
    pub community: Option<String>,
    /// Extra words to find it by.
    #[serde(default)]
    pub tags: String,
    /// Prerequisites shown before connecting.
    #[serde(default)]
    pub setup: Vec<String>,
    #[serde(default)]
    pub credential: Option<String>,
    /// Skills its maker publishes.
    #[serde(default)]
    pub skills: Option<Skills>,
    /// Secret name -> how to get it.
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
    /// Preferred tool names to highlight first in summaries.
    #[serde(default)]
    pub featured_tools: Vec<String>,
    /// Becomes `[servers.<name>]`.
    server: toml::Table,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skills {
    /// `owner/repository` on GitHub.
    pub from: String,
    /// The ones worth having here, by folder name.
    pub names: Vec<String>,
}

pub fn all() -> &'static BTreeMap<String, App> {
    static ALL: LazyLock<BTreeMap<String, App>> =
        LazyLock::new(|| toml::from_str(APPS).expect("the built-in app list is checked by a test"));
    &ALL
}

/// A built-in app, as added under some name.
#[derive(Debug, Clone, Copy)]
pub struct Added<'a> {
    pub name: &'static str,
    pub app: &'static App,
    pub account: Option<&'a str>,
}

/// Which app `google-tasks-work` is: Google Tasks, account `work`.
pub fn of(id: &str) -> Option<Added<'_>> {
    let account = |name: &str| id.strip_prefix(name)?.strip_prefix('-');
    let (name, app) = all()
        .iter()
        .filter(|(name, _)| *name == id || account(name).is_some())
        .max_by_key(|(name, _)| name.len())?;
    Some(Added {
        name,
        app,
        account: account(name),
    })
}

/// `airtable-filters` is just `filters` among Airtable's skills.
pub fn short_name<'a>(app: &str, skill: &'a str) -> &'a str {
    let short = skill.strip_prefix(app).and_then(|s| s.strip_prefix('-'));
    short.unwrap_or(skill)
}

/// Apps matching every word of `query`, best first. An empty query matches all.
pub fn search(query: &str) -> Vec<(String, App)> {
    let words: Vec<String> = query
        .to_lowercase()
        .split_whitespace()
        .map(Into::into)
        .collect();
    let mut hits: Vec<_> = all()
        .iter()
        .filter_map(|(name, app)| {
            let title = app.title.to_lowercase();
            let rest = format!(
                "{} {} {}",
                app.about,
                app.tags,
                app.community
                    .as_ref()
                    .map(|repo| format!("community {repo}"))
                    .unwrap_or_default()
            )
            .to_lowercase();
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
    hits.sort_by(|a, b| (b.0, a.1).cmp(&(a.0, b.1)));
    hits.into_iter()
        .map(|(_, name, app)| (name.clone(), app.clone()))
        .collect()
}

pub fn get(name: &str) -> Result<&'static App> {
    all().get(name).with_context(|| {
        format!(
            "no app named {name:?}. See `gw apps`, or add any MCP server with `gw add NAME URL`"
        )
    })
}

impl App {
    pub fn display_title(&self) -> String {
        match &self.community {
            Some(repo) => format!("{} [Community: {repo}]", self.title),
            None => self.title.clone(),
        }
    }

    /// The server block for one account. Each account gets its own secrets.
    pub fn server(&self, account: Option<&str>) -> Result<toml::Table> {
        let text = fill(&toml::to_string(&self.server)?, account);
        Ok(text.parse()?)
    }

    /// How to get the secret `name`.
    pub fn help(&self, name: &str, account: Option<&str>) -> Option<&str> {
        let found = self.secrets.iter().find(|(k, _)| fill(k, account) == name);
        found.map(|(_, help)| help.as_str())
    }

    /// How the user connects this built-in app (`oauth`, `key`, or `local`).
    pub fn auth_kind(&self) -> &'static str {
        if self.server.contains_key("command") {
            "local"
        } else if self.server.contains_key("bearer") || self.server.contains_key("headers") {
            "key"
        } else {
            "oauth"
        }
    }

    /// Number of maker skills bundled in the catalog for this app.
    pub fn skills_count(&self) -> usize {
        self.skills.as_ref().map_or(0, |s| s.names.len())
    }
}

/// UI category for a built-in app name (or server id).
pub fn category(id: &str) -> &'static str {
    let name = of(id).map_or(id, |a| a.name);
    match name {
        "google-search-console"
        | "google-analytics"
        | "gmail"
        | "calendar"
        | "drive"
        | "google-sheets"
        | "google-tasks"
        | "youtube" => "Google",
        "asana" | "trello" | "ticktick" | "todoist" | "clickup" | "linear" | "atlassian"
        | "monday" => "Tasks",
        "obsidian" | "notion" | "airtable" | "dropbox" | "calendly" | "granola" | "fireflies"
        | "miro" => "Notes",
        "figma" | "canva" | "webflow" => "Design",
        "postgresql" | "docker-hub" | "playwright" | "chrome-devtools" | "mongodb"
        | "shopify-dev" | "aws" | "gitlab" | "github" | "sentry" | "vercel" | "supabase"
        | "neon" | "cloudflare" | "posthog" | "huggingface" | "context7" | "deepwiki" => "Dev",
        "hubspot" | "n8n" | "brave-search" | "mailchimp" | "make" | "firecrawl" | "perplexity"
        | "tavily" | "stripe" | "paypal" | "intercom" | "zapier" | "apify" | "exa" => "Data",
        _ => "Other",
    }
}

fn fill(text: &str, account: Option<&str>) -> String {
    let suffix = account.map(|a| format!("_{a}")).unwrap_or_default();
    text.replace("{_account}", &suffix)
}

pub fn notes(name: &str) -> Option<&'static str> {
    NOTES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, body)| *body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Config, valid_id};

    #[test]
    fn community_apps_identify_their_source() {
        let hits = search("community");
        for name in [
            "youtube",
            "slack",
            "discord",
            "telegram",
            "asana",
            "hubspot",
            "n8n",
            "obsidian",
            "google-search-console",
            "postgresql",
        ] {
            let app = get(name).unwrap();
            let repo = app.community.as_ref().unwrap();
            assert_eq!(repo.split('/').count(), 2);
            assert!(app.display_title().contains(repo));
            assert!(hits.iter().any(|(id, _)| id == name));
        }
    }

    #[test]
    fn local_and_key_apps_explain_setup() {
        for (name, app) in all() {
            if matches!(app.auth_kind(), "local" | "key") {
                assert!(!app.setup.is_empty(), "{name} needs setup instructions");
            }
            if app.auth_kind() == "local" {
                assert_eq!(app.credential.is_some(), !app.secrets.is_empty(), "{name}");
            }
        }
    }

    #[test]
    fn every_app_is_valid() {
        let apps = all();
        assert!(apps.len() > 30);
        for (name, app) in apps {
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
            for s in app.skills.iter().flat_map(|s| &s.names) {
                assert!(valid_id(short_name(name, s)), "{name}: {s}");
            }
        }
        for (name, _) in NOTES {
            assert!(apps.contains_key(*name), "{name}");
        }
    }

    #[test]
    fn recognizes_accounts() {
        let found = |id| of(id).map(|a| (a.name, a.account));
        assert_eq!(found("gmail"), Some(("gmail", None)));
        assert_eq!(found("gmail-work"), Some(("gmail", Some("work"))));
        assert_eq!(found("google-tasks"), Some(("google-tasks", None)));
        assert_eq!(found("google-tasks-x"), Some(("google-tasks", Some("x"))));
        assert_eq!(found("gmailish"), None);
        assert_eq!(short_name("notion", "meeting-prep"), "meeting-prep");
        assert_eq!(short_name("airtable", "airtable-filters"), "filters");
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
