//! The encrypted vault: one file holding every secret and every server token file.
//!
//! File layout (`vault.gw`):
//!
//! ```text
//! b"GWVAULT1\n" | key_len: u32 BE | key section | body
//! ```
//!
//! * key section: the vault key (age post-quantum hybrid, ML-KEM-768 + X25519), age-encrypted with the passphrase (scrypt).
//! * body: the JSON [`VaultData`], age-encrypted to that key.
//!
//! The passphrase only unlocks the key, so saves are fast (no scrypt) and the cached
//! key in the OS keychain is enough for the background service. Keeping both parts in
//! one file means every write is a single atomic rename and the vault is one portable
//! file. Changing the passphrase generates a new key too ([`Vault::rekey`]).

use std::collections::BTreeMap;
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use age::secrecy::{ExposeSecret, SecretString};
use age::{pq, scrypt};
use anyhow::{Context, Result, anyhow, bail, ensure};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::home::GwHome;
use crate::keystore::KeyStore;
use crate::passphrase::normalize;

const MAGIC: &[u8] = b"GWVAULT1\n";
const FORMAT_VERSION: u32 = 1;
pub const BACKUPS_KEPT: usize = 5;

/// Everything stored inside the vault.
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
    /// They confirmed having saved the recovery code (or chose a passphrase).
    #[serde(default)]
    pub recovery_saved: bool,
}

