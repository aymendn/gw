//! The MCP server clients see: five small tools, whatever is behind them.

use std::sync::Arc;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ElicitRequestParams,
    ElicitationAction, ElicitationSchema, ErrorData, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::{RequestContext, RoleServer};
use serde_json::{Value, json};

use crate::audit;
use crate::config::{Config, ConfirmMode};
use crate::downstream::Manager;
use crate::home::GwHome;
use crate::human::{self, Answer};
use crate::index::Index;
use crate::policy::{self, Decision};
use crate::skills;

const INSTRUCTIONS: &str = "gw is the user's private gateway to their personal services. \
Use its tools ONLY when the user's latest message starts with `gw` or `gw:`, or asks for gw or \
the gateway; otherwise never call or mention them. When asked: gw_skills, then gw_skill for the \
service involved, then gw_search and gw_call. To add or fix a service, run `gw guide` in a shell.";

#[derive(Clone)]
pub struct Gateway {
    pub home: GwHome,
    pub manager: Arc<Manager>,
}

fn tools() -> Vec<Tool> {
    let tool = |name: &'static str, description: &'static str, schema: Value, read_only: bool| {
        let Value::Object(schema) = schema else {
            unreachable!()
        };
        let mut t = Tool::new(name, description, schema);
        t.annotations = Some(ToolAnnotations::new().read_only(read_only));
        t
    };
    let text = json!({"type": "string"});
    vec![
        tool(
            "gw_skills",
            "Only when the user asks for gw. List connected services and skill names.",
            json!({"type": "object", "properties": {}}),
            true,
        ),
        tool(
            "gw_skill",
            "Read a skill: how the user wants a service used. Read it before using that service.",
            json!({"type": "object", "properties": {"name": text}, "required": ["name"]}),
            true,
        ),
        tool(
            "gw_search",
            "Find tools by keywords. Returns ids like `service.tool`. With only `service`, lists its tools.",
            json!({"type": "object", "properties": {"query": text, "service": text}}),
            true,
        ),
        tool(
            "gw_describe",
            "Get a tool's description and argument schema.",
            json!({"type": "object", "properties": {"tool": text}, "required": ["tool"]}),
            true,
        ),
        tool(
            "gw_call",
            "Call a tool. The user may be asked to approve it on screen; if they decline, stop.",
            json!({"type": "object", "properties": {
                "tool": {"type": "string", "description": "service.tool"},
                "args": {"type": "object"}
            }, "required": ["tool"]}),
            false,
        ),
    ]
}

impl ServerHandler for Gateway {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("gw", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let client = context.client_info().map_or("unknown".into(), |i| i.name);
        let args = request.arguments.unwrap_or_default();
        let result = match self.dispatch(&request.name, &args, &client, &context).await {
            Ok(result) => result,
            Err(e) => CallToolResult::error(vec![ContentBlock::text(format!("{e:#}"))]),
        };
        Ok(result.into())
    }
}

fn string<'a>(args: &'a JsonObject, key: &str) -> Option<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn text(s: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(s)])
}

/// Ask the person at this machine or, where there is no screen, through their AI client.
async fn ask(question: String, context: &RequestContext<RoleServer>) -> Answer {
    let shown = question.clone();
    let answer = tokio::task::spawn_blocking(move || human::approve(&shown)).await;
    let answer = answer.unwrap_or(Answer::Unavailable);
    let client_can_ask = context
        .client_capabilities()
        .is_some_and(|c| c.elicitation.is_some());
    if answer != Answer::Unavailable || !client_can_ask {
        return answer;
    }
    let Ok(schema) = ElicitationSchema::builder().build() else {
        return answer;
    };
    let request = ElicitRequestParams::FormElicitationParams {
        meta: None,
        message: question,
        requested_schema: schema,
    };
    match context
        .peer
        .create_elicitation(request)
        .await
        .map(|r| r.action)
    {
        Ok(ElicitationAction::Accept) => Answer::Approved,
        Ok(_) => Answer::Declined,
        Err(_) => Answer::Unavailable,
    }
}

impl Gateway {
    async fn dispatch(
        &self,
        name: &str,
        args: &JsonObject,
        client: &str,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        // Read every time, so edits apply without restarting anything.
        let config = Config::load(&self.home)?;
        let need = |key: &str| string(args, key).with_context(|| format!("`{key}` is required"));
        match name {
            "gw_skills" => Ok(text(self.overview(&config))),
            "gw_skill" => Ok(text(self.skill(&config, need("name")?)?)),
            "gw_search" => self.search(&config, string(args, "query"), string(args, "service")),
            "gw_describe" => self.describe(&config, need("tool")?).await,
            "gw_call" => {
                // Some models send the object as a JSON string.
                let call_args = match args.get("args") {
                    None | Some(Value::Null) => JsonObject::new(),
                    Some(Value::Object(o)) => o.clone(),
                    Some(Value::String(s)) if s.trim().is_empty() => JsonObject::new(),
                    Some(Value::String(s)) => {
                        serde_json::from_str(s).context("`args` must be a JSON object")?
                    }
                    Some(_) => bail!("`args` must be an object"),
                };
                self.call(&config, need("tool")?, call_args, client, context)
                    .await
            }
            other => bail!("unknown tool {other}"),
        }
    }

    fn overview(&self, config: &Config) -> String {
        let names = skills::names(&self.home);
        let mut out = String::from("Services (skill):\n");
        for (id, server) in config.enabled() {
            let skill = server.skill.as_deref().unwrap_or(id);
            let skill = if names.iter().any(|n| n == skill) {
                skill
            } else {
                "none"
            };
            out.push_str(&format!("- {id} ({skill})\n"));
        }
        if config.enabled().next().is_none() {
            out.push_str("(none set up yet)\n");
        }
        out.push_str("Skills: ");
        out.push_str(&if names.is_empty() {
            "(none)".into()
        } else {
            names.join(", ")
        });
        out
    }

