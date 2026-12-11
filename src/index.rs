//! Cached tool lists and search over them. Searching never starts a server.

use std::collections::BTreeMap;
use std::fs;

use anyhow::{Context, Result};
use rmcp::model::Tool;
use serde::{Deserialize, Serialize};

use crate::catalog;
use crate::config::{Config, Server};
use crate::home::GwHome;
use crate::policy::words;
use crate::vault;

#[derive(Default, Serialize, Deserialize)]
pub struct Index {
    pub servers: BTreeMap<String, Vec<Tool>>,
    /// Skills that servers offer themselves.
    #[serde(default)]
    pub skills: BTreeMap<String, Vec<Offered>>,
    /// Why each server last failed to start or answer; cleared once it works again.
    #[serde(default)]
    pub problems: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Offered {
    pub name: String,
    pub description: String,
    pub uri: String,
}

impl Index {
    /// A missing or unreadable cache is just empty; it can always be rebuilt.
    pub fn load(home: &GwHome) -> Self {
        fs::read(home.tools_cache())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn store(
        home: &GwHome,
        server: &str,
        tools: Vec<Tool>,
        skills: Vec<Offered>,
    ) -> Result<()> {
        Self::update(home, |index| {
            index.servers.insert(server.to_owned(), tools);
            index.skills.insert(server.to_owned(), skills);
            index.problems.remove(server);
        })
    }

    /// Remember why a server isn't working, so agents and `gw status` can tell without
    /// starting it. Best effort: it's only a hint.
    pub fn set_problem(home: &GwHome, server: &str, problem: &str) {
        let _ = Self::update(home, |index| {
            index.problems.insert(server.to_owned(), problem.to_owned());
        });
    }

    fn update(home: &GwHome, change: impl FnOnce(&mut Self)) -> Result<()> {
        // Several gw processes may be indexing at once.
        home.ensure()?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(home.cache().join("tools.lock"))?;
        lock.lock()?;
        let mut index = Self::load(home);
        change(&mut index);
        vault::atomic_write(&home.tools_cache(), &serde_json::to_vec(&index)?)
            .context("saving tool list")
    }

    /// What stops a server from working, as far as gw knows without starting it.
    /// `secrets` are the names stored in the vault, if it could be read.
    pub fn problem(
        &self,
        id: &str,
        server: &Server,
        secrets: Option<&BTreeMap<String, String>>,
    ) -> Option<String> {
        if let Some(secrets) = secrets
            && let Some(missing) = server
                .secret_names()
                .into_iter()
                .find(|n| !secrets.contains_key(*n))
        {
            return Some(format!("missing {missing}: run `gw auth {id}`"));
        }
        self.problems.get(id).cloned()
    }

    pub fn tool(&self, server: &str, tool: &str) -> Option<&Tool> {
        self.servers.get(server)?.iter().find(|t| t.name == tool)
    }

    /// Best matches for `query` among enabled servers, as (server, tool).
    pub fn search<'a>(
        &'a self,
        config: &Config,
        query: &str,
        only: Option<&str>,
        limit: usize,
    ) -> Vec<(&'a str, &'a Tool)> {
        let query = terms(query);
        let mut hits = Vec::new();
        for (id, tools) in &self.servers {
            if !config.servers.get(id).is_some_and(Server::is_enabled) {
                continue;
            }
            let app = catalog::of(id);
            if only.is_some_and(|o| o != id && Some(o) != app.map(|a| a.name)) {
                continue;
            }
            let tags = app.map_or(String::new(), |a| format!("{} {}", a.app.title, a.app.tags));
            let service: Vec<String> = [terms(id), terms(&tags)].concat();
            for tool in tools {
                let name = terms(&tool.name);
                let description = terms(tool.description.as_deref().unwrap_or(""));
                let mut score = 0;
                let mut about_tool = false;
                for q in &query {
                    let tool_score = [(&name, 5), (&description, 2)]
                        .iter()
                        .filter(|(set, _)| set.contains(q))
                        .map(|(_, points)| *points)
                        .max();
                    if let Some(points) = tool_score {
                        score += points;
                        about_tool = true;
                    }
                    if service.contains(q) {
                        score += 2;
                    }
                }
                // With a server filter, an empty or unmatched query lists its tools.
                if score > 0 || only.is_some() {
                    hits.push((score, about_tool, name.len(), id.as_str(), tool));
                }
            }
        }
        hits.sort_by(|a, b| (b.1, b.0, a.2, a.3, &a.4.name).cmp(&(a.1, a.0, b.2, b.3, &b.4.name)));
        hits.into_iter()
            .take(limit)
            .map(|(_, _, _, id, tool)| (id, tool))
            .collect()
    }
}

fn terms(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "a", "an", "the", "my", "to", "of", "in", "on", "for", "and", "or", "with", "from", "is",
        "are", "this", "that", "it", "me", "i", "all", "by", "be", "use", "using",
    ];
    words(text)
        .into_iter()
        .filter(|w| !STOP.contains(&w.as_str()))
        .map(|w| {
            // Crude singular form, applied to both sides.
            match w.strip_suffix('s') {
                Some(stem) if stem.len() > 2 && !stem.ends_with('s') => stem.to_owned(),
                _ => w,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::model::JsonObject;

    #[test]
    fn finds_by_name_and_app() {
        let config = Config::parse(
            "[servers.calendar]\ncommand=\"a\"\n[servers.gmail-work]\ncommand=\"a\"\n[servers.gmail-home]\ncommand=\"a\"\n[servers.off]\ncommand=\"a\"\nenabled=false",
        )
        .unwrap();
        let tool = |n: &str, d: &str| Tool::new(n.to_owned(), d.to_owned(), JsonObject::new());
        let gmail = vec![
            tool("search_emails", "Find messages"),
            tool("send_email", "Send mail"),
        ];
        let index = Index {
            skills: BTreeMap::new(),
            problems: BTreeMap::new(),
            servers: BTreeMap::from([
                (
                    "calendar".into(),
                    vec![
                        tool("create_event", "New event"),
                        tool("list_events", "List"),
                    ],
                ),
                ("gmail-work".into(), gmail.clone()),
                ("gmail-home".into(), gmail.clone()),
                ("off".into(), gmail),
            ]),
        };
        let top = |q: &str, only| {
            index
                .search(&config, q, only, 10)
                .into_iter()
                .map(|(s, t)| format!("{s}.{}", t.name))
                .collect::<Vec<_>>()
        };
        assert_eq!(top("new meeting", None)[0], "calendar.create_event");
        assert_eq!(
            top("search work email", None)[0],
            "gmail-work.search_emails"
        );
        assert_eq!(top("zzz", None).len(), 0);
        assert_eq!(top("", Some("calendar")).len(), 2);
        assert!(!top("email", None).iter().any(|t| t.starts_with("off.")));
    }
}
