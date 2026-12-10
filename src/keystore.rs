//! Where the operating system keeps the vault's key, so nothing has to be typed.
//!
//! macOS: Keychain. Linux: Secret Service (GNOME Keyring, KWallet). Where there is none
//! (a server, a container): a file only this user can read, outside `~/.gw` so copying
//! that folder doesn't copy the key along.
//!
//! `GW_KEYSTORE=file` forces the file; `none` turns this off (tests use that).

use std::fs;
use std::path::PathBuf;

use age::secrecy::{ExposeSecret, SecretString};
use anyhow::{Context, Result};

use crate::vault::atomic_write;

pub trait KeyStore {
    fn get(&self, account: &str) -> Result<Option<SecretString>>;
    fn set(&self, account: &str, key: &SecretString) -> Result<()>;
    /// Returns whether an entry was removed.
    fn delete(&self, account: &str) -> Result<bool>;
    fn name(&self) -> String;
}

const SERVICE: &str = "gw";

/// Pick the key store for this machine and environment.
pub fn default_store() -> Result<Box<dyn KeyStore>> {
    match std::env::var("GW_KEYSTORE").as_deref() {
        Ok("none") => return Ok(Box::new(NoKeyStore)),
        Ok("file") => return Ok(Box::new(FileKeyStore::new()?)),
        _ => {}
    }
    platform_store()
}

#[cfg(target_os = "macos")]
fn platform_store() -> Result<Box<dyn KeyStore>> {
    let store: std::sync::Arc<keyring_core::CredentialStore> =
        apple_native_keyring_store::keychain::Store::new()?;
    Ok(Box::new(OsKeyStore {
        store,
        name: "macOS Keychain",
    }))
}

#[cfg(not(target_os = "macos"))]
fn platform_store() -> Result<Box<dyn KeyStore>> {
    let store = zbus_secret_service_keyring_store::Store::new().map(|store| OsKeyStore {
        store,
        name: "system keyring",
    });
    if let Ok(store) = store {
        // Present but unusable (no session, no keyring set up) counts as absent.
        if store.get("probe").is_ok() {
            return Ok(Box::new(store));
        }
    }
    Ok(Box::new(FileKeyStore::new()?))
}

struct OsKeyStore {
    store: std::sync::Arc<keyring_core::CredentialStore>,
    name: &'static str,
}

impl OsKeyStore {
    fn entry(&self, account: &str) -> Result<keyring_core::Entry> {
        Ok(keyring_core::Entry::new_in_store(
            &self.store,
            SERVICE,
            account,
        )?)
    }
}

impl KeyStore for OsKeyStore {
    fn get(&self, account: &str) -> Result<Option<SecretString>> {
        match self.entry(account)?.get_password() {
            Ok(p) => Ok(Some(SecretString::from(p))),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&self, account: &str, key: &SecretString) -> Result<()> {
        Ok(self.entry(account)?.set_password(key.expose_secret())?)
    }

    fn delete(&self, account: &str) -> Result<bool> {
        match self.entry(account)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring_core::Error::NoEntry) => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn name(&self) -> String {
        self.name.into()
    }
}

struct FileKeyStore {
    dir: PathBuf,
}

impl FileKeyStore {
    fn new() -> Result<Self> {
        let base = match std::env::var_os("XDG_CONFIG_HOME") {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => dirs::home_dir().context("no home folder")?.join(".config"),
        };
        Ok(Self {
            dir: base.join("gw"),
        })
    }

    fn path(&self, account: &str) -> PathBuf {
        let name: String = account
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        self.dir.join(format!("{name}.key"))
    }
}

impl KeyStore for FileKeyStore {
    fn get(&self, account: &str) -> Result<Option<SecretString>> {
        match fs::read_to_string(self.path(account)) {
            Ok(key) => Ok(Some(SecretString::from(key))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn set(&self, account: &str, key: &SecretString) -> Result<()> {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)?;
        atomic_write(&self.path(account), key.expose_secret().as_bytes())
    }

    fn delete(&self, account: &str) -> Result<bool> {
        match fs::remove_file(self.path(account)) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn name(&self) -> String {
        format!("a file in {}", self.dir.display())
    }
}

/// No caching: every unlock asks.
pub struct NoKeyStore;

impl KeyStore for NoKeyStore {
    fn get(&self, _: &str) -> Result<Option<SecretString>> {
        Ok(None)
    }
    fn set(&self, _: &str, _: &SecretString) -> Result<()> {
        Ok(())
    }
    fn delete(&self, _: &str) -> Result<bool> {
        Ok(false)
    }
    fn name(&self) -> String {
        "nowhere".into()
    }
}
