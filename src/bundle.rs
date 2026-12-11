//! `gw export/import`: one tar file with everything needed on another machine.
//!
//! Contains `secrets.json` (plain text, so the file is owner-only and should be deleted
//! once moved), plus `config.toml` and `skills/` when present. Caches, backups and the
//! lock file are left out.

use std::fs::{self, OpenOptions};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail, ensure};

use crate::home::GwHome;
use crate::vault;

const VAULT: &str = "secrets.json";
const CONFIG: &str = "config.toml";
const SKILLS: &str = "skills";

pub fn export(home: &GwHome, out: &Path) -> Result<Vec<String>> {
    ensure!(
        home.vault().exists() || !vault::Vault::exists(home),
        "run `gw status` once first, to update how gw stores secrets"
    );
    ensure!(
        vault::Vault::exists(home),
        "gw isn't set up yet; run `gw setup`"
    );
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(out)
        .with_context(|| format!("creating {} (it must not exist yet)", out.display()))?;
    let mut tar = tar::Builder::new(file);
    tar.follow_symlinks(false);

    let mut included = vec![VAULT.to_string()];
    tar.append_path_with_name(home.vault(), VAULT)?;
    if home.config().is_file() {
        tar.append_path_with_name(home.config(), CONFIG)?;
        included.push(CONFIG.into());
    }
    if home.skills().is_dir() {
        tar.append_dir_all(SKILLS, home.skills())?;
        included.push(format!("{SKILLS}/"));
    }
    tar.into_inner()?.sync_all()?;
    Ok(included)
}

/// Unpack a bundle into `home`. With `force`, existing files are first moved to
/// `backups/pre-import-<time>/`.
pub fn import(home: &GwHome, input: &Path, force: bool) -> Result<Vec<String>> {
    if vault::Vault::exists(home) && !force {
        bail!(
            "gw is already set up in {}; pass --force to replace it (the current files are kept in backups/)",
            home.root().display()
        );
    }
    home.ensure()?;

    let staging = home.root().join(format!(".import-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir(&staging)?;
    let result = unpack_checked(input, &staging).and_then(|names| {
        let bytes = fs::read(staging.join(VAULT)).context("bundle has no secrets.json")?;
        vault::check_format(&bytes)?;
        if force {
            move_aside(home)?;
        }
        for name in [VAULT, CONFIG, SKILLS] {
            let from = staging.join(name);
            if from.exists() {
                fs::rename(&from, home.root().join(name))?;
            }
        }
        Ok(names)
    });
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Unpack only regular files and folders under the known top-level names.
fn unpack_checked(input: &Path, dest: &Path) -> Result<Vec<String>> {
    let file = fs::File::open(input).with_context(|| format!("opening {}", input.display()))?;
    let mut archive = tar::Archive::new(file);
    archive.set_preserve_permissions(false);
    let mut names = Vec::new();
    for entry in archive.entries()? {
        let mut entry = entry?;
        let path: PathBuf = entry.path()?.into_owned();
        let kind = entry.header().entry_type();
        ensure!(
            kind.is_file() || kind.is_dir(),
            "bundle entry {} is not a regular file or folder",
            path.display()
        );
        ensure!(
            path.components().all(|c| matches!(c, Component::Normal(_))),
            "bundle entry {} has an unsafe path",
            path.display()
        );
        let top = path.components().next().map(|c| c.as_os_str().to_owned());
        let allowed = match top.as_ref().and_then(|t| t.to_str()) {
            Some(VAULT | CONFIG) => kind.is_file() && path.components().count() == 1,
            Some(SKILLS) => true,
            _ => false,
        };
        ensure!(allowed, "unexpected entry in bundle: {}", path.display());
        ensure!(
            entry.unpack_in(dest)?,
            "refused to unpack {}",
            path.display()
        );
        if kind.is_file() {
            names.push(path.display().to_string());
        }
    }
    Ok(names)
}

fn move_aside(home: &GwHome) -> Result<()> {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let aside = home.backups().join(format!("pre-import-{secs}"));
    fs::create_dir_all(&aside)?;
    for name in [VAULT, CONFIG, SKILLS] {
        let p = home.root().join(name);
        if p.exists() {
            fs::rename(&p, aside.join(name))?;
        }
    }
    Ok(())
}