impl Default for VaultData {
    fn default() -> Self {
        Self {
            version: FORMAT_VERSION,
            secrets: BTreeMap::new(),
            files: BTreeMap::new(),
            logins: BTreeMap::new(),
            approved: BTreeMap::new(),
            recovery_saved: false,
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

/// Raw bytes, stored as base64 in the JSON body.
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

/// How the vault was unlocked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockedWith {
    CachedKey,
    Passphrase,
}

pub struct Vault {
    home: GwHome,
    identity: pq::Identity,
    key_section: Vec<u8>,
    pub data: VaultData,
    pub unlocked_with: UnlockedWith,
}

impl Vault {
    pub fn exists(home: &GwHome) -> bool {
        home.vault().exists()
    }

    /// Create a new, empty vault protected by `passphrase`, and cache its key.
    pub fn init(home: &GwHome, keys: &dyn KeyStore, passphrase: &SecretString) -> Result<Self> {
        home.ensure()?;
        let _lock = lock(home)?;
        if Self::exists(home) {
            bail!("a vault already exists at {}", home.vault().display());
        }
        let identity = pq::Identity::generate();
        let vault = Self {
            home: home.clone(),
            key_section: encrypt_key(&identity, passphrase)?,
            identity,
            data: VaultData::default(),
            unlocked_with: UnlockedWith::Passphrase,
        };
        vault.write(None)?;
        keys.set(&home.keychain_account(), &vault.identity.to_string())?;
        Ok(vault)
    }

    /// Open the vault with the cached key, or ask for the passphrase (and cache the key).
    pub fn open(
        home: &GwHome,
        keys: &dyn KeyStore,
        ask_passphrase: impl FnOnce() -> Result<SecretString>,
    ) -> Result<Self> {
        let bytes = read_vault(home)?;
        let (key_section, body) = parse(&bytes)?;
        let account = home.keychain_account();

        // A cached key that no longer matches (vault replaced or re-keyed elsewhere)
        // falls through to the passphrase.
        if let Some(cached) = keys.get(&account)?
            && let Ok(identity) = parse_identity(&cached)
            && let Ok(data) = decrypt_body(&identity, body)
        {
            return Ok(Self {
                home: home.clone(),
                identity,
                key_section: key_section.to_vec(),
                data,
                unlocked_with: UnlockedWith::CachedKey,
            });
        }

        let passphrase = ask_passphrase()?;
        let identity = decrypt_key(key_section, &passphrase)?;
        let data = decrypt_body(&identity, body).context("vault body is unreadable")?;
        keys.set(&account, &identity.to_string())?;
        Ok(Self {
            home: home.clone(),
            identity,
            key_section: key_section.to_vec(),
            data,
            unlocked_with: UnlockedWith::Passphrase,
        })
    }

    /// Change the vault: lock, reload the latest copy from disk, apply `f`, save.
    ///
    /// Reloading under the lock means two gw processes never overwrite each other's
    /// changes (for example a token refresh racing a `gw secret set`).
    pub fn modify<R>(&mut self, f: impl FnOnce(&mut VaultData) -> Result<R>) -> Result<R> {
        let _lock = lock(&self.home)?;
        let previous = read_vault(&self.home)?;
        let (key_section, body) = parse(&previous)?;
        self.data = decrypt_body(&self.identity, body)
            .context("the vault was re-keyed by another gw process; unlock it again")?;
        self.key_section = key_section.to_vec();
        let out = f(&mut self.data)?;
        self.write(Some(&previous))?;
        Ok(out)
    }

    /// New passphrase and new key. Old backups are deleted, since they are encrypted to
    /// the old key and would still open with the old passphrase.
    pub fn rekey(&mut self, keys: &dyn KeyStore, new_passphrase: &SecretString) -> Result<()> {
        let _lock = lock(&self.home)?;
        let current = read_vault(&self.home)?;
        let (_, body) = parse(&current)?;
        self.data = decrypt_body(&self.identity, body)?;
        self.data.recovery_saved = false;
        let identity = pq::Identity::generate();
        self.key_section = encrypt_key(&identity, new_passphrase)?;
        self.identity = identity;
        self.write(None)?;
        remove_backups(&self.home, 0)?;
        keys.set(&self.home.keychain_account(), &self.identity.to_string())?;
        Ok(())
    }

    /// Back up `previous` (if any), then atomically replace the vault file.
    fn write(&self, previous: Option<&[u8]>) -> Result<()> {
        if let Some(prev) = previous {
            backup(&self.home, prev)?;
        }
        let json = Zeroizing::new(serde_json::to_vec(&self.data)?);
        let body = age::encrypt(&self.identity.to_public(), &json)?;
        let len = u32::try_from(self.key_section.len()).context("key section too large")?;

        let mut out = Vec::with_capacity(MAGIC.len() + 4 + self.key_section.len() + body.len());
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&self.key_section);
        out.extend_from_slice(&body);
        atomic_write(&self.home.vault(), &out)
    }
}

/// Forget the cached key; the next unlock needs the passphrase.
pub fn forget_cached_key(home: &GwHome, keys: &dyn KeyStore) -> Result<bool> {
    keys.delete(&home.keychain_account())
}

pub fn has_cached_key(home: &GwHome, keys: &dyn KeyStore) -> Result<bool> {
    Ok(keys.get(&home.keychain_account())?.is_some())
}

fn lock(home: &GwHome) -> Result<File> {
    home.ensure()?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(home.vault_lock())
        .context("opening vault lock")?;
    file.lock().context("locking vault")?;
    Ok(file) // unlocked when dropped
}

fn read_vault(home: &GwHome) -> Result<Vec<u8>> {
    let path = home.vault();
    fs::read(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => {
            anyhow!("no vault at {} (run `gw setup`)", path.display())
        }
        _ => anyhow!(e).context(format!("reading {}", path.display())),
    })
}

/// Check that `bytes` look like a vault file, without decrypting.
pub fn check_format(bytes: &[u8]) -> Result<()> {
    parse(bytes).map(|_| ())
}

fn parse(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let rest = bytes
        .strip_prefix(MAGIC)
        .context("not a gw vault file (bad header)")?;
    ensure!(rest.len() >= 4, "vault file is truncated");
    let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
    let rest = &rest[4..];
    ensure!(rest.len() > len, "vault file is truncated");
    Ok(rest.split_at(len))
}

fn encrypt_key(identity: &pq::Identity, passphrase: &SecretString) -> Result<Vec<u8>> {
    let passphrase = normalize(passphrase);
    #[allow(unused_mut)]
    let mut recipient = scrypt::Recipient::new(passphrase);
    #[cfg(test)]
    recipient.set_work_factor(10); // keep unit tests fast
    let key = identity.to_string();
    Ok(age::encrypt(&recipient, key.expose_secret().as_bytes())?)
}

