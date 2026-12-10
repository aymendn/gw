//! Caches the unlocked vault key so the background service can start without a prompt.
//!
//! macOS: Keychain. Set `GW_KEYSTORE=none` to disable caching (every unlock then needs
//! the passphrase), which is also what the tests use.

use age::secrecy::{ExposeSecret, SecretString};
use anyhow::Result;

pub trait KeyStore {
    fn get(&self, account: &str) -> Result<Option<SecretString>>;
    fn set(&self, account: &str, key: &SecretString) -> Result<()>;
    /// Returns whether an entry was removed.
    fn delete(&self, account: &str) -> Result<bool>;
    fn name(&self) -> &'static str;
}

const SERVICE: &str = "gw";

/// Pick the key store for this machine and environment.
pub fn default_store() -> Result<Box<dyn KeyStore>> {
    if std::env::var("GW_KEYSTORE").is_ok_and(|v| v == "none") {
        return Ok(Box::new(NoKeyStore));
    }
    platform_store()
}

#[cfg(target_os = "macos")]
fn platform_store() -> Result<Box<dyn KeyStore>> {
    let store: std::sync::Arc<keyring_core::CredentialStore> =
        apple_native_keyring_store::keychain::Store::new()?;
    Ok(Box::new(OsKeyStore { store }))
}

#[cfg(not(target_os = "macos"))]
fn platform_store() -> Result<Box<dyn KeyStore>> {
    Ok(Box::new(NoKeyStore))
}

#[cfg(target_os = "macos")]
struct OsKeyStore {
    store: std::sync::Arc<keyring_core::CredentialStore>,
}

#[cfg(target_os = "macos")]
impl OsKeyStore {
    fn entry(&self, account: &str) -> Result<keyring_core::Entry> {
        Ok(keyring_core::Entry::new_in_store(
            &self.store,
            SERVICE,
            account,
        )?)
    }
}

#[cfg(target_os = "macos")]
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

    fn name(&self) -> &'static str {
        "macOS Keychain"
    }
}

/// No caching: every unlock asks for the passphrase.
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
    fn name(&self) -> &'static str {
        "none"
    }
}
