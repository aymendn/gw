//! A private HOME folder for one running server.
//!
//! Servers insist on keeping tokens in files and refreshing them in place. So each gets
//! its own empty HOME: token files are restored from the vault before it starts, saved
//! back when they change, and the folder is deleted when it stops. Two Gmail accounts
//! are just two servers that can't see each other's files.
//!
//! The token files are plain text on disk while the server runs.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::config::{Config, Server, resolve, safe_relative, valid_id};
use crate::home::GwHome;
use crate::vault::{Blob, Vault};
use crate::{keystore, passphrase};

const MAX_FILE: u64 = 256 * 1024;
const MAX_FILES: usize = 200;
const SKIP_DIRS: &[&str] = &[
    ".npm",
    ".cache",
    ".git",
    "node_modules",
    "__pycache__",
    "Caches",
    "Logs",
    "logs",
];

/// Everything needed to launch a server.
pub struct Launch {
    pub sandbox: Option<Sandbox>,
    pub env: Vec<(String, String)>,
    pub bearer: Option<String>,
    pub headers: Vec<(String, String)>,
}

pub struct Sandbox {
    home: GwHome,
    id: String,
    dir: PathBuf,
    /// Written from config on every start, so never saved back.
    seeded: BTreeSet<String>,
    /// What the vault holds for this server.
    saved: BTreeMap<String, Blob>,
    /// Held while the server runs, so the service and `gw auth` can't run it at once.
    _lock: File,
}

/// `None` when there is no vault yet (fine for servers that need no secrets).
fn open_vault(home: &GwHome) -> Result<Option<Vault>> {
    if !Vault::exists(home) {
        return Ok(None);
    }
    let keys = keystore::default_store()?;
    Vault::open(home, keys.as_ref(), passphrase::without_prompt).map(Some)
}

/// Unlock secrets and prepare the HOME folder. Blocking.
pub fn prepare(home: &GwHome, config: &Config, id: &str, server: &Server) -> Result<Launch> {
    home.ensure()?;
    // Take the lock before reading the vault, so the files read are the latest.
    let lock = match server.url {
        Some(_) => None,
        None => Some(lock(home, id)?),
    };
    let mut vault = open_vault(home)?;
    if vault.is_none() && server.needs_secrets() {
        bail!("{id} needs secrets but there is no vault yet (run `gw vault init`)");
    }
    let empty = BTreeMap::new();
    let secrets = vault.as_ref().map_or(&empty, |v| &v.data.secrets);

    let mut launch = Launch {
        sandbox: None,
        env: Vec::new(),
        bearer: server
            .bearer
            .as_deref()
            .map(|b| resolve(b, secrets))
            .transpose()?,
        headers: resolve_all(&server.headers, secrets)?,
    };
    let Some(lock) = lock else {
        return Ok(launch);
    };
    let env = resolve_all(&server.env, secrets)?;
    let seeds = resolve_all(&server.files, secrets)?;

    let mut sandbox = Sandbox {
        home: home.clone(),
        id: id.to_owned(),
        dir: home.run().join(id),
        seeded: server.files.keys().cloned().collect(),
        saved: stored_files(vault.as_ref(), id),
        _lock: lock,
    };
    // Left over from a crash: it may hold a token refreshed after the last save.
    if sandbox.dir.exists() {
        sandbox
            .save()
            .context("recovering files from a previous run")?;
        sandbox.wipe()?;
        vault = open_vault(home)?;
        sandbox.saved = stored_files(vault.as_ref(), id);
    }
    make_dir(&sandbox.dir.join("tmp"))?;
    for (path, blob) in &sandbox.saved {
        write_private(&sandbox.dir, path, &blob.0)?;
    }
    for (path, value) in &seeds {
        write_private(&sandbox.dir, path, value.as_bytes())?;
    }
    launch.env = base_env(config, &sandbox.dir);
    launch.env.extend(env);
    launch.sandbox = Some(sandbox);
    Ok(launch)
}

/// Save and delete folders left by a crash. Best effort: a locked vault keeps them.
pub fn recover_all(home: &GwHome, config: &Config) {
    for entry in fs::read_dir(home.run()).into_iter().flatten().flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !valid_id(&id) || !entry.path().is_dir() {
            continue;
        }
        let result = (|| {
            let lock = try_lock(home, &id)?.context("in use")?;
            let vault = open_vault(home)?;
            let mut sandbox = Sandbox {
                home: home.clone(),
                id: id.clone(),
                dir: entry.path(),
                seeded: config
                    .servers
                    .get(&id)
                    .map(|s| s.files.keys().cloned().collect())
                    .unwrap_or_default(),
                saved: stored_files(vault.as_ref(), &id),
                _lock: lock,
            };
            sandbox.save()?;
            sandbox.wipe()
        })();
        if let Err(e) = result {
            eprintln!("gw: could not clean up after {id}: {e:#}");
        }
    }
}

impl Sandbox {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Save new or changed token files to the vault. Never deletes from the vault, so a
    /// half-empty folder can't lose a login. Blocking.
    pub fn save(&mut self) -> Result<()> {
        let mut found = BTreeMap::new();
        collect(&self.dir, &self.dir, &mut found)?;
        found
            .retain(|path, blob| !self.seeded.contains(path) && self.saved.get(path) != Some(blob));
        if found.is_empty() {
            return Ok(());
        }
        let Some(mut vault) = open_vault(&self.home)? else {
            bail!(
                "{} wrote files that can't be kept without a vault (run `gw vault init`)",
                self.id
            );
        };
        vault.modify(|data| {
            let files = data.files.entry(self.id.clone()).or_default();
            files.extend(found.iter().map(|(k, v)| (k.clone(), v.clone())));
            Ok(())
        })?;
        self.saved.extend(found);
        Ok(())
    }

