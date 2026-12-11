//! One-time move from the encrypted `vault.gw` of earlier versions to the plain
//! `secrets.json`. Delete this file (and the `age` and keyring dependencies) once no
//! old vaults are left.
//!
//! The old vault's key is read from where it was cached (macOS Keychain, the Linux
//! keyring, or `~/.config/gw/*.key`). Without it, the recovery code is asked for once,
//! in a terminal; leaving it empty starts with no secrets. Either way the old file is
//! kept as `backups/old-encrypted-vault.gw`.

use std::fs;
use std::io::IsTerminal;
use std::path::PathBuf;

use age::secrecy::{ExposeSecret, SecretString};
use age::{pq, scrypt};
use anyhow::{Context, Result, anyhow, bail, ensure};
use zeroize::Zeroizing;

use crate::home::GwHome;
use crate::vault::{self, VaultData};

const MAGIC: &[u8] = b"GWVAULT1\n";

pub fn migrate(home: &GwHome) -> Result<()> {
    let _lock = vault::lock(home)?;
    if home.vault().exists() {
        return Ok(()); // another gw got here first
    }
    let bytes = fs::read(home.legacy_vault()).context("reading the old vault")?;
    let (key_section, body) = split(&bytes)?;

    let cached = cached_key(home)
        .ok()
        .flatten()
        .and_then(|k| parse_identity(&k).ok());
    let data = match cached.and_then(|id| decrypt_body(&id, body).ok()) {
        Some(data) => data,
        None => match ask_code()? {
            Some(code) => {
                let identity = decrypt_key(key_section, &code)?;
                decrypt_body(&identity, body).context("the old vault is unreadable")?
            }
            None => {
                eprintln!("gw: starting with no secrets; sign in to your apps again.");
                VaultData::default()
            }
        },
    };

    vault::write_data(&home.vault(), &data)?;
    fs::rename(
        home.legacy_vault(),
        home.backups().join("old-encrypted-vault.gw"),
    )?;
    for entry in fs::read_dir(home.backups())?.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("vault-") && name.ends_with(".gw") {
            let _ = fs::remove_file(entry.path());
        }
    }
    let _ = fs::remove_file(file_key_path(home));
    eprintln!(
        "gw: moved your secrets to {} (plain text, only you can read it). No more recovery code.",
        home.vault().display()
    );
    Ok(())
}

/// `None` when the person left it empty, to start over.
fn ask_code() -> Result<Option<SecretString>> {
    if let Ok(p) = std::env::var("GW_PASSPHRASE")
        && !p.is_empty()
    {
        return Ok(Some(SecretString::from(p)));
    }
    if !(std::io::stdin().is_terminal() && std::io::stderr().is_terminal()) {
        bail!(
            "gw is changing how it stores secrets and needs you once: run `gw status` in a terminal"
        );
    }
    eprintln!(
        "gw no longer encrypts your secrets, so you will never type a code again.\n\
         To move your sign-ins over, enter your old recovery code (or passphrase) one last time.\n\
         Leave it empty to start fresh and sign in to your apps again."
    );
    let typed = rpassword::prompt_password("Old recovery code: ")?;
    let typed = typed.trim();
    Ok((!typed.is_empty()).then(|| SecretString::from(typed.to_owned())))
}

fn split(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    let rest = bytes
        .strip_prefix(MAGIC)
        .context("the old vault is not a gw vault file")?;
    ensure!(rest.len() >= 4, "the old vault is truncated");
    let len = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
    let rest = &rest[4..];
    ensure!(rest.len() > len, "the old vault is truncated");
    Ok(rest.split_at(len))
}

fn decrypt_key(key_section: &[u8], code: &SecretString) -> Result<pq::Identity> {
    let identity = scrypt::Identity::new(normalize(code));
    let key = Zeroizing::new(
        age::decrypt(&identity, key_section)
            .map_err(|_| anyhow!("wrong recovery code or passphrase"))?,
    );
    let key = std::str::from_utf8(&key).context("the old vault key is corrupt")?;
    parse_identity(&SecretString::from(key.to_owned()))
}

fn parse_identity(key: &SecretString) -> Result<pq::Identity> {
    key.expose_secret()
        .trim()
        .parse()
        .map_err(|e| anyhow!("invalid vault key: {e}"))
}

fn decrypt_body(identity: &pq::Identity, body: &[u8]) -> Result<VaultData> {
    let json = Zeroizing::new(age::decrypt(identity, body)?);
    let mut data: VaultData = serde_json::from_slice(&json).context("old vault is corrupt")?;
    data.version = VaultData::default().version;
    Ok(data)
}

