//! Skills: text that teaches agents how to do something, in `~/.gw/skills`.
//!
//! ```text
//! notion.md                       your notes on an app: how you like it used
//! notion/meeting-prep/SKILL.md    a skill for that app (or notion/meeting-prep.md)
//! daily-brief.md                  a skill for no app in particular
//! ```
//!
//! Where a skill is says what it's for, so there's nothing to register. Agents learn that
//! skills exist only by asking; of an app's skills they first get names and descriptions.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::catalog;
use crate::config::{Config, valid_id};
use crate::home::GwHome;
use crate::index::Index;

pub const SKILL_MD: &str = "SKILL.md";
/// Files of a skill that are kept and shown. Never programs.
const TEXT: [&str; 3] = ["md", "txt", "csv"];

#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    /// `notion/meeting-prep`, or just `daily-brief`.
    pub name: String,
    /// Its main file.
    pub path: PathBuf,
}

/// Every skill on this computer, notes included, by name.
pub fn all(home: &GwHome) -> Vec<Skill> {
    let mut out = Vec::new();
    collect(&home.skills(), None, &mut out);
    out.sort_by(|a, b| (&a.name, &a.path).cmp(&(&b.name, &b.path)));
    out.dedup_by(|a, b| a.name == b.name);
    out
}

fn collect(dir: &Path, app: Option<&str>, out: &mut Vec<Skill>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(file) = entry.file_name().into_string() else {
            continue;
        };
        let name = file.strip_suffix(".md").unwrap_or(&file).to_owned();
        if !valid_id(&name) {
            continue;
        }
        let path = match path.is_dir() {
            false if file.ends_with(".md") => path,
            true if path.join(SKILL_MD).is_file() => path.join(SKILL_MD),
            true if app.is_none() => {
                collect(&path, Some(&name), out);
                continue;
            }
            _ => continue,
        };
        let name = app.map_or(name.clone(), |app| format!("{app}/{name}"));
        out.push(Skill { name, path });
    }
}

impl Skill {
    /// The app it's for: the folder it's in.
    pub fn app(&self) -> Option<&str> {
        Some(self.name.split_once('/')?.0)
    }

    /// The instructions, without the header.
    pub fn body(&self) -> Result<String> {
        let text = self.text()?;
        Ok(split(&text).1.trim().to_owned())
    }

    /// What it's for, in a line or so.
    pub fn description(&self) -> String {
        self.text().map(|t| description(&t)).unwrap_or_default()
    }

    fn text(&self) -> Result<String> {
        fs::read_to_string(&self.path).with_context(|| format!("reading {}", self.path.display()))
    }

    /// Its folder, if it's more than one file.
    pub fn folder(&self) -> Option<&Path> {
        match self.path.file_name()? == SKILL_MD {
            true => self.path.parent(),
            false => None,
        }
    }

    /// The other files it comes with, relative to its folder.
    pub fn files(&self) -> Vec<String> {
        let Some(folder) = self.folder() else {
            return Vec::new();
        };
        let mut out = files_in(folder);
        out.retain(|f| f != SKILL_MD && is_text(f));
        out
    }
}

pub fn is_text(file: &str) -> bool {
    file.rsplit_once('.')
        .is_some_and(|(_, ext)| TEXT.contains(&ext.to_lowercase().as_str()))
}

