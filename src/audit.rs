//! Append-only record of every tool call. Argument names only, never their values.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::home::GwHome;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Default, Serialize, Deserialize)]
pub struct Entry {
    pub at: u64,
    pub client: String,
    pub tool: String,
    pub args: Vec<String>,
    /// ok, error, denied, declined, no-answer
    pub result: String,
    pub ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_in: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes_out: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub policy_reason: Option<String>,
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

#[test]
fn mixed_log_versions() {
    let old = r#"{"at":1,"client":"cli","tool":"a.b","args":[],"result":"ok","ms":2}"#;
    let new = r#"{"at":2,"client":"cli","tool":"a.b","args":[],"result":"error","ms":3,"bytes_in":100,"bytes_out":20,"truncated":true,"error_kind":"timeout","policy_reason":"arg_rule"}"#;
    for line in format!("{old}\n{new}").lines() {
        let entry: Entry = serde_json::from_str(line).unwrap();
        assert_eq!(entry.truncated, line == new);
        assert_eq!(
            serde_json::to_value(entry).unwrap(),
            serde_json::from_str::<serde_json::Value>(line).unwrap()
        );
    }
}