    pub fn wipe(&self) -> Result<()> {
        match fs::remove_dir_all(&self.dir) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(e).with_context(|| format!("deleting {}", self.dir.display()))
            }
            _ => Ok(()),
        }
    }

    /// Save, then delete the folder. If saving fails the folder is kept for recovery.
    pub fn finish(&mut self) -> Result<()> {
        self.save()?;
        self.wipe()
    }
}

fn stored_files(vault: Option<&Vault>, id: &str) -> BTreeMap<String, Blob> {
    vault
        .and_then(|v| v.data.files.get(id).cloned())
        .unwrap_or_default()
}

fn resolve_all(
    map: &BTreeMap<String, String>,
    secrets: &BTreeMap<String, String>,
) -> Result<Vec<(String, String)>> {
    map.iter()
        .map(|(k, v)| Ok((k.clone(), resolve(v, secrets)?)))
        .collect()
}

fn try_lock(home: &GwHome, id: &str) -> Result<Option<File>> {
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(home.run().join(format!("{id}.lock")))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

fn lock(home: &GwHome, id: &str) -> Result<File> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Some(file) = try_lock(home, id)? {
            return Ok(file);
        }
        if Instant::now() > deadline {
            bail!("{id} is already running in another gw process (try `gw stop {id}`)");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn make_dir(dir: &Path) -> Result<()> {
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("creating {}", dir.display()))
}

fn write_private(root: &Path, rel: &str, bytes: &[u8]) -> Result<()> {
    if !safe_relative(Path::new(rel)) {
        bail!("unsafe file path {rel:?}");
    }
    let path = root.join(rel);
    make_dir(path.parent().unwrap_or(root))?;
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&path)
        .and_then(|mut f| f.write_all(bytes))
        .with_context(|| format!("writing {}", path.display()))
}

/// Small regular files, skipping caches, logs and symlinks.
fn collect(root: &Path, dir: &Path, out: &mut BTreeMap<String, Blob>) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    for entry in entries {
        let entry = entry?;
        let (path, name) = (entry.path(), entry.file_name());
        let kind = entry.file_type()?;
        if kind.is_dir() {
            let skip = SKIP_DIRS.iter().any(|s| name == *s) || (dir == root && name == "tmp");
            if !skip {
                collect(root, &path, out)?;
            }
        } else if kind.is_file() && !name.to_string_lossy().ends_with(".log") {
            let Some(rel) = path.strip_prefix(root).ok().and_then(Path::to_str) else {
                continue;
            };
            // The server may delete a file while we look.
            let Ok(meta) = entry.metadata() else { continue };
            if meta.len() > MAX_FILE || out.len() >= MAX_FILES {
                eprintln!("gw: not saving {rel} (too large or too many files)");
                continue;
            }
            if let Ok(bytes) = fs::read(&path) {
                out.insert(rel.to_owned(), Blob(bytes));
            }
        }
    }
    Ok(())
}

/// Folders searched for server commands. Clients started from the Dock pass on a bare
/// PATH, so the usual install locations are added.
pub fn search_path(config: &Config) -> Vec<PathBuf> {
    let inherited = std::env::var_os("PATH").unwrap_or_default();
    let user = dirs::home_dir().unwrap_or_default();
    let mut out: Vec<PathBuf> = Vec::new();
    let all = config
        .path
        .iter()
        .map(PathBuf::from)
        .chain(std::env::split_paths(&inherited))
        .chain(
            [
                ".local/share/fnm/aliases/default/bin",
                ".volta/bin",
                ".local/bin",
                ".cargo/bin",
            ]
            .map(|p| user.join(p)),
        )
        .chain(
            [
                "/opt/homebrew/bin",
                "/usr/local/bin",
                "/usr/bin",
                "/bin",
                "/usr/sbin",
                "/sbin",
            ]
            .map(PathBuf::from),
        );
    for dir in all {
        if !dir.as_os_str().is_empty() && !out.contains(&dir) {
            out.push(dir);
        }
    }
    out
}

pub fn find_command(config: &Config, command: &str) -> Result<PathBuf> {
    if command.contains('/') {
        return Ok(PathBuf::from(command));
    }
    search_path(config)
        .into_iter()
        .map(|d| d.join(command))
        .find(|p| p.is_file())
        .with_context(|| {
            format!("command {command:?} not found; install it or set `path` in config.toml")
        })
}

/// Servers get only this, not the caller's whole environment (which holds other keys).
fn base_env(config: &Config, dir: &Path) -> Vec<(String, String)> {
    let s = |p: PathBuf| p.to_string_lossy().into_owned();
    let user = dirs::home_dir().unwrap_or_default();
    let path = std::env::join_paths(search_path(config)).unwrap_or_default();
    let mut env = vec![
        ("HOME".into(), s(dir.to_owned())),
        ("TMPDIR".into(), s(dir.join("tmp"))),
        ("PATH".into(), path.to_string_lossy().into_owned()),
        // The person's own download caches, or every start would fetch the server again.
        ("npm_config_cache".into(), s(user.join(".npm"))),
        ("npm_config_update_notifier".into(), "false".into()),
        ("UV_CACHE_DIR".into(), s(user.join(".cache/uv"))),
        (
            "UV_PYTHON_INSTALL_DIR".into(),
            s(user.join(".local/share/uv/python")),
        ),
        ("UV_TOOL_DIR".into(), s(user.join(".local/share/uv/tools"))),
    ];
    for key in [
        "USER",
        "LOGNAME",
        "LANG",
        "LC_ALL",
        "SHELL",
        "TZ",
        "__CF_USER_TEXT_ENCODING",
    ] {
        if let Ok(value) = std::env::var(key) {
            env.push((key.into(), value));
        }
    }
    env
}
