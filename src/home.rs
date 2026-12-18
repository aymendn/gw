//! Locations of everything gw keeps on disk.
//!
//! Everything lives under one folder (`~/.gw` by default, or `$GW_HOME`), so moving
//! to another machine means copying that folder (or a `gw export` bundle).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

#[derive(Debug, Clone)]
pub struct GwHome {
    root: PathBuf,
}

impl GwHome {
    /// `$GW_HOME` if set, else `~/.gw`.
    pub fn resolve() -> Result<Self> {
        let root = match std::env::var_os("GW_HOME") {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => dirs::home_dir()
                .context("could not determine the home directory; set GW_HOME")?
                .join(".gw"),
        };
        Ok(Self { root })
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn at(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Every secret and sign-in, in one owner-only JSON file.
    pub fn vault(&self) -> PathBuf {
        self.root.join("secrets.json")
    }

    /// The encrypted vault of older versions, moved over once by [`crate::legacy`].
    pub fn legacy_vault(&self) -> PathBuf {
        self.root.join("vault.gw")
    }

    pub fn vault_lock(&self) -> PathBuf {
        self.root.join("secrets.lock")
    }

    pub fn backups(&self) -> PathBuf {
        self.root.join("backups")
    }

    pub fn config(&self) -> PathBuf {
        self.root.join("config.toml")
    }

    pub fn skills(&self) -> PathBuf {
        self.root.join("skills")
    }

    /// Tracks agent auto-sync preferences (e.g. explicitly disconnected agents).
    pub fn agents_state(&self) -> PathBuf {
        self.root.join("agents-state.json")
    }

    /// Cached tool lists, so searching never starts a server.
    pub fn tools_cache(&self) -> PathBuf {
        self.cache().join("tools.json")
    }

    /// Tracks when the occasional GitHub star hint was last shown.
    pub fn star_hint(&self) -> PathBuf {
        self.cache().join("star-hint")
    }

    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }

    /// Temporary per-server HOME folders. Only present while a server runs.
    pub fn run(&self) -> PathBuf {
        self.root.join("run")
    }

    pub fn logs(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn audit_log(&self) -> PathBuf {
        self.root.join("audit.log")
    }

    /// MCP clients connect here (through `gw stdio`).
    pub fn socket(&self) -> PathBuf {
        self.root.join("gw.sock")
    }

    /// Status/stop commands from the CLI and TUI.
    pub fn control_socket(&self) -> PathBuf {
        self.root.join("ctl.sock")
    }

    pub fn service_lock(&self) -> PathBuf {
        self.root.join("gw.lock")
    }

    /// Create the folder layout with owner-only permissions.
    pub fn ensure(&self) -> Result<()> {
        for dir in [
            self.root.clone(),
            self.backups(),
            self.cache(),
            self.run(),
            self.logs(),
        ] {
            fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))
                .with_context(|| format!("restricting permissions on {}", dir.display()))?;
        }
        Ok(())
    }
}
