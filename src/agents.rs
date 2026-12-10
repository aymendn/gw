//! `gw agents`: connect gw to every AI agent on this machine.
//!
//! Each gets the MCP connection and a tiny skill. The skill only says "run `gw guide`", so
//! what an agent learns always matches the installed gw and never goes stale.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

/// Marks a skill file as ours, so we never replace someone else's.
const MARK: &str = "gw-stub:";

struct Agent {
    name: &'static str,
    /// Any of these existing means it is installed.
    signs: Vec<PathBuf>,
    program: Option<&'static str>,
    skills: PathBuf,
    connect: Connect,
}

enum Connect {
    Claude,
    /// A JSON file with the server under these keys.
    Json {
        file: PathBuf,
        keys: &'static [&'static str],
        entry: Value,
    },
    CodexToml(PathBuf),
}

fn known(home: &Path, gw: &str) -> Vec<Agent> {
    let h = |p: &str| home.join(p);
    let entry = json!({"command": gw, "args": ["stdio"]});
    let opencode = match h(".config/opencode/opencode.jsonc") {
        jsonc if jsonc.exists() => jsonc,
        _ => h(".config/opencode/opencode.json"),
    };
    vec![
        Agent {
            name: "Claude Code",
            signs: vec![h(".claude")],
            program: Some("claude"),
            skills: h(".claude/skills"),
            connect: Connect::Claude,
        },
        Agent {
            name: "Codex",
            signs: vec![h(".codex/config.toml")],
            program: Some("codex"),
            skills: h(".agents/skills"),
            connect: Connect::CodexToml(h(".codex/config.toml")),
        },
        Agent {
            name: "OpenCode",
            signs: vec![h(".config/opencode")],
            program: Some("opencode"),
            skills: h(".agents/skills"),
            connect: Connect::Json {
                file: opencode,
                keys: &["mcp", "servers"],
                entry: json!({"type": "local", "command": [gw, "stdio"]}),
            },
        },
        Agent {
            name: "Antigravity",
            signs: vec![h(".gemini/config")],
            program: Some("agy"),
            skills: h(".gemini/config/skills"),
            connect: Connect::Json {
                file: h(".gemini/config/mcp_config.json"),
                keys: &["mcpServers"],
                entry: entry.clone(),
            },
        },
        Agent {
            name: "Gemini CLI",
            signs: vec![h(".gemini/settings.json")],
            program: Some("gemini"),
            skills: h(".gemini/skills"),
            connect: Connect::Json {
                file: h(".gemini/settings.json"),
                keys: &["mcpServers"],
                entry: entry.clone(),
            },
        },
        Agent {
            name: "Pi",
            signs: vec![h(".pi/agent")],
            program: Some("pi"),
            skills: h(".pi/agent/skills"),
            connect: Connect::Json {
                file: h(".pi/agent/mcp.json"),
                keys: &["mcpServers"],
                entry: entry.clone(),
            },
        },
        Agent {
            name: "Cursor",
            signs: vec![h(".cursor")],
            program: None,
            skills: h(".agents/skills"),
            connect: Connect::Json {
                file: h(".cursor/mcp.json"),
                keys: &["mcpServers"],
                entry,
            },
        },
    ]
}

impl Agent {
    fn installed(&self) -> bool {
        self.signs.iter().any(|p| p.exists()) || self.program.is_some_and(|p| find(p).is_some())
    }
}

fn find(program: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(program))
        .find(|p| p.is_file())
}

/// Connect (or with `remove`, disconnect) every agent found. Safe to run again.
pub fn run(remove: bool) -> Result<()> {
    let home = dirs::home_dir().context("no home folder")?;
    let gw = std::env::current_exe()?.to_string_lossy().into_owned();
    let agents: Vec<Agent> = known(&home, &gw)
        .into_iter()
        .filter(Agent::installed)
        .collect();
    if agents.is_empty() {
        println!("No AI agents found. Connect one by hand: command `{gw}`, argument `stdio`.");
    }
    for agent in agents {
        let result = match remove {
            false => write_skill(&agent.skills, &gw).and_then(|()| connect(&agent.connect, &gw)),
            true => remove_skill(&agent.skills).and_then(|()| disconnect(&agent.connect)),
        };
        match (result, remove) {
            (Ok(()), false) => println!("{:<12} connected", agent.name),
            (Ok(()), true) => println!("{:<12} disconnected", agent.name),
            (Err(e), _) => println!("{:<12} skipped: {e:#}", agent.name),
        }
    }
    if !remove {
        println!("Restart your agents, then tell one: \"set up gw for me\".");
    }
    Ok(())
}