/// Recovery codes as typed: any case, any separators, O for 0, I or L for 1.
fn normalize(typed: &SecretString) -> SecretString {
    const ALPHABET: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let clean: String = typed
        .expose_secret()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    match clean.strip_prefix("GW") {
        Some(s) if s.len() == 32 && s.bytes().all(|b| ALPHABET.contains(&b)) => {
            let groups: Vec<&str> = (0..8).map(|i| &s[i * 4..i * 4 + 4]).collect();
            SecretString::from(format!("GW-{}", groups.join("-")))
        }
        _ => typed.clone(),
    }
}

fn account(home: &GwHome) -> String {
    let path = fs::canonicalize(home.root()).unwrap_or_else(|_| home.root().to_path_buf());
    format!("vault-key:{}", path.display())
}

fn file_key_path(home: &GwHome) -> PathBuf {
    let base = match std::env::var_os("XDG_CONFIG_HOME") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => dirs::home_dir().unwrap_or_default().join(".config"),
    };
    let name: String = account(home)
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    base.join("gw").join(format!("{name}.key"))
}

fn cached_key(home: &GwHome) -> Result<Option<SecretString>> {
    match std::env::var("GW_KEYSTORE").as_deref() {
        Ok("none") => return Ok(None),
        Ok("file") => return file_key(home),
        _ => {}
    }
    if let Some(key) = os_key(home)? {
        return Ok(Some(key));
    }
    file_key(home)
}

fn file_key(home: &GwHome) -> Result<Option<SecretString>> {
    match fs::read_to_string(file_key_path(home)) {
        Ok(key) => Ok(Some(SecretString::from(key))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn os_key(home: &GwHome) -> Result<Option<SecretString>> {
    #[cfg(target_os = "macos")]
    let store: std::sync::Arc<keyring_core::CredentialStore> =
        apple_native_keyring_store::keychain::Store::new()?;
    #[cfg(not(target_os = "macos"))]
    let store: std::sync::Arc<keyring_core::CredentialStore> =
        zbus_secret_service_keyring_store::Store::new()?;
    let entry = keyring_core::Entry::new_in_store(&store, "gw", &account(home))?;
    match entry.get_password() {
        Ok(p) => Ok(Some(SecretString::from(p))),
        Err(keyring_core::Error::NoEntry) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_codes_survive_sloppy_typing() {
        let code = "GW-0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ";
        let norm = |s: &str| {
            normalize(&SecretString::from(s.to_owned()))
                .expose_secret()
                .to_owned()
        };
        let sloppy = code.to_lowercase().replace('-', " ").replace('0', "o");
        assert_eq!(norm(&format!("  {sloppy} \n")), code);
        assert_eq!(norm("correct horse battery"), "correct horse battery");
    }

    /// An old vault, made the way older gw did, moves over with its recovery code.
    #[test]
    fn moves_an_old_vault_over() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path().join("gw"));
        home.ensure().unwrap();
        let code = SecretString::from("GW-0123-4567-89AB-CDEF-GHJK-MNPQ-RSTV-WXYZ".to_owned());

        let identity = pq::Identity::generate();
        let mut recipient = scrypt::Recipient::new(code.clone());
        recipient.set_work_factor(10);
        let key_section =
            age::encrypt(&recipient, identity.to_string().expose_secret().as_bytes()).unwrap();
        let json = br#"{"version":1,"secrets":{"k":"v"},"recovery_saved":true}"#;
        let body = age::encrypt(&identity.to_public(), json).unwrap();
        let mut file = MAGIC.to_vec();
        file.extend_from_slice(&(key_section.len() as u32).to_be_bytes());
        file.extend_from_slice(&key_section);
        file.extend_from_slice(&body);
        fs::write(home.legacy_vault(), file).unwrap();

        // SAFETY: this is the only test in the crate that sets these variables.
        unsafe {
            std::env::set_var("GW_KEYSTORE", "none");
            std::env::set_var(
                "GW_PASSPHRASE",
                "gw 0123 4567 89ab cdef ghjk mnpq rstv wxyz",
            );
        }
        let v = vault::Vault::open(&home).unwrap();
        assert_eq!(v.data.secrets["k"], "v");
        assert!(!home.legacy_vault().exists());
        assert!(home.backups().join("old-encrypted-vault.gw").exists());
        // Plain now.
        assert!(
            fs::read_to_string(home.vault())
                .unwrap()
                .contains("\"k\": \"v\"")
        );
    }
}