/// Paths of all files below `folder`, sorted, without hidden ones.
pub fn files_in(folder: &Path) -> Vec<String> {
    fn walk(dir: &Path, prefix: &str, depth: usize, out: &mut Vec<String>) {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            // `file_type` doesn't follow links, so this can't go in circles.
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if name.starts_with('.') || name == "node_modules" || out.len() > 5000 {
                continue;
            }
            let path = format!("{prefix}{name}");
            if kind.is_dir() && depth < 8 {
                walk(&entry.path(), &format!("{path}/"), depth + 1, out);
            } else if kind.is_file() {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    walk(folder, "", 0, &mut out);
    out.sort();
    out
}

pub fn find(home: &GwHome, name: &str) -> Option<Skill> {
    all(home).into_iter().find(|s| s.name == name)
}

/// A skill's instructions, or one of its other files (`notion/meeting-prep/more.md`).
/// Only what's listed can be read, so a name can't lead anywhere else.
pub fn read(home: &GwHome, name: &str) -> Option<Result<String>> {
    if let Some(skill) = find(home, name) {
        let mut out = match skill.body() {
            Ok(body) => body,
            Err(e) => return Some(Err(e)),
        };
        out.push_str(&footer(name, skill.app(), &skill.files()));
        return Some(Ok(out));
    }
    all(home).iter().find_map(|skill| {
        let file = name.strip_prefix(&skill.name)?.strip_prefix('/')?;
        if !skill.files().iter().any(|f| f == file) {
            return None;
        }
        let path = skill.folder()?.join(file);
        Some(fs::read_to_string(path).context("could not read it"))
    })
}

/// What an agent reading a skill should know about using it through gw.
pub fn footer(name: &str, app: Option<&str>, files: &[String]) -> String {
    let mut out = String::new();
    if let Some(app) = app {
        out.push_str(&format!(
            "\n\n(In gw: the tools this mentions are `{app}.<tool>`, through gw_call.)"
        ));
    }
    if !files.is_empty() {
        out.push_str("\n\n(Read its other files, when needed, with gw_skill:");
        for file in files.iter().take(40) {
            out.push_str(&format!("\n{name}/{file}"));
        }
        out.push(')');
    }
    out
}

/// What a server's notes and skills go by: for `gmail-work`, `gmail` and `gmail-work`.
pub fn names_for(config: &Config, id: &str) -> Vec<String> {
    let mut out = vec![catalog::of(id).map_or(id, |a| a.name).to_owned()];
    if let Some(skill) = config.servers.get(id).and_then(|s| s.skill.clone()) {
        out.push(skill);
    }
    out.push(id.to_owned());
    out.dedup();
    out
}

/// One app, with its notes and skills.
#[derive(Debug, Default)]
pub struct AppSkills {
    pub name: String,
    pub notes: Vec<Skill>,
    pub skills: Vec<Skill>,
    /// Offered by the app itself, as (name, description).
    pub offered: Vec<(String, String)>,
    /// Known, but not downloaded.
    pub missing: Vec<String>,
}

/// A server's notes and skills.
pub fn for_server(home: &GwHome, config: &Config, index: &Index, id: &str) -> AppSkills {
    let names = names_for(config, id);
    let (mut notes, mut skills) = (Vec::new(), Vec::new());
    for skill in all(home) {
        match skill.app() {
            None if names.contains(&skill.name) => notes.push(skill),
            Some(app) if names.iter().any(|n| n == app) => skills.push(skill),
            _ => {}
        }
    }
    // Not twice: a copy on this computer is the one the person chose.
    let have = |name: &str| {
        skills
            .iter()
            .any(|s| s.name.split_once('/').is_some_and(|(_, n)| n == name))
    };
    let offered = index.skills.get(id).into_iter().flatten();
    let offered = offered
        .filter(|s| !have(&s.name))
        .map(|s| (format!("{id}/{}", s.name), s.description.clone()))
        .collect();
    let missing = catalog::of(id)
        .and_then(|a| Some((a.name, a.app.skills.as_ref()?)))
        .map(|(app, pack)| {
            pack.names
                .iter()
                .map(|n| catalog::short_name(app, n))
                .filter(|n| !have(n))
                .map(|n| format!("{app}/{n}"))
                .collect()
        })
        .unwrap_or_default();
    AppSkills {
        name: names[0].clone(),
        notes,
        skills,
        offered,
        missing,
    }
}

/// Every app, then the skills that belong to none.
pub fn overview(home: &GwHome, config: &Config, index: &Index) -> (Vec<AppSkills>, Vec<Skill>) {
    let mut apps: Vec<AppSkills> = Vec::new();
    let mut rest = all(home);
    for (id, _) in config.enabled() {
        let app = for_server(home, config, index, id);
        rest.retain(|s| !app.notes.contains(s) && !app.skills.contains(s));
        // Several accounts of one app share its skills.
        match apps.iter_mut().find(|a| a.name == app.name) {
            Some(first) => {
                for note in app.notes {
                    if !first.notes.contains(&note) {
                        first.notes.push(note);
                    }
                }
            }
            None => apps.push(app),
        }
    }
    (apps, rest)
}

/// Text split into its header (YAML front matter) and the rest.
fn split(text: &str) -> (&str, &str) {
    let text = text.trim_start_matches('\u{feff}');
    let Some(rest) = text.strip_prefix("---") else {
        return ("", text);
    };
    let Some(rest) = rest.trim_start_matches([' ', '\r']).strip_prefix('\n') else {
        return ("", text);
    };
    let mut at = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (&rest[..at], &rest[at + line.len()..]);
        }
        at += line.len();
    }
    ("", text)
}

/// One value from a header: plain, quoted, or spread over indented lines.
fn field(header: &str, key: &str) -> Option<String> {
    let mut lines = header.lines();
    while let Some(line) = lines.next() {
        let Some(value) = line.strip_prefix(key).and_then(|r| r.strip_prefix(':')) else {
            continue;
        };
        let mut words: Vec<&str> = Vec::new();
        let value = value.trim();
        if !value.starts_with(['>', '|']) {
            words.extend(value.split_whitespace());
        }
        for line in lines.by_ref() {
            if !line.trim().is_empty() && !line.starts_with([' ', '\t']) {
                break;
            }
            words.extend(line.split_whitespace());
        }
        let text = words.join(" ");
        let unquoted = |q: char| Some(text.strip_prefix(q)?.strip_suffix(q)?.to_owned());
        let text = unquoted('"')
            .map(|t| t.replace("\\\"", "\""))
            .or_else(|| unquoted('\'').map(|t| t.replace("''", "'")))
            .unwrap_or(text);
        return Some(text).filter(|t| !t.is_empty());
    }
    None
}

