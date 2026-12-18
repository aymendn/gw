//! Ordered data format migrations, independent of the executable version.
//!
//! Each migration must be restartable and use atomic writes. A snapshot is
//! created automatically before each migration. The marker is advanced only after each migration succeeds.
use crate::{home::GwHome, vault};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    fs::OpenOptions,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
};

// Existing installations without a marker use version 1. Append migration
// functions here, in order: the first upgrades version 1 to version 2.
const MIGRATIONS: &[fn(&GwHome) -> Result<()>] = &[migrate_v1_to_v2];

/// Upgrade pre-v2 installations: heal agent configs, refresh deployed `gw/SKILL.md`
/// descriptions with the identity-aware app manifest, and clean stale restrictive
/// `CLAUDE.md`/`AGENTS.md` rules when `use_when = "relevant"`.
fn migrate_v1_to_v2(home: &GwHome) -> Result<()> {
    crate::agents::heal_on_startup(home);
    Ok(())
}

pub fn run(home: &GwHome) -> Result<()> {
    run_with(home, MIGRATIONS)
}

fn run_with(home: &GwHome, migrations: &[fn(&GwHome) -> Result<()>]) -> Result<()> {
    if !home.root().exists() {
        return Ok(());
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(home.root().join("migration.lock"))?;
    lock.lock().context("locking migrations")?;
    let marker = home.root().join("data-version");
    let mut version = match fs::read_to_string(&marker) {
        Ok(s) => s
            .trim()
            .parse::<usize>()
            .context("invalid gw data version")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 1,
        Err(e) => return Err(e.into()),
    };
    let current = migrations.len() + 1;
    ensure!(
        version >= 1 && version <= current,
        "unsupported gw data version {version}; update gw before continuing"
    );
    while version < current {
        backup(home, version)?;
        migrations[version - 1](home)
            .with_context(|| format!("migrating gw data from version {version}"))?;
        version += 1;
        vault::atomic_write(&marker, format!("{version}\n").as_bytes())?;
    }
    if !marker.exists() {
        vault::atomic_write(&marker, format!("{version}\n").as_bytes())?;
    }
    Ok(())
}

// A completed snapshot is never overwritten on retry. Build it in a private
// temporary directory and rename it only after every file has been copied.
fn backup(home: &GwHome, version: usize) -> Result<()> {
    let backups = home.backups();
    fs::create_dir_all(&backups)?;
    fs::set_permissions(&backups, fs::Permissions::from_mode(0o700))?;
    let destination = backups.join(format!("migration-{version}-to-{}", version + 1));
    if destination.exists() {
        return Ok(());
    }
    let temp = tempfile::Builder::new()
        .prefix(".migration-")
        .tempdir_in(&backups)?;
    copy_tree(home.root(), temp.path(), true)?;
    fs::rename(temp.path(), &destination).context("committing migration backup")?;
    Ok(())
}

fn copy_tree(source: &std::path::Path, dest: &std::path::Path, root: bool) -> Result<()> {
    use std::os::unix::fs::symlink;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let name = entry.file_name();
        if root
            && (name == "backups"
                || name == "migration.lock"
                || name == "run"
                || name == "cache"
                || name == "tmp")
        {
            continue;
        }
        let from = entry.path();
        let to = dest.join(name);
        let metadata = fs::symlink_metadata(&from)?;
        if metadata.file_type().is_symlink() {
            symlink(fs::read_link(&from)?, &to)?;
        } else if metadata.is_dir() {
            fs::create_dir(&to)?;
            copy_tree(&from, &to, false)?;
            fs::set_permissions(&to, metadata.permissions())?;
        } else if metadata.is_file() {
            fs::copy(&from, &to).with_context(|| format!("backing up {}", from.display()))?;
            fs::set_permissions(&to, metadata.permissions())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::bail;
    fn first(home: &GwHome) -> Result<()> {
        fs::write(home.root().join("first"), "done")?;
        Ok(())
    }
    fn second(home: &GwHome) -> Result<()> {
        ensure!(home.root().join("first").exists());
        fs::write(home.root().join("second"), "done")?;
        Ok(())
    }
    fn fails(_: &GwHome) -> Result<()> {
        bail!("interrupted")
    }
    #[test]
    fn runs_in_order_and_resumes_after_failure() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        assert!(run_with(&home, &[first, fails]).is_err());
        assert_eq!(
            fs::read_to_string(dir.path().join("data-version")).unwrap(),
            "2\n"
        );
        run_with(&home, &[first, second]).unwrap();
        assert!(dir.path().join("second").exists());
        assert_eq!(
            fs::read_to_string(dir.path().join("data-version")).unwrap(),
            "3\n"
        );
        assert!(run_with(&home, &[]).is_err());
    }
    fn modifies_then_fails(home: &GwHome) -> Result<()> {
        fs::write(home.root().join("config.toml"), "changed")?;
        bail!("interrupted")
    }
    #[test]
    fn backup_is_preserved_across_failed_retries() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        fs::write(dir.path().join("config.toml"), "original").unwrap();
        assert!(run_with(&home, &[modifies_then_fails]).is_err());
        assert!(run_with(&home, &[modifies_then_fails]).is_err());
        let backup = dir.path().join("backups/migration-1-to-2/config.toml");
        assert_eq!(fs::read_to_string(backup).unwrap(), "original");
        assert!(!dir.path().join("data-version").exists());
    }
    #[test]
    fn concurrent_starts_serialize() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        std::thread::scope(|s| {
            for _ in 0..4 {
                let home = &home;
                s.spawn(move || run_with(home, &[first, second]).unwrap());
            }
        });
        assert_eq!(
            fs::read_to_string(dir.path().join("data-version")).unwrap(),
            "3\n"
        );
    }
    #[test]
    fn default_migrations_upgrade_v1_home_with_backup() {
        let dir = tempfile::tempdir().unwrap();
        let home = GwHome::at(dir.path());
        fs::write(dir.path().join("config.toml"), "use_when = \"relevant\"\n").unwrap();
        run(&home).unwrap();
        let expected = format!("{}\n", MIGRATIONS.len() + 1);
        assert_eq!(
            fs::read_to_string(dir.path().join("data-version")).unwrap(),
            expected
        );
        assert!(
            dir.path()
                .join("backups/migration-1-to-2/config.toml")
                .exists()
        );
    }
}
