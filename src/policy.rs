//! Which tools run freely, which need the person's OK, and which never run.
//!
//! Enforced here rather than in the client, because through the gateway a client only
//! ever sees `gw_call`. Anything not clearly read-only is a write: the gateway-wide
//! `confirm` mode says what writes do (hidden, ask, or run), and a rule for one tool wins
//! over that mode. A tool that ends up blocked is hidden: agents can't find or call it.

use std::borrow::Cow;

use rmcp::model::Tool;
use serde_json::{Map, Value};

use crate::config::{AgentPolicy, ArgPredicate, ConfirmMode, RuleEffect, Server, ToolRule};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Confirm,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PolicyEval {
    pub decision: Decision,
    pub reason: Option<&'static str>,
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

/// Normalize a client name to lowercase alphanumeric tokens separated by single hyphens.
fn normalize_client(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = true;
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    if out.ends_with('-') {
        out.pop();
    }
    out
}

/// Find the per-agent policy matching `client`, if any.
/// Matches case-insensitively: exact lowercase match first, then normalized
/// alphanumeric/hyphen match (e.g. `"Claude Code"` matches `"claude-code"` or `"claude"`).
pub fn agent_policy<'a>(server: &'a Server, client: Option<&str>) -> Option<&'a AgentPolicy> {
    let client = client.map(str::trim).filter(|c| !c.is_empty())?;
    if let Some((_, policy)) = server
        .agents
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(client))
    {
        return Some(policy);
    }
    let norm = normalize_client(client);
    if norm.is_empty() {
        return None;
    }
    if let Some((_, policy)) = server
        .agents
        .iter()
        .find(|(k, _)| normalize_client(k) == norm)
    {
        return Some(policy);
    }
    // Prefix token match (e.g. client "Claude Code" -> "claude-code" matches key "claude").
    // Prefer the longest matching key.
    server
        .agents
        .iter()
        .filter_map(|(k, policy)| {
            let nk = normalize_client(k);
            if !nk.is_empty()
                && norm
                    .strip_prefix(&nk)
                    .is_some_and(|rest| rest.starts_with('-'))
            {
                Some((nk.len(), policy))
            } else {
                None
            }
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, policy)| policy)
}

/// Whether `server` is enabled overall and for `client`.
pub fn is_enabled_for_client(server: &Server, client: Option<&str>) -> bool {
    server.is_enabled()
        && agent_policy(server, client)
            .and_then(|p| p.enabled)
            .unwrap_or(true)
}

/// What happens to a call of this tool: the tool's own rule, or else its automatic
/// kind under the gateway's mode.
pub fn decide(mode: ConfirmMode, server: &Server, tool: &Tool) -> Decision {
    let base = match ruled(server, tool.name.as_ref()) {
        Some((decision, _)) => decision,
        None => default_for(mode, tool),
    };
    if base == Decision::Deny && has_non_deny_rule(&server.rules, tool.name.as_ref()) {
        Decision::Confirm
    } else {
        base
    }
}

/// Like [`decide`], but honoring per-agent overrides on `server.agents`.
pub fn decide_for_client(
    mode: ConfirmMode,
    server: &Server,
    tool: &Tool,
    client: Option<&str>,
) -> Decision {
    if !is_enabled_for_client(server, client) {
        return Decision::Deny;
    }
    if let Some(agent) = agent_policy(server, client) {
        let base = if let Some((decision, _)) = ruled_lists(
            &agent.deny,
            &agent.confirm,
            &agent.allow,
            tool.name.as_ref(),
        ) {
            decision
        } else if let Some((decision, _)) = ruled(server, tool.name.as_ref()) {
            decision
        } else {
            default_for(agent.mode.unwrap_or(mode), tool)
        };
        if base == Decision::Deny
            && (has_non_deny_rule(&agent.rules, tool.name.as_ref())
                || has_non_deny_rule(&server.rules, tool.name.as_ref()))
        {
            return Decision::Confirm;
        }
        return base;
    }
    decide(mode, server, tool)
}

