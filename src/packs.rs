//! Getting skills from elsewhere: a GitHub repository, or a folder on this computer.
//!
//! Only text is taken, never programs. What a skill says is followed by agents that can
//! reach the person's apps, so anything not from an app's own maker needs their yes.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, bail, ensure};
use rmcp::model::sha256_digest;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::task::JoinSet;

use crate::catalog;
use crate::config::{Config, safe_relative, valid_id};
use crate::home::GwHome;
use crate::human::{self, Answer};
use crate::index::Index;
use crate::skills::{self, SKILL_MD};

const MAX_FILES: usize = 40;
const MAX_BYTES: usize = 256 * 1024; // per file
/// Where a skill came from, kept next to it.
const ORIGIN: &str = ".gw.json";

#[derive(Serialize, Deserialize)]
struct Origin {
    from: String,
    skill: String,
    /// Of SKILL.md as downloaded, to notice the person's own edits.
    digest: String,
    #[serde(default)]
    commit: Option<String>,
    #[serde(default)]
    files: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Source {
    GitHub {
        repo: String,
        branch: String,
        /// Only look in this folder.
        under: String,
    },
    Folder(PathBuf),
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginServer {
    pub name: String,
    pub url: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PluginBundle {
    pub name: String,
    pub description: String,
    pub servers: Vec<PluginServer>,
    pub skills: Vec<String>,
}

/// A skill in a source.
#[derive(Debug, Clone, PartialEq)]
struct Pack {
    commit: Option<String>,
    /// Where it is in the source.
    dir: String,
    /// Relative to that. SKILL.md is one of them.
    files: Vec<String>,
}

impl Source {
    fn parse(text: &str) -> Result<Self> {
        if text.starts_with(['/', '.', '~']) {
            let path = match (text.strip_prefix("~/"), dirs::home_dir()) {
                (Some(rest), Some(home)) => home.join(rest),
                _ => PathBuf::from(text),
            };
            let path = fs::canonicalize(&path).with_context(|| format!("no folder {text}"))?;
            return Ok(Self::Folder(path));
        }
        let path = text
            .trim_start_matches("https://")
            .trim_start_matches("www.")
            .trim_start_matches("github.com/")
            .trim_end_matches('/');
        let parts: Vec<&str> = path.split('/').collect();
        let safe = |p: &&str| {
            let odd = |c: char| !c.is_ascii_alphanumeric() && !"-_. ".contains(c);
            !p.is_empty() && !p.starts_with('.') && !p.contains(odd)
        };
        ensure!(
            parts.len() >= 2 && parts.iter().all(safe),
            "{text:?} isn't a GitHub repository (like `owner/name`) or a folder (like `./name`)"
        );
        let (branch, under) = match &parts[2..] {
            [] => ("HEAD", String::new()),
            ["tree" | "blob", branch, rest @ ..] => {
                let rest = rest.join("/");
                let dir = rest.strip_suffix(SKILL_MD).unwrap_or(&rest);
                (*branch, dir.trim_end_matches('/').to_owned())
            }
            _ => bail!("{text:?} isn't the address of a repository or a folder in one"),
        };
        Ok(Self::GitHub {
            repo: format!("{}/{}", parts[0], parts[1].trim_end_matches(".git")),
            branch: branch.to_owned(),
            under,
        })
    }

    /// Something `parse` understands.
    fn address(&self) -> String {
        match self {
            Self::Folder(path) => path.display().to_string(),
            Self::GitHub {
                repo,
                branch,
                under,
            } => match (branch.as_str(), under.as_str()) {
                ("HEAD", "") => repo.clone(),
                (_, "") => format!("{repo}/tree/{branch}"),
                _ => format!("{repo}/tree/{branch}/{under}"),
            },
        }
    }

    /// From an app's own maker, as built into gw.
    fn is_known(&self) -> bool {
        let address = self.address();
        let mut packs = catalog::all().values().filter_map(|a| a.skills.as_ref());
        packs.any(|p| p.from == address)
    }

    async fn list_files(&self) -> Result<(Vec<String>, String)> {
        match self {
            Self::Folder(path) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                Ok((skills::files_in(path), name.into_owned()))
            }
            Self::GitHub {
                repo,
                branch,
                under,
            } => {
                let url =
                    format!("https://api.github.com/repos/{repo}/git/trees/{branch}?recursive=1");
                let tree: Value = serde_json::from_slice(&download(&url).await?)?;
                let files = tree["tree"].as_array().into_iter().flatten();
                let files = files
                    .filter(|f| f["type"] == "blob")
                    .filter(|f| f["size"].as_u64().unwrap_or(0) <= MAX_BYTES as u64)
                    .filter_map(|f| Some(f["path"].as_str()?.to_owned()))
                    .collect();
                let name = under.rsplit('/').next().filter(|n| !n.is_empty());
                let name = name.or(repo.split('/').nth(1)).unwrap_or_default();
                Ok((files, name.to_owned()))
            }
        }
    }

    fn under(&self) -> &str {
        match self {
            Self::Folder(_) => "",
            Self::GitHub { under, .. } => under.as_str(),
        }
    }

    /// All its skills, by name.
    async fn skills(&self) -> Result<BTreeMap<String, Pack>> {
        // Git trees identify content, not the commit. Resolve the ref once for all downloads.
        let mut pinned = self.clone();
        let mut commit = None;
        if let Self::GitHub { repo, branch, .. } = &mut pinned {
            let url = format!("https://api.github.com/repos/{repo}/commits/{branch}");
            let info: Value = serde_json::from_slice(&download(&url).await?)?;
            *branch = info["sha"]
                .as_str()
                .context("missing GitHub commit")?
                .to_owned();
            commit = Some(branch.clone());
        }
        let (paths, fallback) = pinned.list_files().await?;
        let mut found = packs(&paths, self.under(), &fallback);
        for pack in found.values_mut() {
            pack.commit.clone_from(&commit);
        }
        Ok(found)
    }

    async fn read_raw(&self, path: &str) -> Result<String> {
        let bytes = match self {
            Self::Folder(root) => fs::read(root.join(path))?,
            Self::GitHub { repo, branch, .. } => {
                let base = format!("https://raw.githubusercontent.com/{repo}/{branch}");
                let mut url = url::Url::parse(&base)?;
                url.path_segments_mut()
                    .ok()
                    .context("bad address")?
                    .extend(path.split('/'));
                download(url.as_str()).await?
            }
        };
        ensure!(bytes.len() <= MAX_BYTES, "{path} is too big");
        String::from_utf8(bytes).with_context(|| format!("{path} isn't text"))
    }

    async fn read(&self, pack: &Pack, file: &str) -> Result<String> {
        let path = match pack.dir.as_str() {
            "" => file.to_owned(),
            dir => format!("{dir}/{file}"),
        };
        self.read_raw(&path).await
    }

    async fn try_read_manifest(&self, tree_paths: &[String], rel: &str) -> Option<String> {
        let rel = rel.trim_start_matches("./");
        if !safe_relative(Path::new(rel)) {
            return None;
        }
        match self {
            Self::Folder(root) => {
                let full = root.join(rel);
                if !full.is_file() {
                    return None;
                }
                self.read_raw(rel).await.ok()
            }
            Self::GitHub { under, .. } => {
                let full = if under.is_empty() {
                    rel.to_owned()
                } else {
                    format!("{under}/{rel}")
                };
                if !tree_paths.iter().any(|p| p == &full) {
                    return None;
                }
                self.read_raw(&full).await.ok()
            }
        }
    }
}

/// Find the skills in a list of files: every folder with a SKILL.md.
fn packs(paths: &[String], under: &str, fallback: &str) -> BTreeMap<String, Pack> {
    let in_dir = |path: &str, dir: &str| -> Option<String> {
        match dir {
            "" => Some(path.to_owned()),
            _ => Some(path.strip_prefix(dir)?.strip_prefix('/')?.to_owned()),
        }
    };
    let mut dirs: Vec<&str> = paths
        .iter()
        .filter(|p| in_dir(p, under).is_some_and(|p| !p.split('/').any(|s| s.starts_with('.'))))
        .filter_map(|p| match p.as_str() {
            SKILL_MD => Some(""),
            p => p.strip_suffix(SKILL_MD)?.strip_suffix('/'),
        })
        .collect();
    // Repositories often hold copies for other agents; the shortest path is the original.
    dirs.sort_by_key(|d| (d.split('/').count(), *d));
    let mut out = BTreeMap::new();
    for dir in dirs {
        let name = match dir.rsplit('/').next() {
            Some("") | None => fallback,
            Some(name) => name,
        };
        let name = name.to_lowercase().replace([' ', '.'], "-");
        if !valid_id(&name) || out.contains_key(&name) {
            continue;
        }
        let mut files: Vec<String> = paths
            .iter()
            .filter_map(|p| in_dir(p, dir))
            .filter(|f| skills::is_text(f) && f != SKILL_MD)
            .filter(|f| !f.split('/').any(|s| s.starts_with(['.', '_'])))
            .filter(|f| !f.starts_with("eval") && f != "CHANGELOG.md")
            .collect();
        files.truncate(MAX_FILES - 1);
        files.insert(0, SKILL_MD.into());
        let dir = dir.to_owned();
        out.insert(
            name,
            Pack {
                dir,
                files,
                commit: None,
            },
        );
    }
    out
}

async fn download(url: &str) -> Result<Vec<u8>> {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        let client = reqwest::Client::builder().user_agent("gw");
        let client = client.timeout(Duration::from_secs(30)).build();
        client.expect("a plain web client")
    });
    let response = CLIENT.get(url).send().await.context("downloading")?;
    match response.status().as_u16() {
        200 => Ok(response.bytes().await?.to_vec()),
        403 | 429 => bail!("GitHub allows only so many downloads an hour; try again later"),
        404 => bail!("there is no such public repository or file"),
        code => bail!("GitHub answered with error {code}"),
    }
}

