//! Where gw keeps secrets: one plain JSON file, `~/.gw/secrets.json`, that only this
//! user can read (mode 600, in a 700 folder). The same approach as `~/.aws/credentials`,
//! `gh` and most CLIs: nothing to type, nothing to lose.
//!
//! Every write is an atomic rename under a lock, after keeping a copy of the previous
//! version in `backups/`. A vault left by older, encrypted versions of gw is moved over
//! once by [`crate::legacy`].

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::home::GwHome;

const FORMAT_VERSION: u32 = 2;
pub const BACKUPS_KEPT: usize = 5;

/// Everything gw keeps secret.
#[derive(Serialize, Deserialize)]
pub struct VaultData {
    pub version: u32,
    /// Named secrets (API keys, tokens), referenced from config as `secret:<name>`.
    #[serde(default)]
    pub secrets: BTreeMap<String, String>,
    /// Token/credential files written by downstream servers:
    /// server instance id -> path relative to that server's HOME -> contents.
    #[serde(default)]
    pub files: BTreeMap<String, BTreeMap<String, Blob>>,
    /// Browser sign-ins: server -> [`crate::login::Login`] as JSON.
    #[serde(default)]
    pub logins: BTreeMap<String, String>,
    /// What the person approved each server to be. See [`crate::trust`].
    #[serde(default)]
    pub approved: BTreeMap<String, String>,
}

impl Default for VaultData {
    fn default() -> Self {
        Self {
            version: FORMAT_VERSION,
            secrets: BTreeMap::new(),
            files: BTreeMap::new(),
            logins: BTreeMap::new(),
            approved: BTreeMap::new(),
        }
    }
}

impl Drop for VaultData {
    fn drop(&mut self) {
        for v in self.secrets.values_mut().chain(self.logins.values_mut()) {
            v.zeroize();
        }
        for files in self.files.values_mut() {
            for blob in files.values_mut() {
                blob.0.zeroize();
            }
        }
    }
}

/// Raw bytes, stored as base64 in the JSON.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Blob(pub Vec<u8>);

impl Serialize for Blob {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use base64::Engine;
        s.serialize_str(&base64::engine::general_purpose::STANDARD.encode(&self.0))
    }
}

impl<'de> Deserialize<'de> for Blob {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        use base64::Engine;
        let s = Zeroizing::new(String::deserialize(d)?);
        base64::engine::general_purpose::STANDARD
            .decode(s.as_bytes())
            .map(Blob)
            .map_err(serde::de::Error::custom)
    }
}

pub struct Vault {
    home: GwHome,
    pub data: VaultData,
}

impl Vault {
    /// Set up already, now or by an older gw.
    pub fn exists(home: &GwHome) -> bool {
        home.vault().exists() || home.legacy_vault().exists()
    }

    /// Create a new, empty secrets file.
    pub fn init(home: &GwHome) -> Result<Self> {
        home.ensure()?;
        let _lock = lock(home)?;
        if home.vault().exists() {
            bail!("{} already exists", home.vault().display());
        }
        let vault = Self {
            home: home.clone(),
            data: VaultData::default(),
        };
        vault.write(None)?;
        Ok(vault)
    }

    /// Read the secrets. Moves an old encrypted vault over first, once.
    pub fn open(home: &GwHome) -> Result<Self> {
        if !home.vault().exists() && home.legacy_vault().exists() {
            crate::legacy::migrate(home)?;
        }
        let bytes = read(home)?;
        Ok(Self {
            home: home.clone(),
            data: parse(&bytes)?,
        })
    }

    /// Change the secrets: lock, reload the latest copy from disk, apply `f`, save.
    ///
    /// Reloading under the lock means two gw processes never overwrite each other's
    /// changes (for example a token refresh racing a `gw secret set`).
    pub fn modify<R>(&mut self, f: impl FnOnce(&mut VaultData) -> Result<R>) -> Result<R> {
        let _lock = lock(&self.home)?;
        let previous = Zeroizing::new(read(&self.home)?);
        self.data = parse(&previous)?;
        let out = f(&mut self.data)?;
        self.write(Some(&previous))?;
        Ok(out)
    }

    /// Back up `previous` (if any), then atomically replace the file.
    fn write(&self, previous: Option<&[u8]>) -> Result<()> {
        if let Some(prev) = previous {
            backup(&self.home, prev)?;
        }
        write_data(&self.home.vault(), &self.data)
    }
}

/// Write `data` as an owner-only JSON file.
pub fn write_data(path: &Path, data: &VaultData) -> Result<()> {
    let json = Zeroizing::new(serde_json::to_vec_pretty(data)?);
    atomic_write(path, &json)
}

pub fn lock(home: &GwHome) -> Result<File> {
    home.ensure()?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(home.vault_lock())
        .context("opening the secrets lock")?;
    file.lock().context("locking the secrets file")?;
    Ok(file) // unlocked when dropped
}

