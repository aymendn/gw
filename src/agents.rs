//! `gw agents`: connect gw to every AI agent on this machine.
//!
//! Each gets the MCP connection and a tiny skill. The skill only says "run `gw guide`", so
//! what an agent learns always matches the installed gw and never goes stale.
//!
//! Claude Code is also told never to read gw's secrets (deny rules in its settings), since
//! they sit in a plain file. Other agents have no such setting; the guide asks them.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};

use crate::config::{Config, UseWhen};
use crate::gateway;
use crate::home::GwHome;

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
    Claude {
        settings: PathBuf,
        /// Deny rules that keep it out of gw's secrets.
        deny: Vec<String>,
    },
    /// Hermes Agent: `mcp_servers` in a YAML file, edited as text to keep comments.
    HermesYaml(PathBuf),
    /// OpenClaw: through `openclaw mcp`, since its config is JSON5. The file is the
    /// fallback when the command isn't on the PATH.
    OpenClaw(PathBuf),
    /// A JSON file with the server under these keys.
    Json {
        file: PathBuf,
        keys: &'static [&'static str],
        entry: Value,
    },
    CodexToml(PathBuf),
}

/// Claude Code deny rules for gw's secrets: the secrets file, its backups, and the token
/// files local apps keep while they run. Settings and skills stay open to agents.
fn deny_rules(home: &Path, gw_root: &Path) -> Vec<String> {
    let base = match gw_root.strip_prefix(home) {
        Ok(rel) => format!("~/{}", rel.display()),
        Err(_) => format!("/{}", gw_root.display()), // `//abs` is absolute
    };
    ["secrets.json", "backups/**", "run/**"]
        .iter()
        .map(|p| format!("Read({base}/{p})"))
        .collect()
}