#[derive(Debug, PartialEq)]
enum Done {
    New,
    Updated,
    Same,
    /// The person changed it, so it was left alone.
    Edited,
}

#[derive(Debug, Default)]
struct SkillDiff {
    added: Vec<String>,
    modified: Vec<String>,
    removed: Vec<String>,
}
fn diff_files(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> SkillDiff {
    let mut diff = SkillDiff::default();
    for (path, hash) in new {
        match old.get(path) {
            None => diff.added.push(path.clone()),
            Some(previous) if previous != hash => diff.modified.push(path.clone()),
            _ => {}
        }
    }
    diff.removed = old
        .keys()
        .filter(|k| !new.contains_key(*k))
        .cloned()
        .collect();
    diff
}

fn hashes(folder: &Path) -> Result<BTreeMap<String, String>> {
    skills::files_in(folder)
        .into_iter()
        .filter(|p| skills::is_text(p))
        .map(|p| {
            let digest = sha256_digest(&fs::read(folder.join(&p))?);
            Ok((p, digest.trim_start_matches("sha256:").to_owned()))
        })
        .collect()
}

fn line_summary(old: &str, new: &str) -> String {
    let a: Vec<_> = old.lines().collect();
    let b: Vec<_> = new.lines().collect();
    if a == b {
        return "+0 / -0 lines".into();
    }
    // Bound the longest-common-subsequence work for large documents.
    if a.len().saturating_mul(b.len()) > 4_000_000 {
        return format!("{} → {} total lines", a.len(), b.len());
    }
    let mut lengths = vec![0; b.len() + 1];
    for x in &a {
        let mut diagonal = 0;
        for (j, y) in b.iter().enumerate() {
            let above = lengths[j + 1];
            lengths[j + 1] = if x == y {
                diagonal + 1
            } else {
                above.max(lengths[j])
            };
            diagonal = above;
        }
    }
    let common = lengths[b.len()];
    format!("+{} / -{} lines", b.len() - common, a.len() - common)
}

/// Download one skill as `name` (`notion/meeting-prep`).
async fn install(
    home: &GwHome,
    source: &Source,
    pack: &Pack,
    name: &str,
    review: bool,
) -> Result<Done> {
    let dest = home.skills().join(name);
    let existing = skills::find(home, name);
    let from = source.address();
    let mut source = source.clone();
    if let (Source::GitHub { branch, .. }, Some(commit)) = (&mut source, &pack.commit) {
        branch.clone_from(commit);
    }
    let previous = if let Some(existing) = &existing {
        let Some(old) = origin(existing.folder()) else {
            return Ok(Done::Edited);
        };
        let current = hashes(&dest)?;
        if old.digest != sha256_digest(&fs::read(&existing.path)?)
            || (!old.files.is_empty() && old.files != current)
        {
            return Ok(Done::Edited);
        }
        Some((old, current))
    } else {
        None
    };
    let text = source.read(pack, SKILL_MD).await?;
    let digest = sha256_digest(text.as_bytes());
    let parent = dest.parent().context("no folder")?;
    let staging = parent.join(format!(".new-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    let filled = async {
        fs::write(staging.join(SKILL_MD), &text)?;
        let mut files = JoinSet::new();
        for file in pack.files.iter().filter(|f| *f != SKILL_MD).cloned() {
            ensure!(safe_relative(Path::new(&file)), "unsafe path");
            let (source, pack) = (source.clone(), pack.clone());
            files.spawn(async move {
                let text = source.read(&pack, &file).await;
                (file, text)
            });
        }
        while let Some(done) = files.join_next().await {
            let (file, text) = done?;
            let (path, text) = (staging.join(file), text?);
            fs::create_dir_all(path.parent().context("no folder")?)?;
            fs::write(path, text)?;
        }
        let files = hashes(&staging)?;
        if let Some((old, current)) = previous {
            if current == files {
                return Ok(Done::Same);
            }
            let diff = diff_files(&current, &files);
            // Older installs have no baseline for supporting files.
            if old.files.is_empty()
                && diff
                    .modified
                    .iter()
                    .chain(&diff.removed)
                    .any(|p| p != SKILL_MD)
            {
                return Ok(Done::Edited);
            }
            if review {
                let lines = line_summary(&fs::read_to_string(dest.join(SKILL_MD))?, &text);
                let mut question = format!(
                    "Update {name} from {from}?\n{} → {}\nSKILL.md: {lines}",
                    old.digest, digest
                );
                if let Some(commit) = &pack.commit {
                    question.push_str(&format!(
                        "\nCommit: {} → {commit}",
                        old.commit.as_deref().unwrap_or("unknown")
                    ));
                }
                for (label, paths) in [
                    ("Added", diff.added),
                    ("Modified", diff.modified),
                    ("Removed", diff.removed),
                ] {
                    if !paths.is_empty() {
                        question.push_str(&format!("\n{label}: {}", paths.join(", ")));
                    }
                }
                match human::approve(&question) {
                    Answer::Approved => {}
                    Answer::Declined => bail!("update declined"),
                    _ => bail!("update requires approval in a terminal"),
                }
            }
            if hashes(&dest)? != current {
                return Ok(Done::Edited);
            }
        }
        let origin = Origin {
            files,
            commit: pack.commit.clone(),
            from,
            skill: pack.dir.rsplit('/').next().unwrap_or_default().to_owned(),
            digest,
        };
        fs::write(staging.join(ORIGIN), serde_json::to_vec(&origin)?)?;
        if existing.is_some() {
            fs::remove_dir_all(&dest)?;
        }
        fs::rename(&staging, &dest)?;
        Ok(match existing {
            Some(_) => Done::Updated,
            None => Done::New,
        })
    };
    let result: Result<Done> = filled.await;
    let _ = fs::remove_dir_all(&staging);
    result
}

fn origin(folder: Option<&Path>) -> Option<Origin> {
    serde_json::from_slice(&fs::read(folder?.join(ORIGIN)).ok()?).ok()
}

/// Install several, saying how each went.
async fn install_all(
    home: &GwHome,
    source: &Source,
    wanted: &[(String, &Pack)],
    review: bool,
) -> Result<()> {
    for (name, pack) in wanted {
        match install(home, source, pack, name, review).await? {
            Done::New => println!("{name}: added."),
            Done::Updated => println!("{name}: updated."),
            Done::Same => println!("{name}: up to date."),
            Done::Edited => println!("{name}: kept as you wrote it."),
        }
    }
    Ok(())
}

/// The skills gw knows for a built-in app, or just one of them.
pub async fn add_for_app(home: &GwHome, app: &str, only: Option<&str>) -> Result<()> {
    let Some(known) = &catalog::get(app)?.skills else {
        bail!(
            "gw knows no skills for {app}. From a repository: `gw skills add OWNER/REPO --app {app}`"
        );
    };
    let source = Source::parse(&known.from)?;
    let found = source.skills().await?;
    let mut wanted = Vec::new();
    for name in &known.names {
        let short = catalog::short_name(app, name);
        if only.is_some_and(|o| o != short && o != name) {
            continue;
        }
        match found.get(name) {
            Some(pack) => wanted.push((format!("{app}/{short}"), pack)),
            None => println!("{app}/{short}: no longer published by {}.", known.from),
        }
    }
    if let Some(only) = only {
        ensure!(!wanted.is_empty(), "no skill {only} for {app}");
    }
    install_all(home, &source, &wanted, false).await
}

#[derive(clap::Args)]
pub struct Add {
    /// An app (`notion`), a GitHub repository (`owner/name` or its address), or a folder
    from: String,
    /// Which of its skills
    names: Vec<String>,
    /// Make them skills for this app
    #[arg(long)]
    app: Option<String>,
    /// Add all it has
    #[arg(long, conflicts_with = "names")]
    all: bool,
}

pub async fn add(home: &GwHome, args: Add) -> Result<()> {
    home.ensure()?;
    let (first, rest) = args.from.split_once('/').unzip();
    let app = first.unwrap_or(&args.from);
    if let Some(known) = catalog::all().get(app) {
        let names = known.skills.iter().flat_map(|s| &s.names);
        let mut names = names.map(|n| catalog::short_name(app, n));
        if rest.is_none_or(|rest| names.any(|n| n == rest)) {
            return add_for_app(home, app, rest).await;
        }
    }

    let source = Source::parse(&args.from)?;
    let found = source.skills().await?;
    ensure!(!found.is_empty(), "no skills (SKILL.md files) there");
    let wanted: Vec<&String> = match args.names.as_slice() {
        [] if args.all || found.len() == 1 => found.keys().collect(),
        [] => {
            println!("It has {} skills:", found.len());
            for name in found.keys() {
                println!("  {name}");
            }
            println!("Add some with `gw skills add {} NAME ...`.", args.from);
            return Ok(());
        }
        names => {
            for name in names {
                ensure!(found.contains_key(name), "no skill {name} there");
            }
            names.iter().collect()
        }
    };
    let app = args.app.as_deref();
    if let Some(app) = app {
        let config = Config::load(home)?;
        let known = catalog::all().contains_key(app) || config.servers.contains_key(app);
        ensure!(known, "no app named {app}");
    }
    let wanted: Vec<(String, &Pack)> = wanted
        .into_iter()
        .map(|name| match app {
            Some(app) => {
                let short = catalog::short_name(app, name);
                (format!("{app}/{short}"), &found[name])
            }
            None => (name.clone(), &found[name]),
        })
        .collect();
    let names: Vec<&str> = wanted.iter().map(|(n, _)| n.as_str()).collect();
    approve(&source, "Add", &names)?;
    install_all(home, &source, &wanted, false).await
}

fn approve(source: &Source, verb: &str, names: &[&str]) -> Result<()> {
    if source.is_known() {
        return Ok(());
    }
    let question = format!(
        "{verb} skills from {}?\n\n{}\n\nA skill is instructions your AI agents follow while they can use your apps. Only say yes if you trust who wrote it.",
        source.address(),
        names.join("\n")
    );
    match human::approve(&question) {
        Answer::Approved => Ok(()),
        Answer::Declined => bail!("the user did not approve it; don't try to work around it"),
        _ => bail!("this needs the user's approval; they should run it in a terminal"),
    }
}

/// Fetch newer versions of everything that was downloaded, or one skill.
pub async fn update(home: &GwHome, only: Option<&str>) -> Result<()> {
    let mut sources: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    for skill in skills::all(home) {
        if only.is_some_and(|o| o != skill.name && Some(o) != skill.app()) {
            continue;
        }
        if let Some(o) = origin(skill.folder()) {
            sources
                .entry(o.from)
                .or_default()
                .push((skill.name, o.skill));
        }
    }
    if sources.is_empty() {
        println!("Nothing to update.");
    }
    for (from, list) in sources {
        let source = Source::parse(&from)?;
        let found = source.skills().await?;
        let mut wanted = Vec::new();
        for (name, theirs) in &list {
            match found
                .get(theirs)
                .or_else(|| found.values().next().filter(|_| found.len() == 1))
            {
                Some(pack) => wanted.push((name.clone(), pack)),
                None => println!("{name}: no longer published by {from}."),
            }
        }
        install_all(home, &source, &wanted, true).await?;
    }
    Ok(())
}

pub fn remove(home: &GwHome, name: &str) -> Result<()> {
    delete(home, name)?;
    println!("Removed {name}.");
    Ok(())
}

pub fn delete(home: &GwHome, name: &str) -> Result<()> {
    let skill = skills::find(home, name).with_context(|| format!("no skill named {name}"))?;
    match skill.folder() {
        Some(folder) => fs::remove_dir_all(folder)?,
        None => fs::remove_file(&skill.path)?,
    }
    if let Some(app) = skill.app() {
        let _ = fs::remove_dir(home.skills().join(app)); // only if empty
    }
    Ok(())
}

/// Everything there is, and what could be added.
pub fn list(home: &GwHome) -> Result<()> {
    let line = |mark: &str, name: &str, about: &str| {
        let about: String = about.chars().take(60).collect();
        println!("{mark} {name:<34} {about}");
    };
    let config = Config::load(home)?;
    let index = Index::load(home);
    let local = |skill: &skills::Skill, about: &str| {
        line("*", &skill.name, about);
        let triggers = skill.triggers();
        if !triggers.is_empty() {
            println!("  Triggers: {}", triggers.join(", "));
        }
        if let Some(note) = skill.warning_note(&config, &index, None) {
            println!("  {note}");
        }
    };
    let (apps, general) = skills::overview(home, &config, &index);
    for app in &apps {
        for note in &app.notes {
            local(note, "your notes");
        }
        for skill in &app.skills {
            local(skill, &skill.description());
        }
        for (name, description) in &app.offered {
            line("*", name, description);
        }
        for name in &app.missing {
            line(" ", name, &format!("not added: gw skills add {name}"));
        }
    }
    for skill in &general {
        local(skill, &skill.description());
    }
    println!("\nAdd all of an app's:     gw skills add notion");
    println!("From a repository:       gw skills add OWNER/REPO [NAME] [--app APP]");
    println!("Write or edit your own:  gw tui");
    Ok(())
}

/// Inspect a Codex or Claude Code plugin bundle (GitHub `owner/repo` / URL or local folder).
/// Discovers skills plus plugin metadata (`plugin.json`) and MCP servers (`.mcp.json` or inline `mcpServers`).
pub async fn inspect_plugin(from: &str) -> Result<PluginBundle> {
    let source = Source::parse(from)?;
    let (paths, fallback) = source.list_files().await?;
    let skills: Vec<String> = packs(&paths, source.under(), &fallback)
        .into_keys()
        .collect();

    let mut name = fallback;
    let mut description = String::new();
    let mut servers = Vec::new();
    let mut seen_servers = HashSet::new();
    let mut extra_mcp_paths: Vec<String> = Vec::new();

    for manifest in [
        ".codex-plugin/plugin.json",
        ".claude-plugin/plugin.json",
        "plugin.json",
    ] {
        let Some(text) = source.try_read_manifest(&paths, manifest).await else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(n) = json
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            name = n.to_owned();
        }
        if let Some(d) = json.get("description").and_then(Value::as_str) {
            description = d.to_owned();
        }
        match json.get("mcpServers") {
            Some(Value::Object(map)) => {
                parse_mcp_servers_map(map, &mut seen_servers, &mut servers);
            }
            Some(Value::String(path)) => {
                extra_mcp_paths.push(path.clone());
            }
            _ => {}
        }
        break;
    }

    let mut mcp_candidates = extra_mcp_paths;
    mcp_candidates.push(".mcp.json".to_owned());
    mcp_candidates.push("mcp.json".to_owned());

    for mcp_file in mcp_candidates {
        let Some(text) = source.try_read_manifest(&paths, &mcp_file).await else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        if let Some(map) = json.get("mcpServers").and_then(Value::as_object) {
            parse_mcp_servers_map(map, &mut seen_servers, &mut servers);
        } else if let Some(map) = json.as_object() {
            parse_mcp_servers_map(map, &mut seen_servers, &mut servers);
        }
    }

    Ok(PluginBundle {
        name,
        description,
        servers,
        skills,
    })
}

fn parse_mcp_servers_map(
    map: &serde_json::Map<String, Value>,
    seen: &mut HashSet<String>,
    out: &mut Vec<PluginServer>,
) {
    for (name, val) in map {
        let Some(obj) = val.as_object() else {
            continue;
        };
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
                (parts.next(), parts.collect())
            }
            _ => (None, Vec::new()),
        };
        if url.is_none() && command.is_none() {
            continue;
        }
        if seen.insert(name.clone()) {
            out.push(PluginServer {
                name: name.clone(),
                url,
                command,
                args,
            });
        }
    }
}

