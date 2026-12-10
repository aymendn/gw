//! The vault's recovery code (made by gw) or passphrase (chosen by the person).
//!
//! Either one opens the vault on a new machine. Day to day neither is needed: the key is
//! kept by the operating system. `$GW_PASSPHRASE` supplies it for scripts.

use age::secrecy::{ExposeSecret, SecretString};
use anyhow::{Context, Result, anyhow, bail};
use std::io::IsTerminal;

use crate::human;

pub const MIN_LEN: usize = 12;

/// No 0/O or 1/I/L to mix up. 32 symbols, so 5 bits each.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
const GROUPS: usize = 8; // 8 groups of 4 symbols: 160 bits

fn from_env(var: &str) -> Option<SecretString> {
    std::env::var(var)
        .ok()
        .filter(|p| !p.is_empty())
        .map(SecretString::from)
}

/// A fresh recovery code: `GW-XXXX-XXXX-...`
pub fn recovery_code() -> Result<SecretString> {
    let mut bytes = [0u8; GROUPS * 4];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no randomness available: {e}"))?;
    let mut code = String::from("GW");
    for (i, b) in bytes.iter().enumerate() {
        if i % 4 == 0 {
            code.push('-');
        }
        code.push(ALPHABET[(b & 31) as usize] as char);
    }
    Ok(SecretString::from(code))
}

/// Accept a recovery code however it was typed; leave real passphrases alone.
pub fn normalize(typed: &SecretString) -> SecretString {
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
    let Some(symbols) = clean.strip_prefix("GW") else {
        return typed.clone();
    };
    let valid = symbols.len() == GROUPS * 4 && symbols.bytes().all(|b| ALPHABET.contains(&b));
    if !valid {
        return typed.clone();
    }
    let groups: Vec<&str> = (0..GROUPS).map(|i| &symbols[i * 4..i * 4 + 4]).collect();
    SecretString::from(format!("GW-{}", groups.join("-")))
}

/// Ask for an existing vault's recovery code or passphrase.
pub fn existing() -> Result<SecretString> {
    if let Some(p) = from_env("GW_PASSPHRASE") {
        return Ok(p);
    }
    human::secret("Your gw recovery code (or passphrase)").context(
        "the gw vault is locked; run `gw vault unlock` in a terminal with your recovery code",
    )
}

/// For the background service, which shouldn't pop up out of nowhere.
pub fn without_prompt() -> Result<SecretString> {
    match from_env("GW_PASSPHRASE") {
        Some(p) => Ok(p),
        None => bail!("the gw vault is locked; run `gw vault unlock` in a terminal"),
    }
}

/// Let the person choose their own passphrase. `$GW_NEW_PASSPHRASE` for scripts.
pub fn choose_new() -> Result<SecretString> {
    let pass = match from_env("GW_NEW_PASSPHRASE") {
        Some(p) => p,
        None if !std::io::stdin().is_terminal() => {
            bail!("run this in a terminal, so you can type the passphrase yourself")
        }
        None => {
            let a = rpassword::prompt_password("New passphrase: ")?;
            let b = rpassword::prompt_password("Repeat it: ")?;
            if a != b {
                bail!("the passphrases do not match");
            }
            SecretString::from(a)
        }
    };
    if pass.expose_secret().chars().count() < MIN_LEN {
        bail!("a passphrase needs at least {MIN_LEN} characters");
    }
    Ok(pass)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_codes_survive_sloppy_typing() {
        let code = recovery_code().unwrap();
        let code = code.expose_secret();
        assert_eq!(code.len(), 2 + 8 * 5);
        let norm = |s: &str| {
            normalize(&SecretString::from(s.to_owned()))
                .expose_secret()
                .to_owned()
        };
        assert_eq!(norm(code), code);
        let sloppy = code
            .to_lowercase()
            .replace('-', " ")
            .replace('0', "o")
            .replace('1', "l");
        assert_eq!(norm(&format!("  {sloppy} \n")), code);
        // Not recovery codes: untouched.
        assert_eq!(norm("gw is my favourite tool"), "gw is my favourite tool");
        assert_eq!(norm("correct horse battery"), "correct horse battery");
        assert_ne!(code, recovery_code().unwrap().expose_secret());
    }
}