fn read(home: &GwHome) -> Result<Vec<u8>> {
    let path = home.vault();
    let bytes = fs::read(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => anyhow!("gw isn't set up yet; run `gw setup`"),
        _ => anyhow!(e).context(format!("reading {}", path.display())),
    })?;
    // Copied in or loosened by hand: make it private again.
    if let Ok(meta) = fs::metadata(&path)
        && meta.permissions().mode() & 0o077 != 0
    {
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(bytes)
}

/// Check that `bytes` are a secrets file this gw can read.
pub fn check_format(bytes: &[u8]) -> Result<()> {
    parse(bytes).map(|_| ())
}

fn parse(bytes: &[u8]) -> Result<VaultData> {
    let data: VaultData =
        serde_json::from_slice(bytes).context("the secrets file is not valid JSON")?;
    ensure!(
        data.version <= FORMAT_VERSION,
        "the secrets file (v{}) is newer than this gw supports (v{FORMAT_VERSION}); update gw",
        data.version
    );
    Ok(data)
}

/// Replace `path` atomically with an owner-only file.
pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let dir = path.parent().context("path has no parent folder")?;
    let name = path.file_name().context("path has no file name")?;
    let tmp = dir.join(format!(
        ".{}.tmp-{}",
        name.to_string_lossy(),
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);
    let result = (|| {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)?;
        File::open(dir)?.sync_all()
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.with_context(|| format!("writing {}", path.display()))
}

fn backup(home: &GwHome, bytes: &[u8]) -> Result<()> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    // Zero-padded so name order is time order.
    let path = home.backups().join(format!("secrets-{nanos:024}.json"));
    atomic_write(&path, bytes)?;
    remove_backups(home, BACKUPS_KEPT)
}

/// Delete all but the newest `keep` backups.
fn remove_backups(home: &GwHome, keep: usize) -> Result<()> {
    let mut names = list_backups(home)?;
    names.sort();
    let excess = names.len().saturating_sub(keep);
    for name in &names[..excess] {
        fs::remove_file(home.backups().join(name))?;
    }
    Ok(())
}

pub fn list_backups(home: &GwHome) -> Result<Vec<String>> {
    let dir = home.backups();
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    for entry in fs::read_dir(&dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if name.starts_with("secrets-") && name.ends_with(".json") {
            out.push(name);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> (tempfile::TempDir, GwHome) {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path().join("gw"));
        (dir, home)
    }

    #[test]
    fn round_trip() {
        let (_d, home) = home();
        let mut v = Vault::init(&home).unwrap();
        v.modify(|d| {
            d.secrets.insert("clickup".into(), "pk_123".into());
            d.files
                .entry("gmail-work".into())
                .or_default()
                .insert(".gmail-mcp/token.json".into(), Blob(b"{\"t\":1}".to_vec()));
            Ok(())
        })
        .unwrap();

        let v = Vault::open(&home).unwrap();
        assert_eq!(v.data.secrets["clickup"], "pk_123");
        assert_eq!(
            v.data.files["gmail-work"][".gmail-mcp/token.json"],
            Blob(b"{\"t\":1}".to_vec())
        );
    }

    #[test]
    fn init_refuses_to_overwrite() {
        let (_d, home) = home();
        Vault::init(&home).unwrap();
        assert!(Vault::init(&home).is_err());
    }

    #[test]
    fn modify_reloads_so_concurrent_changes_are_kept() {
        let (_d, home) = home();
        let mut a = Vault::init(&home).unwrap();
        let mut b = Vault::open(&home).unwrap();
        a.modify(|d| Ok(d.secrets.insert("one".into(), "1".into())))
            .unwrap();
        b.modify(|d| Ok(d.secrets.insert("two".into(), "2".into())))
            .unwrap();
        let v = Vault::open(&home).unwrap();
        assert_eq!(v.data.secrets.len(), 2);
    }

    #[test]
    fn backups_are_capped() {
        let (_d, home) = home();
        let mut v = Vault::init(&home).unwrap();
        for i in 0..BACKUPS_KEPT + 3 {
            v.modify(|d| Ok(d.secrets.insert(format!("s{i}"), "x".into())))
                .unwrap();
        }
        assert_eq!(list_backups(&home).unwrap().len(), BACKUPS_KEPT);
    }

    #[test]
    fn rejects_garbage_and_newer_versions() {
        let (_d, home) = home();
        Vault::init(&home).unwrap();
        fs::write(home.vault(), b"hello").unwrap();
        let err = Vault::open(&home).err().unwrap();
        assert!(err.to_string().contains("not valid JSON"), "{err}");
        fs::write(home.vault(), br#"{"version": 99}"#).unwrap();
        let err = Vault::open(&home).err().unwrap();
        assert!(err.to_string().contains("update gw"), "{err}");
    }

    #[test]
    fn file_is_owner_only_even_if_loosened() {
        let (_d, home) = home();
        Vault::init(&home).unwrap();
        let mode = |p: &Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&home.vault()), 0o600);
        assert_eq!(mode(home.root()), 0o700);
        fs::set_permissions(home.vault(), fs::Permissions::from_mode(0o644)).unwrap();
        Vault::open(&home).unwrap();
        assert_eq!(mode(&home.vault()), 0o600);
    }
}