fn known(home: &Path, gw: &str, gw_root: &Path) -> Vec<Agent> {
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
            connect: Connect::Claude {
                settings: match std::env::var_os("CLAUDE_CONFIG_DIR") {
                    Some(dir) if !dir.is_empty() => PathBuf::from(dir).join("settings.json"),
                    _ => h(".claude/settings.json"),
                },
                deny: deny_rules(home, gw_root),
            },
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
            name: "Hermes Agent",
            signs: vec![h(".hermes")],
            program: Some("hermes"),
            skills: h(".hermes/skills"),
            connect: Connect::HermesYaml(h(".hermes/config.yaml")),
        },
        Agent {
            name: "OpenClaw",
            signs: vec![h(".openclaw")],
            program: Some("openclaw"),
            skills: h(".agents/skills"),
            connect: Connect::OpenClaw(h(".openclaw/openclaw.json")),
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
    let gw_home = GwHome::resolve()?;
    let config = Config::load(&gw_home).unwrap_or_default();
    let gw_root = gw_home.root().to_path_buf();
    let gw_root = fs::canonicalize(&gw_root).unwrap_or(gw_root);
    let agents: Vec<Agent> = known(&home, &gw, &gw_root)
        .into_iter()
        .filter(Agent::installed)
        .collect();
    if agents.is_empty() {
        println!("No AI agents found. Connect one by hand: command `{gw}`, argument `stdio`.");
    }
    for agent in agents {
        let result = match remove {
            false => write_skill(&agent.skills, &gw, &config)
                .and_then(|()| connect(&agent.connect, &gw)),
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

/// Update already-installed `gw/SKILL.md` files so agent skill descriptions always reflect
/// the current apps list and `use_when` mode. Best-effort; never creates new files or touches
/// foreign skills.
pub fn refresh_skills(gw_home: &GwHome) {
    if cfg!(test) || std::env::var_os("GW_HOME").is_some() {
        return;
    }
    let Ok(config) = Config::load(gw_home) else {
        return;
    };
    let Some(home) = dirs::home_dir() else {
        return;
    };
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let gw = exe.to_string_lossy().into_owned();
    let gw_root = gw_home.root().to_path_buf();
    let gw_root = fs::canonicalize(&gw_root).unwrap_or(gw_root);
    let mut seen = HashSet::new();
    for agent in known(&home, &gw, &gw_root) {
        if !seen.insert(agent.skills.clone()) {
            continue;
        }
        let file = agent.skills.join("gw/SKILL.md");
        if matches!(ours(&file), Ok(true)) {
            let _ = fs::write(&file, skill_text(&gw, &config));
        }
    }
}

fn skill_text(gw: &str, config: &Config) -> String {
    let apps = gateway::apps_line(config);
    let description = match config.use_when {
        UseWhen::Asked => format!(
            "Set up or use gw, the user's private gateway to their apps ({apps}). Only when the user mentions gw or the gateway."
        ),
        UseWhen::Relevant => format!(
            "Set up or use gw, the user's gateway to their apps ({apps}). Use whenever a request needs one of them or the user mentions gw."
        ),
    };
    format!(
        "---
name: gw
description: {description}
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

fn write_skill(skills: &Path, gw: &str, config: &Config) -> Result<()> {
    let file = skills.join("gw/SKILL.md");
    if file.exists() && !ours(&file)? {
        bail!("{} exists and isn't ours", file.display());
    }
    fs::create_dir_all(skills.join("gw"))?;
    fs::write(file, skill_text(gw, config))?;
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
        Connect::Claude { settings, deny } => {
            add_deny(settings, deny)?;
            claude(&["mcp", "remove", "--scope", "user", "gw"]).ok();
            claude(&["mcp", "add", "--scope", "user", "gw", "--", gw, "stdio"])
        }
        Connect::HermesYaml(file) => edit_file(file, |text| hermes_add(text, gw)),
        Connect::OpenClaw(_) if find("openclaw").is_some() => {
            let entry = json!({"command": gw, "args": ["stdio"]}).to_string();
            run_program("openclaw", &["mcp", "set", "gw", &entry])
        }
        Connect::OpenClaw(file) => connect(
            &Connect::Json {
                file: file.clone(),
                keys: &["mcp", "servers"],
                entry: json!({"command": gw, "args": ["stdio"]}),
            },
            gw,
        ),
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
        Connect::Claude { settings, deny } => {
            claude(&["mcp", "remove", "--scope", "user", "gw"]).ok();
            remove_deny(settings, deny)
        }
        Connect::OpenClaw(_) if find("openclaw").is_some() => {
            if run_program("openclaw", &["mcp", "show", "gw"]).is_err() {
                return Ok(()); // not there
            }
            run_program("openclaw", &["mcp", "unset", "gw"])
        }
        Connect::OpenClaw(file) => disconnect(&Connect::Json {
            file: file.clone(),
            keys: &["mcp", "servers"],
            entry: Value::Null,
        }),
        Connect::Json { file, .. } | Connect::CodexToml(file) | Connect::HermesYaml(file)
            if !file.exists() =>
        {
            Ok(())
        }
        Connect::HermesYaml(file) => edit_file(file, |text| Ok(hermes_remove(text))),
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

fn add_deny(settings: &Path, deny: &[String]) -> Result<()> {
    edit_json(settings, |root| {
        let list = root
            .entry("permissions")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .context("`permissions` is not an object")?
            .entry("deny")
            .or_insert_with(|| json!([]))
            .as_array_mut()
            .context("`permissions.deny` is not a list")?;
        for rule in deny {
            if !list.iter().any(|r| r == rule.as_str()) {
                list.push(json!(rule));
            }
        }
        Ok(())
    })
}

fn remove_deny(settings: &Path, deny: &[String]) -> Result<()> {
    if !settings.exists() {
        return Ok(());
    }
    edit_json(settings, |root| {
        let Some(list) = root
            .get_mut("permissions")
            .and_then(|p| p.get_mut("deny"))
            .and_then(Value::as_array_mut)
        else {
            return Ok(());
        };
        list.retain(|r| !deny.iter().any(|d| r == d.as_str()));
        if list.is_empty() {
            let permissions = root["permissions"].as_object_mut().expect("checked");
            permissions.shift_remove("deny");
            if permissions.is_empty() {
                root.shift_remove("permissions");
            }
        }
        Ok(())
    })
}

fn claude(args: &[&str]) -> Result<()> {
    run_program("claude", args)
}

/// Hermes `mcp_servers` section: (index of its line, indent of its entries).
fn hermes_section(lines: &[&str]) -> Option<(usize, usize)> {
    let at = lines.iter().position(|l| {
        let rest = l.strip_prefix("mcp_servers:").map(str::trim);
        rest.is_some_and(|r| r.is_empty() || r.starts_with('#'))
    })?;
    let indent = lines[at + 1..]
        .iter()
        .find(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#'))
        .map(|l| l.len() - l.trim_start().len())
        .filter(|&n| n > 0)
        .unwrap_or(2);
    Some((at, indent))
}

fn hermes_add(text: &str, gw: &str) -> Result<String> {
    let text = hermes_remove(text);
    let mut lines: Vec<&str> = text.lines().collect();
    if lines.iter().any(|l| l.starts_with("mcp_servers:")) && hermes_section(&lines).is_none() {
        bail!(
            "`mcp_servers` in the Hermes config isn't a plain list of servers; add gw there by hand"
        );
    }
    if hermes_section(&lines).is_none() {
        lines.push("mcp_servers:");
    }
    let (at, n) = hermes_section(&lines).expect("just added");
    let (i, ii) = (" ".repeat(n), " ".repeat(n + 2));
    let block = [
        format!("{i}gw:"),
        format!("{ii}command: {}", serde_json::to_string(gw)?),
        format!("{ii}args: [\"stdio\"]"),
    ];
    let mut out: Vec<String> = lines.iter().map(|l| (*l).to_owned()).collect();
    out.splice(at + 1..at + 1, block);
    Ok(out.join("\n") + "\n")
}

/// Take gw's entry out of a Hermes config; the section too if that leaves it empty.
fn hermes_remove(text: &str) -> String {
    let mut lines: Vec<&str> = text.lines().collect();
    let Some((at, n)) = hermes_section(&lines) else {
        return text.to_owned();
    };
    let indent = |l: &str| l.len() - l.trim_start().len();
    let entry = lines[at + 1..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent(l) > 0)
        .position(|l| {
            indent(l) == n && {
                let t = l.trim_start();
                t == "gw:" || t.starts_with("gw: ") || t.starts_with("gw:#")
            }
        });
    let Some(entry) = entry.map(|e| at + 1 + e) else {
        return text.to_owned();
    };
    let end = lines[entry + 1..]
        .iter()
        .position(|l| l.trim().is_empty() || indent(l) <= n)
        .map_or(lines.len(), |e| entry + 1 + e);
    lines.drain(entry..end);
    let empty = lines[at + 1..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent(l) > 0)
        .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#'));
    if empty && lines.get(at + 1).is_none_or(|l| !l.starts_with(' ')) {
        lines.remove(at);
    }
    if lines.is_empty() {
        return String::new();
    }
    lines.join("\n") + "\n"
}

fn run_program(name: &str, args: &[&str]) -> Result<()> {
    let program = find(name).with_context(|| format!("the `{name}` command was not found"))?;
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
        let cfg = Config::parse("use_when = \"relevant\"\n[servers.gmail]\nurl = \"https://a.example/mcp\"\n").unwrap();
        write_skill(dir.path(), "/gw", &Config::default()).unwrap();
        write_skill(dir.path(), "/gw2", &cfg).unwrap();
        let file = dir.path().join("gw/SKILL.md");
        let text = fs::read_to_string(&file).unwrap();
        assert!(text.contains("/gw2 guide"), "{text}");
        assert!(text.contains("(Gmail)"), "{text}");
        assert!(text.contains("whenever a request needs one"), "{text}");
        remove_skill(dir.path()).unwrap();
        assert!(!dir.path().join("gw").exists());

        fs::create_dir_all(dir.path().join("gw")).unwrap();
        fs::write(&file, "someone else's").unwrap();
        assert!(write_skill(dir.path(), "/gw", &cfg).is_err());
        remove_skill(dir.path()).unwrap();
        assert!(file.exists());
    }

    #[test]
    fn claude_is_kept_out_of_secrets_only() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let deny = deny_rules(home, &home.join(".gw"));
        assert_eq!(
            deny,
            [
                "Read(~/.gw/secrets.json)",
                "Read(~/.gw/backups/**)",
                "Read(~/.gw/run/**)"
            ]
        );
        assert_eq!(
            deny_rules(home, Path::new("/srv/gw"))[0],
            "Read(//srv/gw/secrets.json)"
        );

        let file = home.join("settings.json");
        let original = json!({"model": "x", "permissions": {"deny": ["Read(./.env)"]}});
        fs::write(&file, original.to_string()).unwrap();
        add_deny(&file, &deny).unwrap();
        add_deny(&file, &deny).unwrap();
        let read =
            || -> Value { serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap() };
        assert_eq!(read()["permissions"]["deny"].as_array().unwrap().len(), 4);
        remove_deny(&file, &deny).unwrap();
        assert_eq!(read(), original);

        // Added from nothing, removed to nothing.
        let fresh = home.join("fresh.json");
        add_deny(&fresh, &deny).unwrap();
        remove_deny(&fresh, &deny).unwrap();
        assert_eq!(fs::read_to_string(&fresh).unwrap(), "{}\n");
    }

    #[test]
    fn hermes_yaml_keeps_the_rest() {
        let gw = "/bin/gw";
        // No section yet: one is added, and taken away again.
        let plain = "model: x # mine\n";
        let added = hermes_add(plain, gw).unwrap();
        assert_eq!(
            added,
            "model: x # mine\nmcp_servers:\n  gw:\n    command: \"/bin/gw\"\n    args: [\"stdio\"]\n"
        );
        assert_eq!(hermes_add(&added, gw).unwrap(), added);
        assert_eq!(hermes_remove(&added), plain);

        // Next to other servers, at their indent.
        let others = "mcp_servers:\n    time:\n        command: uvx\n# end\nmodel: x\n";
        let added = hermes_add(others, gw).unwrap();
        assert!(
            added.starts_with("mcp_servers:\n    gw:\n      command: \"/bin/gw\"\n      args: [\"stdio\"]\n    time:"),
            "{added}"
        );
        assert_eq!(hermes_remove(&added), others);

        // Anything unusual: left to the person.
        assert!(hermes_add("mcp_servers: {}\n", gw).is_err());
        assert_eq!(hermes_remove("mcp_servers: {}\n"), "mcp_servers: {}\n");
    }
}