/// Evaluate policy for a concrete tool call with arguments.
///
/// Evaluation order:
/// 1. Disabled server/agent -> `Deny`.
/// 2. Matching argument-scoped `rules` (agent-specific rules first, then server rules).
///    Exact tool name matches beat glob matches; within the same specificity,
///    `Deny` > `Confirm` > `Allow`.
/// 3. Fallback to [`decide_for_client`].
pub fn decide_with_args(
    mode: ConfirmMode,
    server: &Server,
    tool: &Tool,
    args: &Map<String, Value>,
    client: Option<&str>,
) -> PolicyEval {
    if !is_enabled_for_client(server, client) {
        return PolicyEval {
            decision: Decision::Deny,
            reason: None,
        };
    }
    let name = tool.name.as_ref();
    if let Some(agent) = agent_policy(server, client)
        && let Some(effect) = match_rules(&agent.rules, name, args)
    {
        return PolicyEval {
            decision: effect_to_decision(effect),
            reason: Some("arg_rule"),
        };
    }
    if let Some(effect) = match_rules(&server.rules, name, args) {
        return PolicyEval {
            decision: effect_to_decision(effect),
            reason: Some("arg_rule"),
        };
    }
    PolicyEval {
        decision: decide_for_client(mode, server, tool, client),
        reason: None,
    }
}

fn effect_to_decision(effect: RuleEffect) -> Decision {
    match effect {
        RuleEffect::Allow => Decision::Allow,
        RuleEffect::Confirm => Decision::Confirm,
        RuleEffect::Deny => Decision::Deny,
    }
}

fn rule_tool_matches(pattern: &str, name: &str, exact: bool) -> bool {
    match exact {
        true => pattern == name,
        false => pattern.contains('*') && glob(pattern, name),
    }
}

fn has_non_deny_rule(rules: &[ToolRule], name: &str) -> bool {
    rules.iter().any(|r| {
        r.effect != RuleEffect::Deny
            && (rule_tool_matches(&r.tool, name, true) || rule_tool_matches(&r.tool, name, false))
    })
}

fn match_rules(rules: &[ToolRule], name: &str, args: &Map<String, Value>) -> Option<RuleEffect> {
    if rules.is_empty() {
        return None;
    }
    for exact in [true, false] {
        for effect in [RuleEffect::Deny, RuleEffect::Confirm, RuleEffect::Allow] {
            if rules.iter().any(|rule| {
                rule.effect == effect
                    && rule_tool_matches(&rule.tool, name, exact)
                    && rule
                        .when
                        .iter()
                        .all(|(ptr, pred)| eval_predicate(args, ptr, pred, effect))
            }) {
                return Some(effect);
            }
        }
    }
    None
}

fn lookup_pointer<'a>(args: &'a Map<String, Value>, pointer: &str) -> Option<&'a Value> {
    let rest = pointer.strip_prefix('/')?;
    let (head, tail) = match rest.split_once('/') {
        Some((h, t)) => (h, Some(t)),
        None => (rest, None),
    };
    let key = if head.contains('~') {
        Cow::Owned(head.replace("~1", "/").replace("~0", "~"))
    } else {
        Cow::Borrowed(head)
    };
    let val = args.get(key.as_ref())?;
    match tail {
        Some(t) => val.pointer(&format!("/{t}")),
        None => Some(val),
    }
}

fn scalar_str(val: &Value) -> Option<Cow<'_, str>> {
    match val {
        Value::String(s) => Some(Cow::Borrowed(s.as_str())),
        Value::Number(n) => Some(Cow::Owned(n.to_string())),
        Value::Bool(b) => Some(Cow::Borrowed(if *b { "true" } else { "false" })),
        Value::Null | Value::Array(_) | Value::Object(_) => None,
    }
}

fn matches_scalar(pred: &ArgPredicate, s: &str) -> bool {
    if pred.is_empty() {
        return false;
    }
    if let Some(eq) = &pred.eq
        && s != eq
    {
        return false;
    }
    if let Some(list) = &pred.in_list
        && !list.iter().any(|item| item == s)
    {
        return false;
    }
    if let Some(prefix) = &pred.prefix
        && !s.starts_with(prefix.as_str())
    {
        return false;
    }
    if let Some(suffix) = &pred.suffix
        && !s.ends_with(suffix.as_str())
    {
        return false;
    }
    if let Some(pattern) = &pred.glob
        && !glob(pattern, s)
    {
        return false;
    }
    true
}