/// The header's description, or else the first words of the text.
pub fn description(text: &str) -> String {
    let (header, body) = split(text);
    let first = || {
        body.lines()
            .map(|l| l.trim_start_matches('#').trim())
            .find(|l| !l.is_empty())
            .unwrap_or_default()
            .to_owned()
    };
    shorten(&field(header, "description").unwrap_or_else(first))
}

/// Short enough for a list: agents see many of these at once.
pub fn shorten(text: &str) -> String {
    const MAX: usize = 240;
    if text.chars().count() <= MAX {
        return text.to_owned();
    }
    let cut: String = text.chars().take(MAX).collect();
    let end = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", &cut[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home(files: &[(&str, &str)]) -> (tempfile::TempDir, GwHome) {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        for (name, text) in files {
            let path = home.skills().join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        (dir, home)
    }

    #[test]
    fn headers() {
        for (text, want) in [
            ("---\ndescription: Plain: yes\n---\nx", "Plain: yes"),
            (
                "---\r\nname: a\r\ndescription: Windows\r\n---\r\nx",
                "Windows",
            ),
            (
                "---\ndescription: \"A \\\"quoted\\\" one\"\n---\n",
                "A \"quoted\" one",
            ),
            (
                "---\ndescription: >-\n  Two\n  lines.\n\nname: x\n---\n",
                "Two lines.",
            ),
            (
                "---\ndescription: |\n  Two\n  lines.\nname: x\n---\n",
                "Two lines.",
            ),
            ("---\nname: x\n---\n\n# Title\n", "Title"),
            ("# Just text\n\nMore", "Just text"),
            ("", ""),
        ] {
            assert_eq!(description(text), want, "{text}");
        }
        assert_eq!(split("---\na: b\n---\n# Hi\n---\n").1, "# Hi\n---\n");
        assert_eq!(split("---\nnever closed").1, "---\nnever closed");
        let long = description(&"word ".repeat(100));
        assert!(long.ends_with("word…") && long.chars().count() <= 241);
    }

    #[test]
    fn where_a_skill_is_says_what_it_is_for() {
        let (_dir, home) = home(&[
            ("gmail.md", "Be brief."),
            ("gmail-work.md", "Be formal."),
            (
                "gmail/triage/SKILL.md",
                "---\ndescription: Sort mail\n---\nDo it.",
            ),
            ("gmail/triage/ref/more.md", "More."),
            ("gmail/triage/run.sh", "rm -rf /"),
            ("gmail/newsletter.md", "# Newsletters"),
            ("brief.md", "# Brief"),
            ("big/SKILL.md", "# Big"),
            ("big/docs/extra.md", "Extra."),
            (".hidden.md", ""),
            ("notes.txt", ""),
        ]);
        let names: Vec<_> = all(&home).into_iter().map(|s| s.name).collect();
        let want = [
            "big",
            "brief",
            "gmail",
            "gmail-work",
            "gmail/newsletter",
            "gmail/triage",
        ];
        assert_eq!(names, want);

        let config = Config::parse(
            "[servers.gmail-work]\nurl=\"https://a.com\"\n[servers.notion]\nurl=\"https://b.com\"",
        )
        .unwrap();
        let (apps, rest) = overview(&home, &config, &Index::default());
        let names = |s: &[Skill]| s.iter().map(|s| s.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&apps[0].notes), ["gmail", "gmail-work"]);
        assert_eq!(names(&apps[0].skills), ["gmail/newsletter", "gmail/triage"]);
        assert_eq!(names(&rest), ["big", "brief"]);
        assert_eq!(apps[1].name, "notion");
        assert!(apps[1].missing.contains(&"notion/meeting-prep".to_owned()));

        let text = read(&home, "gmail/triage").unwrap().unwrap();
        assert!(text.starts_with("Do it.") && text.contains("gmail/triage/ref/more.md"));
        assert!(text.contains("`gmail.<tool>`") && !text.contains("run.sh"));
        assert_eq!(
            read(&home, "gmail/triage/ref/more.md").unwrap().unwrap(),
            "More."
        );
        for outside in [
            "gmail/triage/run.sh",
            "gmail/triage/../../gmail.md",
            "../config",
            "/etc/passwd",
            "nope",
        ] {
            assert!(read(&home, outside).is_none(), "{outside}");
        }
    }
}
