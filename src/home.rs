//! Locations of everything gw keeps on disk.
//!
//! Everything lives under one folder (`~/.gw` by default, or `$GW_HOME`), so moving
//! to another machine means copying that folder (or a `gw vault export` bundle).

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

    /// The single encrypted file holding the vault key and all secrets.
    pub fn vault(&self) -> PathBuf {
        self.root.join("vault.gw")
    }

    pub fn vault_lock(&self) -> PathBuf {
        self.root.join("vault.lock")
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

    /// Cached tool lists, so searching never starts a server.
    pub fn tools_cache(&self) -> PathBuf {
        self.cache().join("tools.json")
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

    /// Stable id for this vault in the OS keychain, so several gw homes don't collide.
    pub fn keychain_account(&self) -> String {
        let path = fs::canonicalize(&self.root).unwrap_or_else(|_| self.root.clone());
        format!("vault-key:{}", path.display())
    }
}