fn eval_predicate(
    args: &Map<String, Value>,
    pointer: &str,
    pred: &ArgPredicate,
    effect: RuleEffect,
) -> bool {
    let Some(val) = lookup_pointer(args, pointer) else {
        return false;
    };
    if let Some(s) = scalar_str(val) {
        return matches_scalar(pred, s.as_ref());
    }
    if let Value::Array(items) = val {
        if items.is_empty() {
            return false;
        }
        return match effect {
            // Fail-safe for allow: every element must be a scalar matching the predicate.
            RuleEffect::Allow => items
                .iter()
                .all(|item| scalar_str(item).is_some_and(|s| matches_scalar(pred, s.as_ref()))),
            // Fail-safe for deny/confirm: any matching element triggers the rule.
            RuleEffect::Deny | RuleEffect::Confirm => items
                .iter()
                .any(|item| scalar_str(item).is_some_and(|s| matches_scalar(pred, s.as_ref()))),
        };
    }
    false
}

/// What a tool does without a rule of its own: reads run; writes follow the mode.
pub fn default_for(mode: ConfirmMode, tool: &Tool) -> Decision {
    match (automatic(tool), mode) {
        (Decision::Confirm, ConfirmMode::Deny) => Decision::Deny,
        (Decision::Confirm, ConfirmMode::Off) => Decision::Allow,
        (decision, _) => decision,
    }
}

/// What the config says about this tool, and whether it names it exactly. A tool's own
/// name beats a pattern, so one tool can be set apart from `send_*`; then deny > confirm >
/// allow.
pub fn ruled(server: &Server, name: &str) -> Option<(Decision, bool)> {
    ruled_lists(&server.deny, &server.confirm, &server.allow, name)
}

fn ruled_lists(
    deny: &[String],
    confirm: &[String],
    allow: &[String],
    name: &str,
) -> Option<(Decision, bool)> {
    let lists = [
        (Decision::Deny, deny),
        (Decision::Confirm, confirm),
        (Decision::Allow, allow),
    ];
    for exact in [true, false] {
        for (decision, patterns) in lists {
            let hit = |p: &String| match exact {
                true => p == name,
                false => p.contains('*') && glob(p, name),
            };
            if patterns.iter().any(hit) {
                return Some((decision, exact));
            }
        }
    }
    None
}

