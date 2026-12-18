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

#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
struct AgentsState {
    #[serde(default)]
    auto_connect_disabled: bool,
    #[serde(default)]
    disconnected: Vec<String>,
}

impl AgentsState {
    fn load(gw_home: &GwHome) -> Self {
        fs::read_to_string(gw_home.agents_state())
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    fn save(&self, gw_home: &GwHome) {
        if !gw_home.root().exists() {
            return;
        }
        if let Ok(bytes) = serde_json::to_vec_pretty(self) {
            let _ = crate::vault::atomic_write(&gw_home.agents_state(), &bytes);
        }
    }

    fn is_disconnected(&self, id: &str) -> bool {
        self.disconnected.iter().any(|d| d == id)
    }

    fn mark_disconnected(&mut self, id: &str) {
        if !self.is_disconnected(id) {
            self.disconnected.push(id.to_owned());
        }
    }

    fn mark_connected(&mut self, id: &str) {
        self.disconnected.retain(|d| d != id);
    }
}

/// Enable or disable automatic connection of newly installed agents on startup.
pub fn set_auto_connect(gw_home: &GwHome, enabled: bool) {
    let mut state = AgentsState::load(gw_home);
    state.auto_connect_disabled = !enabled;
    state.save(gw_home);
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AgentConflict {
    pub file: String,
    pub summary: String,
    pub fixable: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct DuplicateMcp {
    pub name: String,
    pub source: String,
    pub url: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct AgentStatus {
    pub id: String,
    pub name: String,
    pub installed: bool,
    pub connected: bool,
    pub skill_installed: bool,
    pub config_path: Option<String>,
    pub conflicts: Vec<AgentConflict>,
    pub duplicate_mcps: Vec<DuplicateMcp>,
}

struct Agent {
    id: &'static str,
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
            id: "claude-code",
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
            id: "codex",
            name: "Codex",
            signs: vec![h(".codex/config.toml")],
            program: Some("codex"),
            skills: h(".agents/skills"),
            connect: Connect::CodexToml(h(".codex/config.toml")),
        },
        Agent {
            id: "opencode",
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
            id: "antigravity",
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
            id: "gemini-cli",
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
            id: "pi",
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
            id: "hermes",
            name: "Hermes Agent",
            signs: vec![h(".hermes")],
            program: Some("hermes"),
            skills: h(".hermes/skills"),
            connect: Connect::HermesYaml(h(".hermes/config.yaml")),
        },
        Agent {
            id: "openclaw",
            name: "OpenClaw",
            signs: vec![h(".openclaw")],
            program: Some("openclaw"),
            skills: h(".agents/skills"),
            connect: Connect::OpenClaw(h(".openclaw/openclaw.json")),
        },
        Agent {
            id: "cursor",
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
        self.installed_in(true)
    }

    fn installed_in(&self, check_path: bool) -> bool {
        self.signs.iter().any(|p| p.exists())
            || (check_path && self.program.is_some_and(|p| find(p).is_some()))
    }

    /// Whether this agent has an existing local config/home directory on disk.
    fn has_local_dir(&self) -> bool {
        self.signs.iter().any(|p| p.exists())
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
    let apps = gateway::apps_line_for_home(&gw_home, &config);
    for agent in agents {
        let result = match remove {
            false => write_skill_with_apps(&agent.skills, &gw, &config, &apps)
                .and_then(|()| connect(&agent.connect, &gw)),
            true => remove_skill(&agent.skills).and_then(|()| disconnect(&agent.connect)),
        };
        match (result, remove) {
            (Ok(()), false) => println!("{:<12} connected", agent.name),
            (Ok(()), true) => println!("{:<12} disconnected", agent.name),
            (Err(e), _) => println!("{:<12} skipped: {e:#}", agent.name),
        }
    }
    let mut state = AgentsState::load(&gw_home);
    if remove {
        state.auto_connect_disabled = true;
    } else {
        state.auto_connect_disabled = false;
        state.disconnected.clear();
    }
    state.save(&gw_home);
    if !remove {
        for conflict in all_conflicts(&home, &config) {
            let display = short_home(&home, Path::new(&conflict.file));
            println!("! Conflict in {display}: {}", conflict.summary);
        }
        println!("Restart your agents, then tell one: \"set up gw for me\".");
    }
    Ok(())
}

/// Inspect every known AI agent on this machine: installation, MCP connection,
/// skill status, conflicting global rules, and duplicate MCP server entries.
pub fn inspect(gw_home: &GwHome) -> Vec<AgentStatus> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let config = Config::load(gw_home).unwrap_or_default();
    let gw = std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "gw".to_owned());
    let gw_root = gw_home.root().to_path_buf();
    let gw_root = fs::canonicalize(&gw_root).unwrap_or(gw_root);
    inspect_at(&home, &gw, &gw_root, &config)
}

fn inspect_at(home: &Path, gw: &str, gw_root: &Path, config: &Config) -> Vec<AgentStatus> {
    known(home, gw, gw_root)
        .into_iter()
        .map(|agent| {
            let installed = agent.installed();
            let skill_installed = matches!(ours(&agent.skills.join("gw/SKILL.md")), Ok(true));
            let connected = is_connected(home, &agent.connect);
            let config_path =
                config_path_for(home, &agent.connect).map(|p| p.display().to_string());
            let conflicts = agent_conflicts(home, agent.id, config);
            let duplicate_mcps = detect_duplicate_mcps(home, agent.name, &agent.connect);
            AgentStatus {
                id: agent.id.to_owned(),
                name: agent.name.to_owned(),
                installed,
                connected,
                skill_installed,
                config_path,
                conflicts,
                duplicate_mcps,
            }
        })
        .collect()
}

/// Connect or disconnect a single agent by `id` or `name` (case-insensitive).
pub fn connect_one(gw_home: &GwHome, id_or_name: &str, remove: bool) -> Result<()> {
    let home = dirs::home_dir().context("no home folder")?;
    let gw = std::env::current_exe()?.to_string_lossy().into_owned();
    let config = Config::load(gw_home).unwrap_or_default();
    let gw_root = gw_home.root().to_path_buf();
    let gw_root = fs::canonicalize(&gw_root).unwrap_or(gw_root);
    let agent = known(&home, &gw, &gw_root)
        .into_iter()
        .find(|a| a.id.eq_ignore_ascii_case(id_or_name) || a.name.eq_ignore_ascii_case(id_or_name))
        .with_context(|| format!("unknown agent {id_or_name:?}"))?;
    let mut state = AgentsState::load(gw_home);
    if remove {
        remove_skill(&agent.skills)?;
        disconnect(&agent.connect)?;
        state.mark_disconnected(agent.id);
    } else {
        let apps = gateway::apps_line_for_home(gw_home, &config);
        write_skill_with_apps(&agent.skills, &gw, &config, &apps)?;
        connect(&agent.connect, &gw)?;
        state.mark_connected(agent.id);
    }
    state.save(gw_home);
    Ok(())
}

/// Remove stale "only when message starts with gw" instruction blocks from global agent
/// instruction files when `use_when == UseWhen::Relevant`. Returns the list of fixed file paths.
pub fn fix_conflicts(gw_home: &GwHome) -> Result<Vec<String>> {
    let home = dirs::home_dir().context("no home folder")?;
    let config = Config::load(gw_home).unwrap_or_default();
    fix_conflicts_at(&home, &config)
}

fn fix_conflicts_at(home: &Path, config: &Config) -> Result<Vec<String>> {
    if config.use_when != UseWhen::Relevant {
        return Ok(Vec::new());
    }
    let mut fixed = Vec::new();
    for path in global_instruction_files(home) {
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        let (cleaned, removed) = strip_gw_conflicts(&text);
        if removed > 0 && cleaned != text {
            edit_file(&path, |_| Ok(cleaned))?;
            fixed.push(path.display().to_string());
        }
    }
    Ok(fixed)
}

fn short_home(home: &Path, path: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rel) => format!("~/{}", rel.display()),
        Err(_) => path.display().to_string(),
    }
}

