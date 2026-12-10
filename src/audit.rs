//! Append-only record of every tool call. Argument names only, never their values.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::home::GwHome;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub struct Entry {
    pub at: u64,
    pub client: String,
    pub tool: String,
    pub args: Vec<String>,
    /// ok, error, denied, declined, no-answer
    pub result: String,
    pub ms: u64,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn append(home: &GwHome, entry: &Entry) -> Result<()> {
    let path = home.audit_log();
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        fs::rename(&path, path.with_extension("log.1"))?;
    }
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)?
        .write_all(&line)?;
    Ok(())
}

/// Newest first.
pub fn recent(home: &GwHome, limit: usize) -> Vec<Entry> {
    let text = fs::read_to_string(home.audit_log()).unwrap_or_default();
    text.lines()
        .rev()
        .filter_map(|l| serde_json::from_str(l).ok())
        .take(limit)
        .collect()
}