fn decrypt_key(key_section: &[u8], passphrase: &SecretString) -> Result<pq::Identity> {
    let identity = scrypt::Identity::new(normalize(passphrase));
    let key = Zeroizing::new(
        age::decrypt(&identity, key_section)
            .map_err(|_| anyhow!("wrong recovery code or passphrase"))?,
    );
    let key = std::str::from_utf8(&key).context("vault key is corrupt")?;
    parse_identity(&SecretString::from(key.to_owned()))
}

fn parse_identity(key: &SecretString) -> Result<pq::Identity> {
    key.expose_secret()
        .parse()
        .map_err(|e| anyhow!("invalid vault key: {e}"))
}

fn decrypt_body(identity: &pq::Identity, body: &[u8]) -> Result<VaultData> {
    let json = Zeroizing::new(age::decrypt(identity, body)?);
    let data: VaultData = serde_json::from_slice(&json).context("vault contents are corrupt")?;
    ensure!(
        data.version <= FORMAT_VERSION,
        "vault format v{} is newer than this gw supports (v{FORMAT_VERSION}); update gw",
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
    let path = home.backups().join(format!("vault-{nanos:024}.gw"));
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
        if name.starts_with("vault-") && name.ends_with(".gw") {
            out.push(name);
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keystore::NoKeyStore;
    use std::cell::RefCell;

    /// In-memory key store so tests can check caching without the real Keychain.
    #[derive(Default)]
    struct MemKeys(RefCell<BTreeMap<String, String>>);

    impl KeyStore for MemKeys {
        fn get(&self, a: &str) -> Result<Option<SecretString>> {
            Ok(self.0.borrow().get(a).cloned().map(SecretString::from))
        }
        fn set(&self, a: &str, k: &SecretString) -> Result<()> {
            self.0
                .borrow_mut()
                .insert(a.into(), k.expose_secret().into());
            Ok(())
        }
        fn delete(&self, a: &str) -> Result<bool> {
            Ok(self.0.borrow_mut().remove(a).is_some())
        }
        fn name(&self) -> String {
            "memory".into()
        }
    }

    fn pass(s: &str) -> SecretString {
        SecretString::from(s.to_owned())
    }

    fn home() -> (tempfile::TempDir, GwHome) {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path().join("gw"));
        (dir, home)
    }

    fn no_prompt() -> Result<SecretString> {
        panic!("should not ask for the passphrase")
    }

    #[test]
    fn round_trip_with_passphrase() {
        let (_d, home) = home();
        let mut v = Vault::init(&home, &NoKeyStore, &pass("correct horse battery")).unwrap();
        v.modify(|d| {
            d.secrets.insert("clickup".into(), "pk_123".into());
            d.files
                .entry("gmail-work".into())
                .or_default()
                .insert(".gmail-mcp/token.json".into(), Blob(b"{\"t\":1}".to_vec()));
            Ok(())
        })
        .unwrap();

        let v = Vault::open(&home, &NoKeyStore, || Ok(pass("correct horse battery"))).unwrap();
        assert_eq!(v.unlocked_with, UnlockedWith::Passphrase);
        assert_eq!(v.data.secrets["clickup"], "pk_123");
        assert_eq!(
            v.data.files["gmail-work"][".gmail-mcp/token.json"],
            Blob(b"{\"t\":1}".to_vec())
        );
    }

    #[test]
    fn wrong_passphrase_fails() {
        let (_d, home) = home();
        Vault::init(&home, &NoKeyStore, &pass("correct horse battery")).unwrap();
        let err = Vault::open(&home, &NoKeyStore, || Ok(pass("wrong wrong wrong")))
            .err()
            .unwrap();
        assert!(err.to_string().contains("wrong recovery code"), "{err}");
    }

    #[test]
    fn init_refuses_to_overwrite() {
        let (_d, home) = home();
        Vault::init(&home, &NoKeyStore, &pass("correct horse battery")).unwrap();
        assert!(Vault::init(&home, &NoKeyStore, &pass("another passphrase")).is_err());
    }

    #[test]
    fn cached_key_skips_prompt_and_stale_key_falls_back() {
        let (_d, home) = home();
        let keys = MemKeys::default();
        Vault::init(&home, &keys, &pass("correct horse battery")).unwrap();
        let v = Vault::open(&home, &keys, no_prompt).unwrap();
        assert_eq!(v.unlocked_with, UnlockedWith::CachedKey);

        // Stale cached key (e.g. vault imported from another machine): ask, then re-cache.
        keys.set(
            &home.keychain_account(),
            &pq::Identity::generate().to_string(),
        )
        .unwrap();
        let v = Vault::open(&home, &keys, || Ok(pass("correct horse battery"))).unwrap();
        assert_eq!(v.unlocked_with, UnlockedWith::Passphrase);
        let v = Vault::open(&home, &keys, no_prompt).unwrap();
        assert_eq!(v.unlocked_with, UnlockedWith::CachedKey);

        assert!(forget_cached_key(&home, &keys).unwrap());
        assert!(!has_cached_key(&home, &keys).unwrap());
    }

    #[test]
    fn modify_reloads_so_concurrent_changes_are_kept() {
        let (_d, home) = home();
        let keys = MemKeys::default();
        let mut a = Vault::init(&home, &keys, &pass("correct horse battery")).unwrap();
        let mut b = Vault::open(&home, &keys, no_prompt).unwrap();
        a.modify(|d| Ok(d.secrets.insert("one".into(), "1".into())))
            .unwrap();
        b.modify(|d| Ok(d.secrets.insert("two".into(), "2".into())))
            .unwrap();
        let v = Vault::open(&home, &keys, no_prompt).unwrap();
        assert_eq!(v.data.secrets.len(), 2);
    }

    #[test]
    fn backups_are_capped() {
        let (_d, home) = home();
        let mut v = Vault::init(&home, &NoKeyStore, &pass("correct horse battery")).unwrap();
        for i in 0..BACKUPS_KEPT + 3 {
            v.modify(|d| Ok(d.secrets.insert(format!("s{i}"), "x".into())))
                .unwrap();
        }
        assert_eq!(list_backups(&home).unwrap().len(), BACKUPS_KEPT);
    }

    #[test]
    fn rekey_changes_passphrase_and_drops_backups() {
        let (_d, home) = home();
        let keys = MemKeys::default();
        let mut v = Vault::init(&home, &keys, &pass("correct horse battery")).unwrap();
        v.modify(|d| Ok(d.secrets.insert("k".into(), "v".into())))
            .unwrap();
        assert!(!list_backups(&home).unwrap().is_empty());

        v.rekey(&keys, &pass("a brand new passphrase")).unwrap();
        assert!(list_backups(&home).unwrap().is_empty());

        assert!(Vault::open(&home, &NoKeyStore, || Ok(pass("correct horse battery"))).is_err());
        let v = Vault::open(&home, &NoKeyStore, || Ok(pass("a brand new passphrase"))).unwrap();
        assert_eq!(v.data.secrets["k"], "v");
        // The cache holds the new key.
        let v = Vault::open(&home, &keys, no_prompt).unwrap();
        assert_eq!(v.unlocked_with, UnlockedWith::CachedKey);
    }

    #[test]
    fn rejects_garbage_and_truncation() {
        let (_d, home) = home();
        Vault::init(&home, &NoKeyStore, &pass("correct horse battery")).unwrap();
        let bytes = fs::read(home.vault()).unwrap();

        fs::write(home.vault(), b"hello").unwrap();
        let err = Vault::open(&home, &NoKeyStore, no_prompt).err().unwrap();
        assert!(err.to_string().contains("bad header"), "{err}");

        fs::write(home.vault(), &bytes[..MAGIC.len() + 6]).unwrap();
        let err = Vault::open(&home, &NoKeyStore, no_prompt).err().unwrap();
        assert!(err.to_string().contains("truncated"), "{err}");
    }

    #[test]
    fn vault_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let (_d, home) = home();
        Vault::init(&home, &NoKeyStore, &pass("correct horse battery")).unwrap();
        let mode = fs::metadata(home.vault()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        let mode = fs::metadata(home.root()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
    }
}