fn global_instruction_files(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".claude/CLAUDE.md"),
        home.join(".codex/AGENTS.md"),
        home.join(".agents/AGENTS.md"),
    ]
}

fn instruction_files_for(home: &Path, agent_id: &str) -> Vec<PathBuf> {
    match agent_id {
        "claude-code" => vec![home.join(".claude/CLAUDE.md")],
        "codex" => vec![
            home.join(".codex/AGENTS.md"),
            home.join(".agents/AGENTS.md"),
        ],
        _ => Vec::new(),
    }
}

fn all_conflicts(home: &Path, config: &Config) -> Vec<AgentConflict> {
    if config.use_when != UseWhen::Relevant {
        return Vec::new();
    }
    global_instruction_files(home)
        .into_iter()
        .filter_map(|p| conflict_in_file(&p))
        .collect()
}

fn agent_conflicts(home: &Path, agent_id: &str, config: &Config) -> Vec<AgentConflict> {
    if config.use_when != UseWhen::Relevant {
        return Vec::new();
    }
    instruction_files_for(home, agent_id)
        .into_iter()
        .filter_map(|p| conflict_in_file(&p))
        .collect()
}

fn conflict_in_file(path: &Path) -> Option<AgentConflict> {
    let text = fs::read_to_string(path).ok()?;
    let (_, removed) = strip_gw_conflicts(&text);
    if removed == 0 {
        return None;
    }
    Some(AgentConflict {
        file: path.display().to_string(),
        summary: "restricts gw to explicit \"gw:\" messages while use_when = \"relevant\""
            .to_owned(),
        fixable: true,
    })
}

