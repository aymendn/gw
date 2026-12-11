//! The system clipboard, through whatever this computer has for it.

use std::io::Write;
use std::process::{Command, Stdio};

const COPY: [&[&str]; 3] = [
    &["pbcopy"],
    &["wl-copy"],
    &["xclip", "-selection", "clipboard"],
];
const PASTE: [&[&str]; 3] = [
    &["pbpaste"],
    &["wl-paste", "--no-newline"],
    &["xclip", "-selection", "clipboard", "-o"],
];

fn command(words: &[&str]) -> Command {
    let mut cmd = Command::new(words[0]);
    cmd.args(&words[1..]).stderr(Stdio::null());
    cmd
}

/// Whether it worked. Does nothing in tests, which shouldn't touch the person's clipboard.
pub fn copy(text: &str) -> bool {
    if cfg!(test) {
        return false;
    }
    for words in COPY {
        let child = command(words)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn();
        if let Ok(mut child) = child {
            if let Some(mut input) = child.stdin.take() {
                let _ = input.write_all(text.as_bytes());
            }
            if child.wait().is_ok_and(|s| s.success()) {
                return true;
            }
        }
    }
    false
}

pub fn paste() -> Option<String> {
    if cfg!(test) {
        return None;
    }
    PASTE.iter().find_map(|words| {
        let out = command(words).stdin(Stdio::null()).output().ok()?;
        String::from_utf8(out.stdout)
            .ok()
            .filter(|_| out.status.success())
    })
}