/// Whether a tool reads (`Allow`) or may write (`Confirm`), from its name and hints.
pub fn automatic(tool: &Tool) -> Decision {
    let name = tool.name.as_ref();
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

/// What the person sees before a tool runs.
pub fn question(tool_id: &str, args: &str) -> String {
    const SHOWN: usize = 1500;
    let mut out = format!("Allow {tool_id}?\n\n");
    out.extend(args.chars().take(SHOWN));
    let hidden = args.chars().count().saturating_sub(SHOWN);
    if hidden > 0 {
        out.push_str(&format!("\n\n[{hidden} more characters not shown]"));
    }
    out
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
            assert_eq!(
                decide(ConfirmMode::Dialog, &s, &tool(name)),
                Decision::Allow,
                "{name}"
            );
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
            assert_eq!(
                decide(ConfirmMode::Dialog, &s, &tool(name)),
                Decision::Confirm,
                "{name}"
            );
        }
    }

    #[test]
    fn writes_follow_the_mode_unless_a_tool_has_its_own_rule() {
        let s = Server {
            allow: vec!["send_reply".into()],
            confirm: vec!["delete_draft".into()],
            ..Default::default()
        };
        let d = |mode, name| decide(mode, &s, &tool(name));
        assert_eq!(d(ConfirmMode::Deny, "send_email"), Decision::Deny);
        assert_eq!(d(ConfirmMode::Dialog, "send_email"), Decision::Confirm);
        assert_eq!(d(ConfirmMode::Off, "send_email"), Decision::Allow);
        for mode in [ConfirmMode::Deny, ConfirmMode::Dialog, ConfirmMode::Off] {
            assert_eq!(d(mode, "get_thing"), Decision::Allow);
            assert_eq!(d(mode, "send_reply"), Decision::Allow);
            assert_eq!(d(mode, "delete_draft"), Decision::Confirm);
        }
    }

    #[test]
    fn hints_cannot_hide_a_write() {
        let s = Server::default();
        let mut t = tool("send_email");
        t.annotations = Some(ToolAnnotations::new().read_only(true));
        assert_eq!(decide(ConfirmMode::Dialog, &s, &t), Decision::Confirm);
        let mut t = tool("get_thing");
        t.annotations = Some(ToolAnnotations::new().read_only(false));
        assert_eq!(decide(ConfirmMode::Dialog, &s, &t), Decision::Confirm);
        let mut t = tool("weather");
        t.annotations = Some(ToolAnnotations::new().read_only(true));
        assert_eq!(decide(ConfirmMode::Dialog, &s, &t), Decision::Allow);
    }

    #[test]
    fn config_rules_win_in_order() {
        let s = Server {
            allow: vec!["create_*".into()],
            confirm: vec!["create_event".into()],
            deny: vec!["*delete*".into()],
            ..Default::default()
        };
        assert_eq!(
            decide(ConfirmMode::Dialog, &s, &tool("create_task")),
            Decision::Allow
        );
        assert_eq!(
            decide(ConfirmMode::Dialog, &s, &tool("create_event")),
            Decision::Confirm
        );
        assert_eq!(
            decide(ConfirmMode::Dialog, &s, &tool("bulk_delete_tasks")),
            Decision::Deny
        );
    }

    #[test]
    fn a_tool_named_exactly_beats_a_pattern() {
        let s = Server {
            allow: vec!["delete_draft".into()],
            deny: vec!["delete_*".into(), "send_email".into()],
            confirm: vec!["send_*".into()],
            ..Default::default()
        };
        assert_eq!(
            decide(ConfirmMode::Dialog, &s, &tool("delete_draft")),
            Decision::Allow
        );
        assert_eq!(
            decide(ConfirmMode::Dialog, &s, &tool("delete_thread")),
            Decision::Deny
        );
        assert_eq!(
            decide(ConfirmMode::Dialog, &s, &tool("send_email")),
            Decision::Deny
        );
        assert_eq!(
            decide(ConfirmMode::Dialog, &s, &tool("send_reply")),
            Decision::Confirm
        );
        assert_eq!(ruled(&s, "delete_draft"), Some((Decision::Allow, true)));
        assert_eq!(ruled(&s, "get_thing"), None);
    }

    #[test]
    fn globs() {
        assert!(glob("a*c", "abbc"));
        assert!(glob("*", ""));
        assert!(glob("ab", "ab"));
        assert!(!glob("ab", "abc"));
        assert!(!glob("a*bc*c", "abc"));
    }

    #[test]
    fn per_agent_policy_overrides() {
        use std::collections::BTreeMap;

        let s = Server {
            allow: vec!["create_draft".into()],
            agents: BTreeMap::from([
                (
                    "claude-code".into(),
                    AgentPolicy {
                        enabled: Some(true),
                        mode: Some(ConfirmMode::Dialog),
                        allow: vec!["send_reply".into()],
                        confirm: vec!["send_*".into()],
                        deny: vec!["delete_*".into()],
                        ..Default::default()
                    },
                ),
                (
                    "claude".into(),
                    AgentPolicy {
                        mode: Some(ConfirmMode::Off),
                        ..Default::default()
                    },
                ),
                (
                    "cursor".into(),
                    AgentPolicy {
                        enabled: Some(false),
                        ..Default::default()
                    },
                ),
            ]),
            ..Default::default()
        };

        // Normalized matching: "Claude Code" hits "claude-code", "Claude Desktop" hits "claude".
        assert!(is_enabled_for_client(&s, Some("Claude Code")));
        assert!(!is_enabled_for_client(&s, Some("Cursor")));
        assert!(is_enabled_for_client(&s, Some("codex")));
        assert!(is_enabled_for_client(&s, None));

        // Disabled agent gets Deny even for read-only tools.
        assert_eq!(
            decide_for_client(ConfirmMode::Off, &s, &tool("get_email"), Some("Cursor")),
            Decision::Deny
        );

        // Agent rules take precedence over server rules and mode.
        assert_eq!(
            decide_for_client(
                ConfirmMode::Deny,
                &s,
                &tool("send_reply"),
                Some("Claude Code")
            ),
            Decision::Allow
        );
        assert_eq!(
            decide_for_client(
                ConfirmMode::Deny,
                &s,
                &tool("send_email"),
                Some("Claude Code")
            ),
            Decision::Confirm
        );
        assert_eq!(
            decide_for_client(
                ConfirmMode::Off,
                &s,
                &tool("delete_draft"),
                Some("Claude Code")
            ),
            Decision::Deny
        );
        // Falls back to server's own rules when agent doesn't specify one.
        assert_eq!(
            decide_for_client(
                ConfirmMode::Deny,
                &s,
                &tool("create_draft"),
                Some("Claude Code")
            ),
            Decision::Allow
        );
        // Falls back to agent.mode when neither agent nor server has a rule.
        assert_eq!(
            decide_for_client(
                ConfirmMode::Deny,
                &s,
                &tool("archive_thread"),
                Some("Claude Code")
            ),
            Decision::Confirm
        );
        assert_eq!(
            decide_for_client(
                ConfirmMode::Deny,
                &s,
                &tool("archive_thread"),
                Some("Claude Desktop")
            ),
            Decision::Allow
        );
        // Unmatched client falls back to server rules + gateway mode.
        assert_eq!(
            decide_for_client(
                ConfirmMode::Deny,
                &s,
                &tool("archive_thread"),
                Some("codex")
            ),
            Decision::Deny
        );
    }

    #[test]
    fn decide_with_args_evaluates_predicates_arrays_and_precedence() {
        use serde_json::json;
        use std::collections::BTreeMap;

        let to_map = |v: Value| match v {
            Value::Object(m) => m,
            _ => unreachable!(),
        };

        let s = Server {
            rules: vec![
                ToolRule {
                    tool: "send_email".into(),
                    effect: RuleEffect::Allow,
                    when: BTreeMap::from([(
                        "/to".into(),
                        ArgPredicate {
                            suffix: Some("@co.com".into()),
                            ..Default::default()
                        },
                    )]),
                },
                ToolRule {
                    tool: "send_email".into(),
                    effect: RuleEffect::Deny,
                    when: BTreeMap::from([(
                        "/to".into(),
                        ArgPredicate {
                            in_list: Some(vec!["ceo@co.com".into()]),
                            ..Default::default()
                        },
                    )]),
                },
                ToolRule {
                    tool: "send_*".into(),
                    effect: RuleEffect::Confirm,
                    when: BTreeMap::from([(
                        "/subject".into(),
                        ArgPredicate {
                            prefix: Some("[URGENT]".into()),
                            ..Default::default()
                        },
                    )]),
                },
                ToolRule {
                    tool: "deploy".into(),
                    effect: RuleEffect::Allow,
                    when: BTreeMap::from([(
                        "/meta/env".into(),
                        ArgPredicate {
                            glob: Some("staging-*".into()),
                            ..Default::default()
                        },
                    )]),
                },
            ],
            ..Default::default()
        };

        // Tool listing under ConfirmMode::Deny doesn't hide tools that have non-deny arg rules.
        assert_eq!(
            decide_for_client(ConfirmMode::Deny, &s, &tool("send_email"), None),
            Decision::Confirm
        );
        assert_eq!(
            decide_for_client(ConfirmMode::Deny, &s, &tool("deploy"), None),
            Decision::Confirm
        );
        assert_eq!(
            decide_for_client(ConfirmMode::Deny, &s, &tool("delete_all"), None),
            Decision::Deny
        );

        // Single string matching allow rule.
        let eval = decide_with_args(
            ConfirmMode::Deny,
            &s,
            &tool("send_email"),
            &to_map(json!({"to": "alice@co.com"})),
            None,
        );
        assert_eq!(eval.decision, Decision::Allow);
        assert_eq!(eval.reason, Some("arg_rule"));

        // Deny beats Allow at same exact specificity.
        let eval = decide_with_args(
            ConfirmMode::Dialog,
            &s,
            &tool("send_email"),
            &to_map(json!({"to": "ceo@co.com"})),
            None,
        );
        assert_eq!(eval.decision, Decision::Deny);
        assert_eq!(eval.reason, Some("arg_rule"));

        // Exact allow beats glob confirm.
        let eval = decide_with_args(
            ConfirmMode::Dialog,
            &s,
            &tool("send_email"),
            &to_map(json!({"to": "alice@co.com", "subject": "[URGENT] hi"})),
            None,
        );
        assert_eq!(eval.decision, Decision::Allow);
        assert_eq!(eval.reason, Some("arg_rule"));

        // Array of strings: ALL must match for allow; ANY match triggers deny.
        let eval = decide_with_args(
            ConfirmMode::Dialog,
            &s,
            &tool("send_email"),
            &to_map(json!({"to": ["a@co.com", "b@co.com"]})),
            None,
        );
        assert_eq!(eval.decision, Decision::Allow);

        // One external recipient -> allow fails, falls back to Confirm.
        let eval = decide_with_args(
            ConfirmMode::Dialog,
            &s,
            &tool("send_email"),
            &to_map(json!({"to": ["a@co.com", "outsider@evil.com"]})),
            None,
        );
        assert_eq!(eval.decision, Decision::Confirm);
        assert_eq!(eval.reason, None);

        // One denied recipient in array -> ANY match triggers Deny!
        let eval = decide_with_args(
            ConfirmMode::Dialog,
            &s,
            &tool("send_email"),
            &to_map(json!({"to": ["a@co.com", "ceo@co.com"]})),
            None,
        );
        assert_eq!(eval.decision, Decision::Deny);
        assert_eq!(eval.reason, Some("arg_rule"));

        // Missing / null / empty array / object never matches allow (fail-safe).
        for args in [
            json!({}),
            json!({"to": null}),
            json!({"to": []}),
            json!({"to": {"email": "a@co.com"}}),
        ] {
            let eval = decide_with_args(
                ConfirmMode::Dialog,
                &s,
                &tool("send_email"),
                &to_map(args),
                None,
            );
            assert_eq!(eval.decision, Decision::Confirm);
            assert_eq!(eval.reason, None);
        }

        // Nested JSON pointer + glob.
        let eval = decide_with_args(
            ConfirmMode::Deny,
            &s,
            &tool("deploy"),
            &to_map(json!({"meta": {"env": "staging-eu"}})),
            None,
        );
        assert_eq!(eval.decision, Decision::Allow);
        assert_eq!(eval.reason, Some("arg_rule"));
    }

    #[test]
    fn agent_arg_rules_beat_server_arg_rules() {
        use serde_json::json;
        use std::collections::BTreeMap;

        let Value::Object(args) = json!({"repo": "org/docs"}) else {
            unreachable!()
        };
        let s = Server {
            rules: vec![ToolRule {
                tool: "push".into(),
                effect: RuleEffect::Allow,
                when: BTreeMap::from([(
                    "/repo".into(),
                    ArgPredicate {
                        prefix: Some("org/".into()),
                        ..Default::default()
                    },
                )]),
            }],
            agents: BTreeMap::from([(
                "codex".into(),
                AgentPolicy {
                    rules: vec![ToolRule {
                        tool: "push".into(),
                        effect: RuleEffect::Deny,
                        when: BTreeMap::from([(
                            "/repo".into(),
                            ArgPredicate {
                                eq: Some("org/docs".into()),
                                ..Default::default()
                            },
                        )]),
                    }],
                    ..Default::default()
                },
            )]),
            ..Default::default()
        };

        assert_eq!(
            decide_with_args(ConfirmMode::Dialog, &s, &tool("push"), &args, Some("codex")).decision,
            Decision::Deny
        );
        assert_eq!(
            decide_with_args(
                ConfirmMode::Dialog,
                &s,
                &tool("push"),
                &args,
                Some("claude")
            )
            .decision,
            Decision::Allow
        );
    }
}