/// Install all discovered skills from a plugin source under `app/<skill>` (or `<skill>` if `app` is None).
/// Returns the installed skill names.
pub async fn install_plugin_skills(
    home: &GwHome,
    from: &str,
    app: Option<&str>,
) -> Result<Vec<String>> {
    home.ensure()?;
    let source = Source::parse(from)?;
    let found = source.skills().await?;
    let mut installed = Vec::new();
    for (name, pack) in &found {
        let dest_name = match app {
            Some(app) => {
                let short = catalog::short_name(app, name);
                format!("{app}/{short}")
            }
            None => name.clone(),
        };
        install(home, &source, pack, &dest_name, false).await?;
        installed.push(dest_name);
    }
    Ok(installed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrity() {
        let old: Origin = serde_json::from_str(r#"{"from":"x","skill":"s","digest":"d"}"#).unwrap();
        assert!(old.files.is_empty() && old.commit.is_none());
        let diff = diff_files(
            &BTreeMap::from([("a".into(), "1".into()), ("b".into(), "2".into())]),
            &BTreeMap::from([("b".into(), "3".into()), ("c".into(), "4".into())]),
        );
        assert_eq!(diff.added, ["c"]);
        assert_eq!(diff.modified, ["b"]);
        assert_eq!(diff.removed, ["a"]);
        assert_eq!(line_summary("a\nb\nc", "a\nx\nc\ny"), "+2 / -1 lines");
    }
    #[test]
    fn sources() {
        let address = |s: &str| Source::parse(s).map(|s| s.address());
        for same in [
            "a/b",
            "github.com/a/b",
            "https://github.com/a/b/",
            "https://github.com/a/b.git",
        ] {
            assert_eq!(address(same).unwrap(), "a/b", "{same}");
        }
        let deep = "https://github.com/a/b/blob/main/skills/x/SKILL.md";
        assert_eq!(address(deep).unwrap(), "a/b/tree/main/skills/x");
        for bad in [
            "a",
            "a/../b",
            "https://evil.com/a?b",
            "a/b/c",
            "a/b/tree/x/../y",
        ] {
            assert!(Source::parse(bad).is_err(), "{bad}");
        }
        assert!(
            Source::parse("makenotion/claude-code-notion-plugin")
                .unwrap()
                .is_known()
        );
        assert!(
            !Source::parse("evil/claude-code-notion-plugin")
                .unwrap()
                .is_known()
        );
    }

    #[test]
    fn finds_skills_in_a_repository() {
        let paths: Vec<String> = [
            "README.md",
            "plugins/x/skills/one/SKILL.md",
            "skills/one/SKILL.md",
            "skills/one/reference/a.md",
            "skills/one/scripts/run.sh",
            "skills/one/evals/e.md",
            "skills/Two Words/SKILL.md",
            ".claude/skills/hidden/SKILL.md",
        ]
        .map(str::to_owned)
        .to_vec();
        let found = packs(&paths, "", "repo");
        assert_eq!(found.keys().collect::<Vec<_>>(), ["one", "two-words"]);
        assert_eq!(found["one"].dir, "skills/one");
        assert_eq!(found["one"].files, ["SKILL.md", "reference/a.md"]);
        let found = packs(&paths, "plugins", "repo");
        assert_eq!(found["one"].dir, "plugins/x/skills/one");
        let root = packs(&["SKILL.md".into(), "x.md".into()], "", "repo");
        assert_eq!(root["repo"].files, ["SKILL.md", "x.md"]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn updates_but_never_over_the_persons_edits() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path().join("gw"));
        let theirs = dir.path().join("repo/skills/one");
        fs::create_dir_all(theirs.join("more")).unwrap();
        fs::write(theirs.join("SKILL.md"), "v1").unwrap();
        fs::write(theirs.join("more/a.md"), "a1").unwrap();
        fs::write(theirs.join("run.sh"), "boo").unwrap();
        let source = Source::parse(dir.path().join("repo").to_str().unwrap()).unwrap();
        let get = async || {
            let found = source.skills().await.unwrap();
            install(&home, &source, &found["one"], "app/one", false)
                .await
                .unwrap()
        };
        assert_eq!(get().await, Done::New);
        assert_eq!(get().await, Done::Same);
        let skill = skills::find(&home, "app/one").unwrap();
        assert_eq!(skill.files(), ["more/a.md"]);
        assert!(!home.skills().join("app/one/run.sh").exists());

        fs::write(theirs.join("SKILL.md"), "v2").unwrap();
        assert_eq!(get().await, Done::Updated);
        assert_eq!(skill.body().unwrap(), "v2");

        fs::write(theirs.join("more/a.md"), "a2").unwrap();
        assert_eq!(get().await, Done::Updated);
        let extra = skill.folder().unwrap().join("more/a.md");
        assert_eq!(origin(skill.folder()).unwrap().files["more/a.md"].len(), 64);
        fs::write(&extra, "local").unwrap();
        assert_eq!(get().await, Done::Edited);
        fs::write(extra, "a2").unwrap();
        fs::write(&skill.path, "mine").unwrap();
        fs::write(theirs.join("SKILL.md"), "v3").unwrap();
        assert_eq!(get().await, Done::Edited);
        assert_eq!(skill.body().unwrap(), "mine");

        remove(&home, "app/one").unwrap();
        assert!(skills::all(&home).is_empty() && !home.skills().join("app").exists());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn inspects_and_installs_codex_and_claude_plugin_bundles() {
        // 1. Codex plugin layout: `.codex-plugin/plugin.json` + `.mcp.json` + `skills/`
        let dir = tempfile::tempdir().unwrap();
        let codex_root = dir.path().join("my-codex-plugin");
        fs::create_dir_all(codex_root.join(".codex-plugin")).unwrap();
        fs::create_dir_all(codex_root.join("skills/triage")).unwrap();
        fs::write(
            codex_root.join(".codex-plugin/plugin.json"),
            r#"{
                "name": "acme-codex",
                "description": "Acme workflow bundle"
            }"#,
        )
        .unwrap();
        fs::write(
            codex_root.join(".mcp.json"),
            r#"{
                "mcpServers": {
                    "acme-remote": { "url": "https://mcp.acme.example/mcp" },
                    "acme-local": { "command": "npx", "args": ["-y", "@acme/mcp@1.0.0"] }
                }
            }"#,
        )
        .unwrap();
        fs::write(
            codex_root.join("skills/triage/SKILL.md"),
            "---\ndescription: Triage issues.\n---\nCheck open issues.\n",
        )
        .unwrap();

        let bundle = inspect_plugin(codex_root.to_str().unwrap()).await.unwrap();
        assert_eq!(bundle.name, "acme-codex");
        assert_eq!(bundle.description, "Acme workflow bundle");
        assert_eq!(bundle.skills, vec!["triage"]);
        assert_eq!(bundle.servers.len(), 2);
        assert_eq!(bundle.servers[0].name, "acme-remote");
        assert_eq!(
            bundle.servers[0].url.as_deref(),
            Some("https://mcp.acme.example/mcp")
        );
        assert_eq!(bundle.servers[1].name, "acme-local");
        assert_eq!(bundle.servers[1].command.as_deref(), Some("npx"));
        assert_eq!(bundle.servers[1].args, vec!["-y", "@acme/mcp@1.0.0"]);

        // Install skills under an app namespace and verify.
        let home = GwHome::at(dir.path().join("gw"));
        let installed = install_plugin_skills(&home, codex_root.to_str().unwrap(), Some("acme"))
            .await
            .unwrap();
        assert_eq!(installed, vec!["acme/triage"]);
        assert!(skills::find(&home, "acme/triage").is_some());

        // 2. Claude plugin layout: `.claude-plugin/plugin.json` with inline `mcpServers`
        let claude_root = dir.path().join("my-claude-plugin");
        fs::create_dir_all(claude_root.join(".claude-plugin")).unwrap();
        fs::create_dir_all(claude_root.join("skills/meeting-prep")).unwrap();
        fs::write(
            claude_root.join(".claude-plugin/plugin.json"),
            r#"{
                "name": "notion-plugin",
                "description": "Notion Claude plugin",
                "mcpServers": {
                    "notion": { "url": "https://mcp.notion.com/mcp" }
                }
            }"#,
        )
        .unwrap();
        fs::write(
            claude_root.join("skills/meeting-prep/SKILL.md"),
            "---\ndescription: Prep meetings.\n---\nGather notes.\n",
        )
        .unwrap();

        let bundle = inspect_plugin(claude_root.to_str().unwrap()).await.unwrap();
        assert_eq!(bundle.name, "notion-plugin");
        assert_eq!(bundle.description, "Notion Claude plugin");
        assert_eq!(bundle.skills, vec!["meeting-prep"]);
        assert_eq!(bundle.servers.len(), 1);
        assert_eq!(bundle.servers[0].name, "notion");
        assert_eq!(
            bundle.servers[0].url.as_deref(),
            Some("https://mcp.notion.com/mcp")
        );

        // Install as general skill (app = None).
        let general = install_plugin_skills(&home, claude_root.to_str().unwrap(), None)
            .await
            .unwrap();
        assert_eq!(general, vec!["meeting-prep"]);
        assert!(skills::find(&home, "meeting-prep").is_some());
    }
}