fn skill_text(gw: &str) -> String {
    format!(
        "---
name: gw
description: Set up or use gw, the user's private gateway to their apps. Only when the user mentions gw or the gateway.
metadata:
  {MARK} \"1\"
---
<!-- Installed by `gw agents`. Remove with `gw agents --remove`. -->

Run `{gw} guide` and follow what it prints. It matches the installed version.
"
    )
}

fn ours(file: &Path) -> Result<bool> {
    match fs::read_to_string(file) {
        Ok(text) => Ok(text.contains(MARK)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

fn write_skill(skills: &Path, gw: &str) -> Result<()> {
    let file = skills.join("gw/SKILL.md");
    if file.exists() && !ours(&file)? {
        bail!("{} exists and isn't ours", file.display());
    }
    fs::create_dir_all(skills.join("gw"))?;
    fs::write(file, skill_text(gw))?;
    Ok(())
}

fn remove_skill(skills: &Path) -> Result<()> {
    let file = skills.join("gw/SKILL.md");
    if ours(&file)? {
        fs::remove_file(&file)?;
        // Only if now empty.
        let _ = fs::remove_dir(skills.join("gw"));
    }
    Ok(())
}

fn connect(how: &Connect, gw: &str) -> Result<()> {
    match how {
        Connect::Claude => {
            claude(&["mcp", "remove", "--scope", "user", "gw"]).ok();
            claude(&["mcp", "add", "--scope", "user", "gw", "--", gw, "stdio"])
        }
        Connect::Json { file, keys, entry } => edit_json(file, |root| {
            let mut at = root;
            for key in *keys {
                at = at
                    .entry(*key)
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .with_context(|| format!("`{key}` is not an object"))?;
            }
            at.insert("gw".into(), entry.clone());
            Ok(())
        }),
        Connect::CodexToml(file) => edit_toml(file, |doc| {
            let servers = doc.entry("mcp_servers").or_insert_with(|| {
                let mut t = toml_edit::Table::new();
                t.set_implicit(true);
                toml_edit::Item::Table(t)
            });
            let mut entry = toml_edit::Table::new();
            entry.insert("command", toml_edit::value(gw));
            let mut args = toml_edit::Array::new();
            args.push("stdio");
            entry.insert("args", toml_edit::value(args));
            servers
                .as_table_like_mut()
                .context("`mcp_servers` is not a table")?
                .insert("gw", toml_edit::Item::Table(entry));
            Ok(())
        }),
    }
}

fn disconnect(how: &Connect) -> Result<()> {
    match how {
        Connect::Claude => {
            claude(&["mcp", "remove", "--scope", "user", "gw"]).ok();
            Ok(())
        }
        Connect::Json { file, .. } | Connect::CodexToml(file) if !file.exists() => Ok(()),
        Connect::Json { file, keys, .. } => edit_json(file, |root| {
            let mut at = Some(root);
            for key in *keys {
                at = at
                    .and_then(|m| m.get_mut(*key))
                    .and_then(Value::as_object_mut);
            }
            if let Some(servers) = at {
                servers.shift_remove("gw");
            }
            Ok(())
        }),
        Connect::CodexToml(file) => edit_toml(file, |doc| {
            if let Some(servers) = doc
                .get_mut("mcp_servers")
                .and_then(|s| s.as_table_like_mut())
            {
                servers.remove("gw");
            }
            Ok(())
        }),
    }
}

fn claude(args: &[&str]) -> Result<()> {
    let program = find("claude").context("the `claude` command was not found")?;
    let out = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .output()?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim().to_owned());
    }
    Ok(())
}

fn edit_json(
    file: &Path,
    change: impl FnOnce(&mut Map<String, Value>) -> Result<()>,
) -> Result<()> {
    edit_file(file, |text| {
        let mut root: Value = match text.trim() {
            "" => json!({}),
            text => serde_json::from_str(text).with_context(|| {
                format!(
                    "{} has comments or errors; add gw there by hand",
                    file.display()
                )
            })?,
        };
        change(root.as_object_mut().context("not a JSON object")?)?;
        Ok(serde_json::to_string_pretty(&root)? + "\n")
    })
}

fn edit_toml(
    file: &Path,
    change: impl FnOnce(&mut toml_edit::DocumentMut) -> Result<()>,
) -> Result<()> {
    edit_file(file, |text| {
        let mut doc = text.parse()?;
        change(&mut doc)?;
        Ok(doc.to_string())
    })
}

/// Change someone else's settings file. The original is kept next to it, once.
fn edit_file(file: &Path, change: impl FnOnce(&str) -> Result<String>) -> Result<()> {
    let before = match fs::read_to_string(file) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).with_context(|| format!("reading {}", file.display())),
    };
    let after = change(before.as_deref().unwrap_or(""))?;
    if before.as_deref() == Some(after.as_str()) {
        return Ok(());
    }
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    if before.as_ref().is_some_and(|b| !b.trim().is_empty()) {
        let mut name = file.file_name().unwrap_or_default().to_owned();
        name.push(".before-gw");
        let backup = file.with_file_name(name);
        if !backup.exists() {
            // `copy` keeps permissions: these files can hold keys.
            fs::copy(file, backup)?;
        }
    }
    // In place rather than renamed over, so links and permissions survive.
    fs::write(file, after).with_context(|| format!("writing {}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connects_and_disconnects_without_touching_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a/opencode.json");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        let original = json!({"z": 1, "mcp": {"servers": {"other": {"type": "remote"}}}, "a": 2});
        fs::write(&file, original.to_string()).unwrap();
        let how = Connect::Json {
            file: file.clone(),
            keys: &["mcp", "servers"],
            entry: json!({"x": 1}),
        };
        let read =
            || -> Value { serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap() };
        connect(&how, "/gw").unwrap();
        connect(&how, "/gw").unwrap();
        assert_eq!(read()["mcp"]["servers"]["gw"], json!({"x": 1}));
        assert_eq!(read()["mcp"]["servers"]["other"], json!({"type": "remote"}));
        assert!(
            fs::read_to_string(&file).unwrap().find("\"z\"")
                < fs::read_to_string(&file).unwrap().find("\"a\"")
        );
        let backup = file.with_file_name("opencode.json.before-gw");
        assert_eq!(fs::read_to_string(backup).unwrap(), original.to_string());
        disconnect(&how).unwrap();
        assert_eq!(read(), original);

        // Files we can't parse are left alone.
        fs::write(&file, "{ // note\n}").unwrap();
        assert!(connect(&how, "/gw").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "{ // note\n}");
    }

    #[test]
    fn codex_toml_keeps_comments() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("config.toml");
        fs::write(
            &file,
            "model = \"x\" # mine\n[mcp_servers.other]\ncommand = \"o\"\n",
        )
        .unwrap();
        let how = Connect::CodexToml(file.clone());
        connect(&how, "/bin/gw").unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("# mine") && text.contains("[mcp_servers.gw]\ncommand = \"/bin/gw\""),
            "{text}"
        );
        disconnect(&how).unwrap();
        let text = fs::read_to_string(&file).unwrap();
        assert!(!text.contains("gw") && text.contains("other"), "{text}");
    }

    #[test]
    fn never_replaces_a_foreign_skill() {
        let dir = tempfile::tempdir().unwrap();
        write_skill(dir.path(), "/gw").unwrap();
        write_skill(dir.path(), "/gw2").unwrap();
        let file = dir.path().join("gw/SKILL.md");
        assert!(fs::read_to_string(&file).unwrap().contains("/gw2 guide"));
        remove_skill(dir.path()).unwrap();
        assert!(!dir.path().join("gw").exists());

        fs::create_dir_all(dir.path().join("gw")).unwrap();
        fs::write(&file, "someone else's").unwrap();
        assert!(write_skill(dir.path(), "/gw").is_err());
        remove_skill(dir.path()).unwrap();
        assert!(file.exists());
    }
}
