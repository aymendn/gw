//! Which tools run freely, which need the person's OK, and which never run.
//!
//! Enforced here rather than in the client, because through the gateway a client only
//! ever sees `gw_call`. Anything not clearly read-only needs confirmation.

use std::process::Stdio;
use std::time::Duration;

use rmcp::model::Tool;

use crate::config::{ConfirmMode, Server};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Confirm,
    Deny,
}

const READ: &[&str] = &[
    "get", "list", "search", "read", "find", "fetch", "view", "show", "query", "lookup",
    "describe", "count", "check", "status", "info", "browse", "retrieve",
];

const WRITE: &[&str] = &[
    "send",
    "delete",
    "remove",
    "create",
    "update",
    "add",
    "set",
    "edit",
    "modify",
    "write",
    "move",
    "archive",
    "trash",
    "reply",
    "forward",
    "draft",
    "post",
    "put",
    "patch",
    "insert",
    "upload",
    "complete",
    "assign",
    "invite",
    "share",
    "subscribe",
    "unsubscribe",
    "rate",
    "comment",
    "run",
    "call",
    "execute",
    "start",
    "stop",
    "abort",
    "cancel",
    "clear",
    "batch",
    "manage",
    "label",
    "mark",
    "respond",
    "import",
    "rename",
    "duplicate",
    "copy",
    "merge",
    "attach",
    "publish",
];

pub fn decide(server: &Server, tool: &Tool) -> Decision {
    let name = tool.name.as_ref();
    let hits = |patterns: &[String]| patterns.iter().any(|p| glob(p, name));
    if hits(&server.deny) {
        return Decision::Deny;
    }
    if hits(&server.confirm) {
        return Decision::Confirm;
    }
    if hits(&server.allow) {
        return Decision::Allow;
    }

    let words = words(name);
    let has = |set: &[&str]| words.iter().any(|w| set.contains(&w.as_str()));
    let hint = tool.annotations.as_ref().and_then(|a| a.read_only_hint);
    let read_only = match hint {
        Some(hint) => hint,
        None => has(READ),
    };
    // A write word wins even over the server's own "read-only" hint.
    if read_only && !has(WRITE) {
        Decision::Allow
    } else {
        Decision::Confirm
    }
}

/// `sendEmail`, `send_email`, `send-email` -> ["send", "email"]
pub fn words(name: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut prev_lower = false;
    for c in name.chars() {
        if !c.is_alphanumeric() {
            out.push(String::new());
            prev_lower = false;
            continue;
        }
        if c.is_uppercase() && prev_lower {
            out.push(String::new());
        }
        prev_lower = c.is_lowercase() || c.is_numeric();
        out.last_mut().unwrap().extend(c.to_lowercase());
    }
    out.retain(|w| !w.is_empty());
    out
}

fn glob(pattern: &str, text: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or("");
    let Some(mut rest) = text.strip_prefix(first) else {
        return false;
    };
    let mut parts: Vec<&str> = parts.collect();
    let Some(last) = parts.pop() else {
        return rest.is_empty(); // no `*`
    };
    for part in parts {
        match rest.find(part) {
            Some(i) => rest = &rest[i + part.len()..],
            None => return false,
        }
    }
    rest.ends_with(last)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Approved,
    Declined,
    TimedOut,
    /// The config forbids it without asking.
    Refused,
}

const DIALOG_SECS: u64 = 120;

/// Ask the person sitting at the machine. The model has no way to answer this itself.
pub async fn confirm(mode: ConfirmMode, tool_id: &str, args: &str) -> Answer {
    match mode {
        ConfirmMode::Off => return Answer::Approved,
        ConfirmMode::Deny => return Answer::Refused,
        ConfirmMode::Dialog => {}
    }
    // One dialog at a time.
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;

    // Text is passed as an argument, never spliced into the script.
    const SCRIPT: &str = r#"on run argv
  display dialog (item 1 of argv) with title "gw" buttons {"Deny", "Allow"} default button "Deny" cancel button "Deny" with icon caution giving up after 120
end run"#;
    let shown = 1500;
    let mut body: String = args.chars().take(shown).collect();
    let hidden = args.chars().count().saturating_sub(shown);
    if hidden > 0 {
        body.push_str(&format!("\n\n[{hidden} more characters not shown]"));
    }
    let output = tokio::process::Command::new("/usr/bin/osascript")
        .args(["-e", SCRIPT, &format!("Allow {tool_id}?\n\n{body}")])
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(Duration::from_secs(DIALOG_SECS + 10), output).await {
        Ok(Ok(out)) => {
            let text = String::from_utf8_lossy(&out.stdout);
            if text.contains("gave up:true") {
                Answer::TimedOut
            } else if out.status.success() && text.contains("button returned:Allow") {
                Answer::Approved
            } else {
                Answer::Declined
            }
        }
        _ => Answer::TimedOut,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rmcp::model::{JsonObject, ToolAnnotations};

    fn tool(name: &str) -> Tool {
        Tool::new(name.to_owned(), "", JsonObject::new())
    }

    #[test]
    fn only_clearly_read_only_tools_are_free() {
        let s = Server::default();
        for name in [
            "search_gmail_messages",
            "get_events",
            "clickup_get_task",
            "youtube-list-subscriptions",
            "getTasks",
        ] {
            assert_eq!(decide(&s, &tool(name)), Decision::Allow, "{name}");
        }
        for name in [
            "send_gmail_message",
            "sendEmail",
            "deleteTask",
            "get_or_create_label",
            "call-actor",
            "modify_gmail_message_labels",
            "something_unknown",
        ] {
            assert_eq!(decide(&s, &tool(name)), Decision::Confirm, "{name}");
        }
    }

    #[test]
    fn hints_cannot_hide_a_write() {
        let s = Server::default();
        let mut t = tool("send_email");
        t.annotations = Some(ToolAnnotations::new().read_only(true));
        assert_eq!(decide(&s, &t), Decision::Confirm);
        let mut t = tool("get_thing");
        t.annotations = Some(ToolAnnotations::new().read_only(false));
        assert_eq!(decide(&s, &t), Decision::Confirm);
        let mut t = tool("weather");
        t.annotations = Some(ToolAnnotations::new().read_only(true));
        assert_eq!(decide(&s, &t), Decision::Allow);
    }

    #[test]
    fn config_rules_win_in_order() {
        let s = Server {
            allow: vec!["create_*".into()],
            confirm: vec!["create_event".into()],
            deny: vec!["*delete*".into()],
            ..Default::default()
        };
        assert_eq!(decide(&s, &tool("create_task")), Decision::Allow);
        assert_eq!(decide(&s, &tool("create_event")), Decision::Confirm);
        assert_eq!(decide(&s, &tool("bulk_delete_tasks")), Decision::Deny);
    }

    #[test]
    fn globs() {
        assert!(glob("a*c", "abbc"));
        assert!(glob("*", ""));
        assert!(glob("ab", "ab"));
        assert!(!glob("ab", "abc"));
        assert!(!glob("a*bc*c", "abc"));
    }
}