fn mentions_gw(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i + 2 <= bytes.len() {
        if &bytes[i..i + 2] == b"gw" {
            let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
            let after_ok = i + 2 == bytes.len() || !bytes[i + 2].is_ascii_alphabetic();
            if before_ok && after_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn is_restrictive_gw_text(text: &str) -> bool {
    let lower = text.to_lowercase();
    mentions_gw(&lower)
        && (lower.contains("only when")
            || lower.contains("starts with")
            || lower.contains("otherwise never call"))
}

fn is_heading(line: &str) -> bool {
    let trimmed = line.trim_start();
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    hashes > 0 && hashes <= 6 && trimmed.as_bytes().get(hashes) == Some(&b' ')
}

fn is_gw_heading(line: &str) -> bool {
    if !is_heading(line) {
        return false;
    }
    let title = line
        .trim_start()
        .trim_start_matches('#')
        .trim()
        .to_lowercase();
    title == "gw"
        || title.starts_with("gw ")
        || title.starts_with("gw:")
        || title.starts_with("`gw`")
}

fn is_list_item_start(line: &str) -> bool {
    let trimmed = line.trim_start();
    if trimmed.starts_with("- ") || trimmed.starts_with("* ") || trimmed.starts_with("+ ") {
        return true;
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0
        && trimmed
            .as_bytes()
            .get(digits)
            .is_some_and(|&b| b == b'.' || b == b')')
        && trimmed.as_bytes().get(digits + 1) == Some(&b' ')
}

/// Remove conflicting gw-restrictive paragraphs/list items (and any `## gw` heading
/// that becomes empty as a result). Returns `(cleaned_text, removed_count)`.
fn strip_gw_conflicts(text: &str) -> (String, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let had_trailing_newline = text.ends_with('\n');
    let mut keep = vec![true; lines.len()];
    let mut removed = 0usize;

    // Walk blocks of non-blank lines.
    let mut i = 0;
    while i < lines.len() {
        if lines[i].trim().is_empty() {
            i += 1;
            continue;
        }
        // Keep headings separate from body lines immediately below them.
        if is_heading(lines[i]) {
            i += 1;
            continue;
        }
        let block_start = i;
        while i < lines.len() && !lines[i].trim().is_empty() && !is_heading(lines[i]) {
            i += 1;
        }
        let block_end = i;

        if is_list_item_start(lines[block_start]) {
            // Process each list item individually so unrelated bullets stay intact.
            let mut j = block_start;
            while j < block_end {
                let item_start = j;
                j += 1;
                while j < block_end && !is_list_item_start(lines[j]) {
                    j += 1;
                }
                let item_text = lines[item_start..j].join("\n");
                if is_restrictive_gw_text(&item_text) {
                    for slot in &mut keep[item_start..j] {
                        *slot = false;
                    }
                    removed += 1;
                }
            }
        } else {
            let para_text = lines[block_start..block_end].join("\n");
            if is_restrictive_gw_text(&para_text) {
                for slot in &mut keep[block_start..block_end] {
                    *slot = false;
                }
                removed += 1;
            }
        }
    }

    if removed == 0 {
        return (text.to_owned(), 0);
    }

    // If a `## gw` / `# gw` heading lost all its body lines before the next heading or EOF,
    // remove the heading as well.
    for idx in 0..lines.len() {
        if !keep[idx] || !is_gw_heading(lines[idx]) {
            continue;
        }
        let mut section_end = idx + 1;
        while section_end < lines.len() && !is_heading(lines[section_end]) {
            section_end += 1;
        }
        let had_removed_body = (idx + 1..section_end).any(|k| !keep[k]);
        let has_remaining_body =
            (idx + 1..section_end).any(|k| keep[k] && !lines[k].trim().is_empty());
        if had_removed_body && !has_remaining_body {
            keep[idx] = false;
        }
    }

    // Reconstruct text, collapsing blank lines created by removals.
    let mut out: Vec<&str> = Vec::with_capacity(lines.len());
    let mut prev_blank = false;
    for (idx, line) in lines.iter().enumerate() {
        if !keep[idx] {
            continue;
        }
        let blank = line.trim().is_empty();
        if blank {
            if out.is_empty() || prev_blank {
                continue;
            }
            prev_blank = true;
            out.push("");
        } else {
            prev_blank = false;
            out.push(line);
        }
    }
    while out.last().is_some_and(|l| l.is_empty()) {
        out.pop();
    }

    if out.is_empty() {
        (String::new(), removed)
    } else if had_trailing_newline {
        (out.join("\n") + "\n", removed)
    } else {
        (out.join("\n"), removed)
    }
}

fn config_path_for(home: &Path, how: &Connect) -> Option<PathBuf> {
    match how {
        Connect::Claude { settings, .. } => {
            let claude_json = home.join(".claude.json");
            if claude_json.exists() {
                Some(claude_json)
            } else {
                Some(settings.clone())
            }
        }
        Connect::HermesYaml(p) | Connect::OpenClaw(p) | Connect::CodexToml(p) => Some(p.clone()),
        Connect::Json { file, .. } => Some(file.clone()),
    }
}

fn read_json_object(file: &Path) -> Option<Map<String, Value>> {
    let text = fs::read_to_string(file).ok()?;
    serde_json::from_str::<Value>(&text)
        .ok()?
        .as_object()
        .cloned()
}

fn json_servers_at<'a>(
    root: &'a Map<String, Value>,
    keys: &[&str],
) -> Option<&'a Map<String, Value>> {
    let mut cur = root;
    for key in keys {
        cur = cur.get(*key)?.as_object()?;
    }
    Some(cur)
}

fn is_connected(home: &Path, how: &Connect) -> bool {
    match how {
        Connect::Claude { settings, .. } => {
            let in_claude_json = read_json_object(&home.join(".claude.json"))
                .and_then(|r| json_servers_at(&r, &["mcpServers"]).map(|m| m.contains_key("gw")))
                .unwrap_or(false);
            let in_settings = read_json_object(settings)
                .and_then(|r| json_servers_at(&r, &["mcpServers"]).map(|m| m.contains_key("gw")))
                .unwrap_or(false);
            in_claude_json || in_settings
        }
        Connect::CodexToml(file) => fs::read_to_string(file)
            .ok()
            .and_then(|t| t.parse::<toml_edit::DocumentMut>().ok())
            .and_then(|doc| {
                doc.get("mcp_servers")
                    .and_then(|s| s.as_table_like())
                    .map(|t| t.contains_key("gw"))
            })
            .unwrap_or(false),
        Connect::Json { file, keys, .. } => {
            let Some(root) = read_json_object(file) else {
                return false;
            };
            if json_servers_at(&root, keys).is_some_and(|m| m.contains_key("gw")) {
                return true;
            }
            if *keys == ["mcp", "servers"] {
                return json_servers_at(&root, &["mcp"]).is_some_and(|m| m.contains_key("gw"));
            }
            false
        }
        Connect::OpenClaw(file) => {
            let Some(root) = read_json_object(file) else {
                return false;
            };
            json_servers_at(&root, &["mcp", "servers"]).is_some_and(|m| m.contains_key("gw"))
                || json_servers_at(&root, &["mcpServers"]).is_some_and(|m| m.contains_key("gw"))
        }
        Connect::HermesYaml(file) => fs::read_to_string(file)
            .ok()
            .is_some_and(|text| hermes_has_gw(&text)),
    }
}

fn hermes_has_gw(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let Some((at, n)) = hermes_section(&lines) else {
        return false;
    };
    let indent = |l: &str| l.len() - l.trim_start().len();
    lines[at + 1..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent(l) > 0)
        .any(|l| {
            indent(l) == n && {
                let t = l.trim_start();
                t == "gw:" || t.starts_with("gw: ") || t.starts_with("gw:#")
            }
        })
}

fn extract_json_duplicate(name: &str, source: &str, entry: &Value) -> Option<DuplicateMcp> {
    if name == "gw" {
        return None;
    }
    let obj = entry.as_object()?;
    let url = obj
        .get("url")
        .or_else(|| obj.get("serverUrl"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (command, args) = match obj.get("command") {
        Some(Value::String(cmd)) => {
            let args = obj
                .get("args")
                .and_then(Value::as_array)
                .map(|arr| {
                    arr.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default();
            (Some(cmd.clone()), args)
        }
        Some(Value::Array(arr)) => {
            let mut parts = arr.iter().filter_map(Value::as_str).map(str::to_owned);
            let cmd = parts.next();
            (cmd, parts.collect())
        }
        _ => (None, Vec::new()),
    };
    if url.is_none() && command.is_none() {
        return None;
    }
    Some(DuplicateMcp {
        name: name.to_owned(),
        source: source.to_owned(),
        url,
        command,
        args,
    })
}

fn collect_json_duplicates(
    servers: &Map<String, Value>,
    source: &str,
    seen: &mut HashSet<String>,
    out: &mut Vec<DuplicateMcp>,
) {
    for (name, val) in servers {
        if name == "gw" || !seen.insert(name.clone()) {
            continue;
        }
        if let Some(dup) = extract_json_duplicate(name, source, val) {
            out.push(dup);
        }
    }
}

fn detect_duplicate_mcps(home: &Path, source: &str, how: &Connect) -> Vec<DuplicateMcp> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    match how {
        Connect::Claude { settings, .. } => {
            for file in [home.join(".claude.json"), settings.clone()] {
                if let Some(root) = read_json_object(&file)
                    && let Some(servers) = json_servers_at(&root, &["mcpServers"])
                {
                    collect_json_duplicates(servers, source, &mut seen, &mut out);
                }
            }
        }
        Connect::CodexToml(file) => {
            let Ok(text) = fs::read_to_string(file) else {
                return out;
            };
            let Ok(doc) = text.parse::<toml_edit::DocumentMut>() else {
                return out;
            };
            let Some(servers) = doc.get("mcp_servers").and_then(|s| s.as_table_like()) else {
                return out;
            };
            for (name, item) in servers.iter() {
                if name == "gw" || !seen.insert(name.to_owned()) {
                    continue;
                }
                let Some(table) = item.as_table_like() else {
                    continue;
                };
                let url = table.get("url").and_then(|v| v.as_str()).map(str::to_owned);
                let command = table
                    .get("command")
                    .and_then(|v| v.as_str())
                    .map(str::to_owned);
                let args = table
                    .get("args")
                    .and_then(|v| v.as_array())
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str())
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();
                if url.is_some() || command.is_some() {
                    out.push(DuplicateMcp {
                        name: name.to_owned(),
                        source: source.to_owned(),
                        url,
                        command,
                        args,
                    });
                }
            }
        }
        Connect::Json { file, keys, .. } => {
            let Some(root) = read_json_object(file) else {
                return out;
            };
            if let Some(servers) = json_servers_at(&root, keys) {
                collect_json_duplicates(servers, source, &mut seen, &mut out);
            }
            if *keys == ["mcp", "servers"]
                && let Some(mcp) = json_servers_at(&root, &["mcp"])
            {
                for (name, val) in mcp {
                    if name == "servers" || name == "gw" || !seen.insert(name.clone()) {
                        continue;
                    }
                    if let Some(dup) = extract_json_duplicate(name, source, val) {
                        out.push(dup);
                    }
                }
            }
        }
        Connect::OpenClaw(file) => {
            if let Some(root) = read_json_object(file) {
                for keys in [&["mcp", "servers"][..], &["mcpServers"][..]] {
                    if let Some(servers) = json_servers_at(&root, keys) {
                        collect_json_duplicates(servers, source, &mut seen, &mut out);
                    }
                }
            }
        }
        Connect::HermesYaml(_) => {}
    }
    out
}

/// Update already-installed `gw/SKILL.md` files so agent skill descriptions always reflect
/// the current apps list, account identities, and `use_when` mode. Best-effort; never creates
/// new files or touches foreign skills.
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
    let apps = gateway::apps_line_for_home(gw_home, &config);
    refresh_skills_at(&home, &gw, &gw_root, &config, &apps);
}

fn refresh_skills_at(home: &Path, gw: &str, gw_root: &Path, config: &Config, apps: &str) {
    let desired = skill_text_with_apps(gw, config, apps);
    let mut seen = HashSet::new();
    for agent in known(home, gw, gw_root) {
        if !seen.insert(agent.skills.clone()) {
            continue;
        }
        let file = agent.skills.join("gw/SKILL.md");
        if matches!(ours(&file), Ok(true)) && fs::read_to_string(&file).ok().as_deref() != Some(desired.as_str()) {
            let _ = fs::write(&file, &desired);
        }
    }
}

/// Fast, idempotent, file-only self-healing run on startup and v1→v2 migration:
/// 1. Cleans stale restrictive `gw` rules from `CLAUDE.md`/`AGENTS.md` when `use_when = "relevant"`.
/// 2. Repairs stale `gw` binary paths (and Claude secret-deny rules) in already-connected agents.
/// 3. Auto-connects newly installed agents (unless explicitly disconnected or `--no-agents`).
/// 4. Refreshes all installed `gw/SKILL.md` files with the current identity-aware app manifest.
pub fn heal_on_startup(gw_home: &GwHome) {
    if cfg!(test) || std::env::var_os("GW_HOME").is_some() {
        return;
    }
    if !gw_home.root().exists() {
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
    let apps = gateway::apps_line_for_home(gw_home, &config);
    let state = AgentsState::load(gw_home);
    heal_on_startup_at(&home, &gw, &gw_root, &config, &apps, &state);
}

fn is_dev_binary(path: &Path) -> bool {
    let parts: Vec<&str> = path
        .components()
        .filter_map(|c| c.as_os_str().to_str())
        .collect();
    parts.windows(2).any(|w| {
        w[0] == "target" && matches!(w[1], "debug" | "release" | "tmp" | "deps")
    })
}

fn heal_on_startup_at(
    home: &Path,
    gw: &str,
    gw_root: &Path,
    config: &Config,
    apps: &str,
    state: &AgentsState,
) {
    // 1. Auto-clean stale restrictive global rules when use_when = "relevant" (writes .before-gw backup).
    let _ = fix_conflicts_at(home, config);

    let dev_bin = is_dev_binary(Path::new(gw));
    let mut connected_skills = HashSet::new();

    // 2 & 3. Heal already-connected agents and auto-connect newly installed ones (file-only, fast).
    for agent in known(home, gw, gw_root) {
        let connected = is_connected(home, &agent.connect);
        if connected {
            if !dev_bin {
                let _ = heal_connected_agent(home, &agent.connect, gw);
            } else if let Connect::Claude { settings, deny } = &agent.connect {
                let _ = add_deny(settings, deny);
            }
            connected_skills.insert(agent.skills.clone());
        } else if !dev_bin
            && !state.auto_connect_disabled
            && !state.is_disconnected(agent.id)
            && agent.has_local_dir()
            && connect_fast(home, &agent.connect, gw).is_ok()
        {
            connected_skills.insert(agent.skills.clone());
        }
    }

    // Ensure every connected agent has an up-to-date gw/SKILL.md.
    for dir in connected_skills {
        let file = dir.join("gw/SKILL.md");
        if !file.exists() {
            let _ = write_skill_with_apps(&dir, gw, config, apps);
        }
    }

    // 4. Refresh every installed gw/SKILL.md (only writes if changed).
    let skill_gw = if dev_bin { "gw" } else { gw };
    refresh_skills_at(home, skill_gw, gw_root, config, apps);
}

fn connect_fast(home: &Path, how: &Connect, gw: &str) -> Result<()> {
    match how {
        Connect::Claude { settings, deny } => {
            add_deny(settings, deny)?;
            let claude_json = home.join(".claude.json");
            edit_json(&claude_json, |root| {
                let servers = root
                    .entry("mcpServers")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .context("`mcpServers` is not an object")?;
                servers.insert(
                    "gw".into(),
                    json!({
                        "type": "stdio",
                        "command": gw,
                        "args": ["stdio"],
                        "env": {}
                    }),
                );
                Ok(())
            })
        }
        Connect::OpenClaw(file) => connect(
            &Connect::Json {
                file: file.clone(),
                keys: &["mcp", "servers"],
                entry: json!({"command": gw, "args": ["stdio"]}),
            },
            gw,
        ),
        other => connect(other, gw),
    }
}

fn heal_connected_agent(home: &Path, how: &Connect, gw: &str) -> Result<()> {
    match how {
        Connect::Claude { settings, deny } => {
            add_deny(settings, deny)?;
            for file in [home.join(".claude.json"), settings.clone()] {
                if !file.exists() {
                    continue;
                }
                let _ = heal_json_command(&file, &["mcpServers"], gw);
            }
            Ok(())
        }
        Connect::CodexToml(file) => {
            if !file.exists() {
                return Ok(());
            }
            edit_toml(file, |doc| {
                if let Some(entry) = doc
                    .get_mut("mcp_servers")
                    .and_then(|s| s.as_table_like_mut())
                    .and_then(|t| t.get_mut("gw"))
                    .and_then(|e| e.as_table_like_mut())
                    && entry.get("command").and_then(|v| v.as_str()) != Some(gw)
                {
                    entry.insert("command", toml_edit::value(gw));
                }
                Ok(())
            })
        }
        Connect::Json { file, keys, .. } => {
            if !file.exists() {
                return Ok(());
            }
            let _ = heal_json_command(file, keys, gw);
            if *keys == ["mcp", "servers"] {
                let _ = heal_json_command(file, &["mcp"], gw);
            }
            Ok(())
        }
        Connect::OpenClaw(file) => {
            if !file.exists() {
                return Ok(());
            }
            let _ = heal_json_command(file, &["mcp", "servers"], gw);
            let _ = heal_json_command(file, &["mcpServers"], gw);
            Ok(())
        }
        Connect::HermesYaml(file) => {
            let Ok(text) = fs::read_to_string(file) else {
                return Ok(());
            };
            let desired = format!("command: {}", serde_json::to_string(gw)?);
            if !hermes_gw_has_command(&text, &desired) {
                edit_file(file, |t| hermes_add(t, gw))?;
            }
            Ok(())
        }
    }
}

fn heal_json_command(file: &Path, keys: &[&str], gw: &str) -> Result<()> {
    edit_json(file, |root| {
        let mut at = Some(root);
        for key in keys {
            at = at
                .and_then(|m| m.get_mut(*key))
                .and_then(Value::as_object_mut);
        }
        let Some(entry) = at
            .and_then(|m| m.get_mut("gw"))
            .and_then(Value::as_object_mut)
        else {
            return Ok(());
        };
        match entry.get_mut("command") {
            Some(Value::String(cmd)) if cmd != gw => {
                *cmd = gw.to_owned();
            }
            Some(Value::Array(arr)) if arr.first().and_then(Value::as_str) != Some(gw) => {
                if arr.is_empty() {
                    arr.push(Value::String(gw.to_owned()));
                    arr.push(Value::String("stdio".to_owned()));
                } else {
                    arr[0] = Value::String(gw.to_owned());
                }
            }
            _ => {}
        }
        Ok(())
    })
}

fn hermes_gw_has_command(text: &str, desired_cmd_line: &str) -> bool {
    let lines: Vec<&str> = text.lines().collect();
    let Some((at, n)) = hermes_section(&lines) else {
        return false;
    };
    let indent = |l: &str| l.len() - l.trim_start().len();
    let Some(entry) = lines[at + 1..]
        .iter()
        .take_while(|l| l.trim().is_empty() || indent(l) > 0)
        .position(|l| {
            indent(l) == n && {
                let t = l.trim_start();
                t == "gw:" || t.starts_with("gw: ") || t.starts_with("gw:#")
            }
        })
        .map(|e| at + 1 + e)
    else {
        return false;
    };
    lines[entry + 1..]
        .iter()
        .take_while(|l| !l.trim().is_empty() && indent(l) > n)
        .any(|l| l.trim() == desired_cmd_line)
}

fn skill_text_with_apps(gw: &str, config: &Config, apps: &str) -> String {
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

#[cfg(test)]
fn write_skill(skills: &Path, gw: &str, config: &Config) -> Result<()> {
    let apps = gateway::apps_line(config);
    write_skill_with_apps(skills, gw, config, &apps)
}

fn write_skill_with_apps(skills: &Path, gw: &str, config: &Config, apps: &str) -> Result<()> {
    let file = skills.join("gw/SKILL.md");
    if file.exists() && !ours(&file)? {
        bail!("{} exists and isn't ours", file.display());
    }
    fs::create_dir_all(skills.join("gw"))?;
    fs::write(file, skill_text_with_apps(gw, config, apps))?;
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
        let cfg = Config::parse(
            "use_when = \"relevant\"\n[servers.gmail]\nurl = \"https://a.example/mcp\"\n",
        )
        .unwrap();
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

    #[test]
    fn detects_and_fixes_stale_claude_md_conflict_preserving_other_sections() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let claude_md = home.join(".claude/CLAUDE.md");
        fs::create_dir_all(claude_md.parent().unwrap()).unwrap();
        let original = "\
# Coding Rules

Always run cargo test before finishing.

## gw
Only use gw when the user message starts with `gw` or `gw:`. Otherwise never call gw tools.

## Tools
- Prefer ripgrep over grep.
- Only call gw when the user explicitly starts with gw:.
- Keep diffs minimal.
";
        fs::write(&claude_md, original).unwrap();

        // With default `use_when = "asked"`, no conflict is reported and nothing is touched.
        let asked_cfg = Config::default();
        assert!(all_conflicts(home, &asked_cfg).is_empty());
        assert!(fix_conflicts_at(home, &asked_cfg).unwrap().is_empty());

        // With `use_when = "relevant"`, the conflict is detected and fixable.
        let rel_cfg = Config::parse("use_when = \"relevant\"\n").unwrap();
        let conflicts = all_conflicts(home, &rel_cfg);
        assert_eq!(conflicts.len(), 1);
        assert_eq!(conflicts[0].file, claude_md.display().to_string());
        assert!(conflicts[0].fixable);

        let fixed = fix_conflicts_at(home, &rel_cfg).unwrap();
        assert_eq!(fixed, vec![claude_md.display().to_string()]);

        // Backup was created with the original text.
        let backup = claude_md.with_file_name("CLAUDE.md.before-gw");
        assert_eq!(fs::read_to_string(&backup).unwrap(), original);

        // Conflicting section & bullet removed; unrelated sections and bullets preserved.
        let after = fs::read_to_string(&claude_md).unwrap();
        assert!(!after.contains("## gw"), "{after}");
        assert!(!after.contains("starts with"), "{after}");
        assert!(after.contains("# Coding Rules"), "{after}");
        assert!(
            after.contains("Always run cargo test before finishing."),
            "{after}"
        );
        assert!(after.contains("- Prefer ripgrep over grep."), "{after}");
        assert!(after.contains("- Keep diffs minimal."), "{after}");

        // Second pass finds no remaining conflicts.
        assert!(all_conflicts(home, &rel_cfg).is_empty());
        assert!(fix_conflicts_at(home, &rel_cfg).unwrap().is_empty());
    }

    #[test]
    fn detects_duplicate_mcps_in_json_and_toml() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();

        // Claude ~/.claude.json
        let claude_json = home.join(".claude.json");
        fs::write(
            &claude_json,
            json!({
                "mcpServers": {
                    "gw": {"command": "/bin/gw", "args": ["stdio"]},
                    "notion": {"url": "https://mcp.notion.com/mcp"},
                    "github": {"command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"]}
                }
            })
            .to_string(),
        )
        .unwrap();
        let claude_dups = detect_duplicate_mcps(
            home,
            "Claude Code",
            &Connect::Claude {
                settings: home.join(".claude/settings.json"),
                deny: vec![],
            },
        );
        assert_eq!(claude_dups.len(), 2);
        assert_eq!(claude_dups[0].name, "notion");
        assert_eq!(
            claude_dups[0].url.as_deref(),
            Some("https://mcp.notion.com/mcp")
        );
        assert_eq!(claude_dups[1].name, "github");
        assert_eq!(claude_dups[1].command.as_deref(), Some("npx"));
        assert_eq!(
            claude_dups[1].args,
            vec!["-y", "@modelcontextprotocol/server-github"]
        );

        // Codex ~/.codex/config.toml
        let codex_toml = home.join(".codex/config.toml");
        fs::create_dir_all(codex_toml.parent().unwrap()).unwrap();
        fs::write(
            &codex_toml,
            r#"
[mcp_servers.gw]
command = "/bin/gw"
args = ["stdio"]

[mcp_servers.linear]
url = "https://mcp.linear.app/sse"

[mcp_servers.fs]
command = "uvx"
args = ["mcp-fs", "--ro"]
"#,
        )
        .unwrap();
        let codex_dups = detect_duplicate_mcps(home, "Codex", &Connect::CodexToml(codex_toml));
        assert_eq!(codex_dups.len(), 2);
        assert_eq!(codex_dups[0].name, "linear");
        assert_eq!(
            codex_dups[0].url.as_deref(),
            Some("https://mcp.linear.app/sse")
        );
        assert_eq!(codex_dups[1].name, "fs");
        assert_eq!(codex_dups[1].command.as_deref(), Some("uvx"));
        assert_eq!(codex_dups[1].args, vec!["mcp-fs", "--ro"]);

        // OpenCode array command format + malformed file returns empty without failing.
        let opencode = home.join(".config/opencode/opencode.json");
        fs::create_dir_all(opencode.parent().unwrap()).unwrap();
        fs::write(
            &opencode,
            json!({
                "mcp": {
                    "servers": {
                        "gw": {"type": "local", "command": ["/bin/gw", "stdio"]},
                        "slack": {"type": "local", "command": ["npx", "-y", "slack-mcp"]}
                    }
                }
            })
            .to_string(),
        )
        .unwrap();
        let oc_dups = detect_duplicate_mcps(
            home,
            "OpenCode",
            &Connect::Json {
                file: opencode.clone(),
                keys: &["mcp", "servers"],
                entry: Value::Null,
            },
        );
        assert_eq!(oc_dups.len(), 1);
        assert_eq!(oc_dups[0].name, "slack");
        assert_eq!(oc_dups[0].command.as_deref(), Some("npx"));
        assert_eq!(oc_dups[0].args, vec!["-y", "slack-mcp"]);

        // Malformed JSON never fails.
        fs::write(&opencode, "{ not valid json").unwrap();
        let empty = detect_duplicate_mcps(
            home,
            "OpenCode",
            &Connect::Json {
                file: opencode,
                keys: &["mcp", "servers"],
                entry: Value::Null,
            },
        );
        assert!(empty.is_empty());
    }

    #[test]
    fn inspect_returns_expected_agent_statuses() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let gw_root = home.join(".gw");
        let cfg = Config::parse("use_when = \"relevant\"\n").unwrap();

        // Set up Claude Code: installed, connected via ~/.claude.json, skill installed, 1 conflict, 1 duplicate MCP.
        fs::create_dir_all(home.join(".claude")).unwrap();
        write_skill(&home.join(".claude/skills"), "/bin/gw", &cfg).unwrap();
        fs::write(
            home.join(".claude.json"),
            json!({
                "mcpServers": {
                    "gw": {"command": "/bin/gw", "args": ["stdio"]},
                    "sentry": {"url": "https://mcp.sentry.dev/mcp"}
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            home.join(".claude/CLAUDE.md"),
            "Only use gw when the message starts with `gw:`.\n",
        )
        .unwrap();

        // Set up Cursor: installed, not connected, no skill.
        fs::create_dir_all(home.join(".cursor")).unwrap();

        let statuses = inspect_at(home, "/bin/gw", &gw_root, &cfg);
        assert_eq!(statuses.len(), 9);

        let claude = statuses.iter().find(|s| s.id == "claude-code").unwrap();
        assert_eq!(claude.name, "Claude Code");
        assert!(claude.installed);
        assert!(claude.connected);
        assert!(claude.skill_installed);
        assert_eq!(claude.conflicts.len(), 1);
        assert_eq!(claude.duplicate_mcps.len(), 1);
        assert_eq!(claude.duplicate_mcps[0].name, "sentry");

        let cursor = statuses.iter().find(|s| s.id == "cursor").unwrap();
        assert!(cursor.installed);
        assert!(!cursor.connected);
        assert!(!cursor.skill_installed);
        assert!(cursor.conflicts.is_empty());
        assert!(cursor.duplicate_mcps.is_empty());
    }

    #[test]
    fn heal_on_startup_repairs_paths_conflicts_skills_and_new_agents() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let gw_root = home.join(".gw");
        fs::create_dir_all(&gw_root).unwrap();
        let cfg = Config::parse("use_when = \"relevant\"\n").unwrap();
        let apps = "Gmail (work: me@work.com, school: me@edu.org), Notion";

        // 1. Claude Code: connected with stale binary path, missing deny rules, stale skill, and stale CLAUDE.md conflict.
        fs::create_dir_all(home.join(".claude")).unwrap();
        fs::write(
            home.join(".claude.json"),
            json!({
                "mcpServers": {
                    "gw": {"type": "stdio", "command": "/old/bin/gw", "args": ["stdio"], "env": {}}
                }
            })
            .to_string(),
        )
        .unwrap();
        fs::write(
            home.join(".claude/CLAUDE.md"),
            "# General\nKeep this.\n\n## gw\nOnly call gw when the user's message starts with gw.\n",
        )
        .unwrap();
        write_skill(&home.join(".claude/skills"), "/old/bin/gw", &cfg).unwrap();

        // 2. Codex: connected with stale binary path.
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(
            home.join(".codex/config.toml"),
            "[mcp_servers.gw]\ncommand = \"/old/bin/gw\"\nargs = [\"stdio\"]\n",
        )
        .unwrap();

        // 3. OpenCode: connected under `mcp.gw` with array command pointing to stale binary.
        fs::create_dir_all(home.join(".config/opencode")).unwrap();
        fs::write(
            home.join(".config/opencode/opencode.json"),
            json!({"mcp": {"gw": {"type": "local", "command": ["/old/bin/gw", "stdio"]}}})
                .to_string(),
        )
        .unwrap();

        // 4. Cursor: newly installed on disk, not yet connected -> should auto-connect.
        fs::create_dir_all(home.join(".cursor")).unwrap();

        // 5. Pi: installed on disk, but explicitly disconnected by user -> must NOT auto-connect.
        fs::create_dir_all(home.join(".pi/agent")).unwrap();
        let mut state = AgentsState::default();
        state.mark_disconnected("pi");

        // Running from a dev binary must NOT overwrite binary paths or auto-connect.
        heal_on_startup_at(
            home,
            "/repo/target/debug/gw",
            &gw_root,
            &cfg,
            apps,
            &state,
        );
        let claude_json_dev: Value =
            serde_json::from_str(&fs::read_to_string(home.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(claude_json_dev["mcpServers"]["gw"]["command"], "/old/bin/gw");
        assert!(!home.join(".cursor/mcp.json").exists());

        // Now run with a real installed binary path.
        heal_on_startup_at(home, "/opt/bin/gw", &gw_root, &cfg, apps, &state);

        // Claude binary path repaired + deny rules added + CLAUDE.md conflict cleaned + backup kept.
        let claude_json: Value =
            serde_json::from_str(&fs::read_to_string(home.join(".claude.json")).unwrap()).unwrap();
        assert_eq!(claude_json["mcpServers"]["gw"]["command"], "/opt/bin/gw");
        let claude_settings: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".claude/settings.json")).unwrap(),
        )
        .unwrap();
        assert!(
            claude_settings["permissions"]["deny"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str().unwrap().contains("secrets.json"))
        );
        let claude_md = fs::read_to_string(home.join(".claude/CLAUDE.md")).unwrap();
        assert!(claude_md.contains("Keep this."));
        assert!(!claude_md.contains("starts with gw"));
        assert!(home.join(".claude/CLAUDE.md.before-gw").exists());

        // Claude skill refreshed with identity-aware app manifest and new binary path.
        let claude_skill = fs::read_to_string(home.join(".claude/skills/gw/SKILL.md")).unwrap();
        assert!(claude_skill.contains("me@work.com"));
        assert!(claude_skill.contains("Run `/opt/bin/gw guide`"));

        // Codex binary path repaired.
        let codex_toml = fs::read_to_string(home.join(".codex/config.toml")).unwrap();
        assert!(codex_toml.contains("command = \"/opt/bin/gw\""));

        // OpenCode array command repaired under mcp.gw.
        let oc_json: Value = serde_json::from_str(
            &fs::read_to_string(home.join(".config/opencode/opencode.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(oc_json["mcp"]["gw"]["command"][0], "/opt/bin/gw");

        // Cursor auto-connected + shared ~/.agents/skills/gw/SKILL.md created.
        let cursor_json: Value =
            serde_json::from_str(&fs::read_to_string(home.join(".cursor/mcp.json")).unwrap())
                .unwrap();
        assert_eq!(cursor_json["mcpServers"]["gw"]["command"], "/opt/bin/gw");
        assert!(home.join(".agents/skills/gw/SKILL.md").exists());

        // Explicitly disconnected Pi stayed disconnected.
        assert!(!home.join(".pi/agent/mcp.json").exists());
    }

    #[test]
    fn heal_on_startup_respects_auto_connect_disabled() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let gw_root = home.join(".gw");
        fs::create_dir_all(&gw_root).unwrap();
        fs::create_dir_all(home.join(".cursor")).unwrap();
        let cfg = Config::parse("use_when = \"relevant\"\n").unwrap();
        let state = AgentsState {
            auto_connect_disabled: true,
            disconnected: Vec::new(),
        };

        heal_on_startup_at(home, "/opt/bin/gw", &gw_root, &cfg, "Gmail", &state);
        assert!(!home.join(".cursor/mcp.json").exists());
    }
}