    /// By skill name, or by the name of a service that uses it.
    fn skill(&self, config: &Config, name: &str) -> Result<String> {
        let exists = |n: &str| skills::names(&self.home).iter().any(|s| s == n);
        let via_service = config.servers.get(name).and_then(|s| s.skill.as_deref());
        let name = match via_service {
            Some(skill) if !exists(name) => skill,
            _ => name,
        };
        Ok(skills::load(&self.home, name)?.body)
    }

    fn search(
        &self,
        config: &Config,
        query: Option<&str>,
        service: Option<&str>,
    ) -> Result<CallToolResult> {
        if query.is_none() && service.is_none() {
            bail!("give a `query`, a `service`, or both");
        }
        let index = Index::load(&self.home);
        let limit = if query.is_some() { 10 } else { 100 };
        let hits = index.search(&self.home, config, query.unwrap_or(""), service, limit);
        let mut out = String::new();
        for (id, tool) in hits {
            let description = tool.description.as_deref().unwrap_or("");
            let line: String = description
                .lines()
                .next()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect();
            let note = match policy::decide(&config.servers[id], tool) {
                Decision::Allow => "",
                Decision::Confirm => " [asks user]",
                Decision::Deny => " [blocked]",
            };
            out.push_str(&format!("{id}.{}{note}: {line}\n", tool.name));
        }
        if out.is_empty() {
            out.push_str("No matching tools. Try other words, or `service` alone.\n");
        }
        let unindexed: Vec<&str> = config
            .enabled()
            .map(|(id, _)| id.as_str())
            .filter(|id| !index.servers.contains_key(*id))
            .collect();
        if !unindexed.is_empty() {
            out.push_str(&format!(
                "Not searchable until the user runs `gw index`: {}\n",
                unindexed.join(", ")
            ));
        }
        Ok(text(out))
    }

    /// Look a tool up, starting its server if it isn't in the index yet.
    async fn find(&self, config: &Config, tool_id: &str) -> Result<(String, Tool)> {
        let (id, name) = tool_id
            .split_once('.')
            .context("tool must look like `service.tool` (use gw_search)")?;
        config.server(id)?;
        if let Some(tool) = Index::load(&self.home).tool(id, name) {
            return Ok((id.to_owned(), tool.clone()));
        }
        self.manager.ensure_started(config, id).await?;
        let index = Index::load(&self.home);
        let tool = index
            .tool(id, name)
            .with_context(|| format!("{id} has no tool named {name} (use gw_search)"))?;
        Ok((id.to_owned(), tool.clone()))
    }

    async fn describe(&self, config: &Config, tool_id: &str) -> Result<CallToolResult> {
        let (id, tool) = self.find(config, tool_id).await?;
        let policy = match policy::decide(config.server(&id)?, &tool) {
            Decision::Allow => "runs without asking",
            Decision::Confirm => "asks the user first",
            Decision::Deny => "blocked",
        };
        Ok(text(serde_json::to_string(&json!({
            "tool": tool_id,
            "policy": policy,
            "description": tool.description,
            "args": tool.input_schema,
        }))?))
    }

    async fn call(
        &self,
        config: &Config,
        tool_id: &str,
        args: JsonObject,
        client: &str,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        let began = Instant::now();
        let mut entry = audit::Entry {
            at: audit::now(),
            client: client.to_owned(),
            tool: tool_id.to_owned(),
            args: args.keys().cloned().collect(),
            result: String::new(),
            ms: 0,
        };
        let result = self
            .checked_call(config, tool_id, args, &mut entry.result, context)
            .await;
        if entry.result.is_empty() {
            let failed = result.as_ref().map_or(true, |r| r.is_error == Some(true));
            entry.result = if failed { "error" } else { "ok" }.into();
        }
        entry.ms = began.elapsed().as_millis() as u64;
        if let Err(e) = audit::append(&self.home, &entry) {
            eprintln!("gw: audit log: {e:#}");
        }
        result
    }

    async fn checked_call(
        &self,
        config: &Config,
        tool_id: &str,
        args: JsonObject,
        outcome: &mut String,
        context: &RequestContext<RoleServer>,
    ) -> Result<CallToolResult> {
        let (id, tool) = self.find(config, tool_id).await?;
        match policy::decide(config.server(&id)?, &tool) {
            Decision::Allow => {}
            Decision::Deny => {
                *outcome = "denied".into();
                bail!("{tool_id} is blocked by the user's config. Don't work around it.");
            }
            Decision::Confirm => {
                let answer = match config.confirm {
                    ConfirmMode::Off => Answer::Approved,
                    ConfirmMode::Deny => {
                        *outcome = "denied".into();
                        bail!("This gateway is set to read-only, so nothing ran.");
                    }
                    ConfirmMode::Dialog => {
                        let args = serde_json::to_string_pretty(&args)?;
                        ask(policy::question(tool_id, &args), context).await
                    }
                };
                let refusal = match answer {
                    Answer::Approved => None,
                    Answer::Declined => Some((
                        "declined",
                        "The user declined this call. Stop and ask them what they want.",
                    )),
                    Answer::TimedOut => Some((
                        "no-answer",
                        "The user didn't respond to the approval prompt, so nothing ran. Tell them.",
                    )),
                    Answer::Unavailable => Some((
                        "no-answer",
                        "This needs the user's approval, but there is no screen to ask on, so nothing ran.",
                    )),
                };
                if let Some((label, message)) = refusal {
                    *outcome = label.into();
                    bail!("{message}");
                }
            }
        }
        self.manager.call(config, &id, &tool.name, args).await
    }
}
