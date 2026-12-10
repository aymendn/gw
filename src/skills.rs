//! Skills: one markdown file each in `~/.gw/skills`. Clients only learn they exist by
//! asking. Optional front matter helps search:
//!
//! ```text
//! ---
//! tags: mail, inbox
//! aliases:
//!   create_event: book meeting, schedule call
//! ---
//! ```

use std::collections::BTreeMap;
use std::fs;

use anyhow::{Context, Result, ensure};

use crate::config::valid_id;
use crate::home::GwHome;

#[derive(Debug, Default, PartialEq)]
pub struct Skill {
    pub tags: String,
    /// Tool name -> extra words people use for it.
    pub aliases: BTreeMap<String, String>,
    pub body: String,
}

pub fn names(home: &GwHome) -> Vec<String> {
    let mut out: Vec<String> = fs::read_dir(home.skills())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| Some(e.file_name().to_str()?.strip_suffix(".md")?.to_owned()))
        .filter(|n| valid_id(n))
        .collect();
    out.sort();
    out
}

pub fn load(home: &GwHome, name: &str) -> Result<Skill> {
    ensure!(valid_id(name), "invalid skill name {name:?}");
    let path = home.skills().join(format!("{name}.md"));
    let text = fs::read_to_string(&path).with_context(|| format!("no skill named {name}"))?;
    Ok(parse(&text))
}

fn parse(text: &str) -> Skill {
    let mut skill = Skill::default();
    let Some((front, body)) = text
        .strip_prefix("---\n")
        .and_then(|rest| rest.split_once("\n---\n"))
    else {
        skill.body = text.trim().to_owned();
        return skill;
    };
    let mut in_aliases = false;
    for line in front.lines() {
        let indented = line.starts_with([' ', '\t']);
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if indented && in_aliases {
            skill.aliases.insert(key.to_owned(), value.to_owned());
        } else if !indented {
            in_aliases = key == "aliases";
            if key == "tags" {
                skill.tags = value.to_owned();
            }
        }
    }
    skill.body = body.trim().to_owned();
    skill
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn front_matter() {
        let s =
            parse("---\ntags: mail, inbox\naliases:\n  create_event: book meeting\n---\n\n# Hi\n");
        assert_eq!(s.tags, "mail, inbox");
        assert_eq!(s.aliases["create_event"], "book meeting");
        assert_eq!(s.body, "# Hi");
        assert_eq!(parse("# Plain\n").body, "# Plain");
    }

    #[test]
    fn names_cannot_escape_the_folder() {
        let home = GwHome::at("/nonexistent");
        assert!(
            load(&home, "../vault")
                .unwrap_err()
                .to_string()
                .contains("invalid")
        );
    }
}
