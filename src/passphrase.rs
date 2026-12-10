//! Reading passphrases: `$GW_PASSPHRASE` for scripts, otherwise a hidden prompt.

use age::secrecy::{ExposeSecret, SecretString};
use anyhow::{Result, bail};

pub const MIN_LEN: usize = 12;

fn from_env(var: &str) -> Option<SecretString> {
    std::env::var(var)
        .ok()
        .filter(|p| !p.is_empty())
        .map(SecretString::from)
}

/// Ask for the passphrase of an existing vault.
pub fn existing() -> Result<SecretString> {
    if let Some(p) = from_env("GW_PASSPHRASE") {
        return Ok(p);
    }
    Ok(SecretString::from(rpassword::prompt_password(
        "Vault passphrase: ",
    )?))
}

/// For the background service, which has nowhere to prompt.
pub fn without_prompt() -> Result<SecretString> {
    match from_env("GW_PASSPHRASE") {
        Some(p) => Ok(p),
        None => bail!("the gw vault is locked; run `gw vault unlock` in a terminal"),
    }
}

/// Ask for a new passphrase (twice when prompting) and check its length.
/// `env_var` supplies it for scripts.
pub fn new(env_var: &str) -> Result<SecretString> {
    let pass = match from_env(env_var) {
        Some(p) => p,
        None => {
            let a = rpassword::prompt_password("New vault passphrase: ")?;
            let b = rpassword::prompt_password("Repeat passphrase: ")?;
            if a != b {
                bail!("passphrases do not match");
            }
            SecretString::from(a)
        }
    };
    if pass.expose_secret().chars().count() < MIN_LEN {
        bail!("passphrase must be at least {MIN_LEN} characters");
    }
    Ok(pass)
}
