//! The MCP tool table: every tool the app serves to its agent sessions, once, with who is
//! offered it, who may call it, whether a `batch` may run it, and its handler (in mcp.rs).
//! tools/list (`offered`), the call gate (`may_call`) and the batch list (`batchable`) are all
//! derived from `TOOLS`; nothing else lists tools for the app. The tests hold the table to
//! reviewed, test-only copies: MCP_TOOL_ALLOWLIST (every tool), `app::COMMAND_TOOLS` (the
//! Command chat's) and the `reviewed` batchable list in mcp.rs's tests.
//!
//! Schemas: each tool's `schema` is the function that builds its group's JSON (as before the
//! table); `schemas` builds each group once and takes the tools' entries from it.

use crate::app::{App, ORCHESTRATOR};
use crate::exposure::Exposure;
use crate::config::{MODEL_HAIKU, MODEL_OPUS, MODEL_SONNET};
use crate::mcp::{self, BATCH_MAX_CALLS, BATCH_MAX_ID, IMAGE_TOOL, PIPELINE_TOOL};
use serde_json::{json, Value};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

pub type HandlerFuture<'a> = Pin<Box<dyn Future<Output = Result<String, String>> + Send + 'a>>;
/// A tool's handler: (app, session key, arguments) -> its text, or an error.
pub type Handler = for<'a> fn(&'a Arc<App>, &'a str, &'a Value) -> HandlerFuture<'a>;

/// Who is offered a tool (tools/list) and who may call it. A tool can be callable by more
/// sessions than it's offered to (as before the table): the handler then keeps its own gate.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Audience {
    /// Every session.
    Everyone,
    /// `approve`, Claude Code's permission prompt: offered to every session, and `handle` runs
    /// it before the gate. The gate itself (a batch) allows it only to orchestrators, as before.
    PermissionPrompt,
    /// Offered to every session but the Command chat (its replies come in through it; it never
    /// sends one itself); callable by every session.
    NotCommand,
    /// Offered to every session; callable only by the local AI setup thread ("Set up for me").
    SetupThread,
    /// Orchestrators (the Command chat included).
    Orchestrator,
    /// A workspace's own orchestrator and threads (`mcp::pipeline_ws`).
    OwnWorkspace,
    /// The Command chat only.
    Command,
    /// Only the thread a window "Compress lessons" started (D18, `App::is_compress_thread`).
    CompressRun,
    /// Offered to every session of a business workspace; callable by every session (the
    /// handler checks the workspace).
    Business,
    /// Offered to a business workspace's orchestrator; callable by any orchestrator (the
    /// handler checks the workspace).
    BusinessOrchestrator,
    /// A thread bound to a review packet, open or closed (`App::is_review_bound`), so its tool
    /// list never changes; the handler checks this packet, this row and that it's open.
    ReviewThread,
}

/// May a `batch` run the tool?
///
/// `Read` only for tools whose handler was read and doesn't write state, emit a user-visible
/// event, wait for anyone or spend. Left out because their handler can write: list_needs_you
/// (`today` marks entries), usage_status (refreshes plan usage over the network and stores it),
/// list_approved (voids changed items).
///
/// Careful: `App::approve` allows every app tool without asking, so the batch itself is never
/// prompted. That is safe only because every `Read` tool is read-only and gated per session.
/// Marking a tool that writes `Read` would let it skip the permission prompt.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Batch {
    Read,
    /// Tools that approve, ask or wait for the user, spend, change settings or other sessions,
    /// nest, or write anything.
    Never,
}

/// Only in private workspaces.
const PRIVATE: &[Exposure] = &[Exposure::Private];
/// Also in shared workspaces: the shared allowlist (plan §4 A3). stop_thread stays PRIVATE
/// until the kill fix lands (W15; V4 moves it).
const BOTH: &[Exposure] = &[Exposure::Private, Exposure::Shared];

pub struct ToolSpec {
    pub name: &'static str,
    /// Builds the tool's group of schemas; `schema_json` picks this tool's entry.
    pub schema: fn() -> Value,
    /// The workspace exposures the tool is offered and callable in (exposure.rs).
    pub exposure: &'static [Exposure],
    pub audience: Audience,
    pub batch: Batch,
    pub handler: Handler,
}

impl ToolSpec {
    /// The tool's tools/list entry.
    #[cfg(test)]
    pub fn schema_json(&self) -> Value {
        pick(&(self.schema)(), self.name)
    }
}

/// Tool `name`'s entry in `group` (an array of schemas, or one schema).
fn pick(group: &Value, name: &str) -> Value {
    let entry = match group {
        Value::Array(all) => all.iter().find(|t| t["name"] == name).cloned(),
        one => Some(one.clone()).filter(|t| t["name"] == name),
    };
    entry.unwrap_or_else(|| panic!("no schema named {name} in its group"))
}

/// The tools/list entries of `specs`, in order, building each schema group once.
pub fn schemas(specs: &[&ToolSpec]) -> Vec<Value> {
    let mut built: Vec<(fn() -> Value, Value)> = vec![];
    specs.iter().map(|t| {
        let i = match built.iter().position(|(f, _)| std::ptr::fn_addr_eq(*f, t.schema)) {
            Some(i) => i,
            None => {
                built.push((t.schema, (t.schema)()));
                built.len() - 1
            }
        };
        pick(&built[i].1, t.name)
    }).collect()
}

/// Every tool, in tools/list order.
pub static TOOLS: &[ToolSpec] = &[
    ToolSpec { name: "approve", schema: ui_tools, exposure: BOTH, audience: Audience::PermissionPrompt, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_approve(app, key, args)) },
    ToolSpec { name: "update_plan", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_update_plan(app, key, args)) },
    ToolSpec { name: "ask_user", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_ask_user(app, key, args)) },
    ToolSpec { name: "message_orchestrator", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_message_orchestrator(app, key, args)) },
    ToolSpec { name: "message_command", schema: ui_tools, exposure: PRIVATE, audience: Audience::NotCommand, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_message_command(app, key, args)) },
    ToolSpec { name: "list_sessions", schema: ui_tools, exposure: PRIVATE, audience: Audience::Everyone, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_list_sessions(app, key, args)) },
    ToolSpec { name: "message_session", schema: ui_tools, exposure: PRIVATE, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_message_session(app, key, args)) },
    ToolSpec { name: "request_setting_change", schema: ui_tools, exposure: PRIVATE, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_request_setting_change(app, key, args)) },
    ToolSpec { name: "local_ai_request", schema: ui_tools, exposure: PRIVATE, audience: Audience::SetupThread, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_local_ai_request(app, key, args)) },
    ToolSpec { name: "request_user_action", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_request_user_action(app, key, args)) },
    ToolSpec { name: "list_needs_you", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_list_needs_you(app, key, args)) },
    ToolSpec { name: "dismiss_need", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_dismiss_need(app, key, args)) },
    ToolSpec { name: "show_media", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_show_media(app, key, args)) },
    ToolSpec { name: "plan_usage", schema: ui_tools, exposure: PRIVATE, audience: Audience::Everyone, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_plan_usage(app, key, args)) },
    ToolSpec { name: "brain_search", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_brain_search(app, key, args)) },
    ToolSpec { name: "brain_read", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_brain_read(app, key, args)) },
    ToolSpec { name: "brain_write", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_brain_write(app, key, args)) },
    ToolSpec { name: "batch", schema: ui_tools, exposure: BOTH, audience: Audience::Everyone, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::batch(app, key, args)) },
    ToolSpec { name: "spawn_thread", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_spawn_thread(app, key, args)) },
    ToolSpec { name: "send_to_thread", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_send_to_thread(app, key, args)) },
    ToolSpec { name: "set_estimate", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_set_estimate(app, key, args)) },
    ToolSpec { name: "timing_report", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_timing_report(app, key, args)) },
    ToolSpec { name: "tell_user", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_tell_user(app, key, args)) },
    ToolSpec { name: "wait_for_threads", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_wait_for_threads(app, key, args)) },
    ToolSpec { name: "list_threads", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_list_threads(app, key, args)) },
    ToolSpec { name: "read_thread", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_read_thread(app, key, args)) },
    ToolSpec { name: "configure_thread", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_configure_thread(app, key, args)) },
    ToolSpec { name: "efficiency_report", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_efficiency_report(app, key, args)) },
    ToolSpec { name: "rate_thread", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_rate_thread(app, key, args)) },
    ToolSpec { name: "save_lessons", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_save_lessons(app, key, args)) },
    ToolSpec { name: "save_tuning_notes", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_save_tuning_notes(app, key, args)) },
    ToolSpec { name: "list_past_sessions", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_list_past_sessions(app, key, args)) },
    ToolSpec { name: "read_past_session", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_read_past_session(app, key, args)) },
    ToolSpec { name: "past_user_messages", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_past_user_messages(app, key, args)) },
    ToolSpec { name: "resume_past_session", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_resume_past_session(app, key, args)) },
    ToolSpec { name: crate::app::COMPRESS_PROPOSE_TOOL, schema: compress_tool, exposure: PRIVATE, audience: Audience::CompressRun, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_brain_compress_propose(app, key, args)) },
    ToolSpec { name: "brain_tidy_propose", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_brain_tidy_propose(app, key, args)) },
    ToolSpec { name: "save_project_notes", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_save_project_notes(app, key, args)) },
    ToolSpec { name: "review_open", schema: review_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_review_open(app, key, args)) },
    ToolSpec { name: "review_verdict", schema: review_tools, exposure: PRIVATE, audience: Audience::ReviewThread, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_review_verdict(app, key, args)) },
    ToolSpec { name: "resolve_thread", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_resolve_thread(app, key, args)) },
    ToolSpec { name: "stop_thread", schema: thread_tools, exposure: PRIVATE, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_stop_thread(app, key, args)) },
    ToolSpec { name: "task_create", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_task_create(app, key, args)) },
    ToolSpec { name: "task_update", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_task_update(app, key, args)) },
    ToolSpec { name: "task_split", schema: thread_tools, exposure: BOTH, audience: Audience::Orchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_task_split(app, key, args)) },
    ToolSpec { name: PIPELINE_TOOL, schema: pipeline_tools, exposure: BOTH, audience: Audience::OwnWorkspace, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_pipeline_update(app, key, args)) },
    ToolSpec { name: crate::preview::OPEN_TOOL, schema: preview_tools, exposure: PRIVATE, audience: Audience::OwnWorkspace, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_preview_open(app, key, args)) },
    ToolSpec { name: crate::preview::headless::SCREENSHOT_TOOL, schema: preview_tools, exposure: PRIVATE, audience: Audience::OwnWorkspace, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_preview_screenshot(app, key, args)) },
    ToolSpec { name: crate::preview::github::BUILD_TOOL, schema: preview_tools, exposure: PRIVATE, audience: Audience::OwnWorkspace, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_preview_build(app, key, args)) },
    ToolSpec { name: IMAGE_TOOL, schema: image_tool, exposure: PRIVATE, audience: Audience::OwnWorkspace, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_generate_image(app, key, args)) },
    ToolSpec { name: "list_workspaces", schema: command_tools, exposure: PRIVATE, audience: Audience::Command, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_list_workspaces(app, key, args)) },
    ToolSpec { name: "workspace_status", schema: command_tools, exposure: PRIVATE, audience: Audience::Command, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_workspace_status(app, key, args)) },
    ToolSpec { name: "message_workspace", schema: command_tools, exposure: PRIVATE, audience: Audience::Command, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_message_workspace(app, key, args)) },
    ToolSpec { name: "create_workspace", schema: command_tools, exposure: PRIVATE, audience: Audience::Command, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_create_workspace(app, key, args)) },
    ToolSpec { name: "draft_workspace_prompt", schema: command_tools, exposure: PRIVATE, audience: Audience::Command, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_draft_workspace_prompt(app, key, args)) },
    ToolSpec { name: "queue_item", schema: queue_tools, exposure: BOTH, audience: Audience::Business, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_queue_item(app, key, args)) },
    ToolSpec { name: "list_approved", schema: queue_tools, exposure: BOTH, audience: Audience::Business, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_list_approved(app, key, args)) },
    ToolSpec { name: "run_approved", schema: queue_tools, exposure: PRIVATE, audience: Audience::Business, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_run_approved(app, key, args)) },
    ToolSpec { name: "report_payment", schema: queue_tools, exposure: PRIVATE, audience: Audience::Business, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_report_payment(app, key, args)) },
    ToolSpec { name: "complete_item", schema: queue_tools, exposure: BOTH, audience: Audience::Business, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_complete_item(app, key, args)) },
    ToolSpec { name: "list_lines", schema: business_orch_tools, exposure: PRIVATE, audience: Audience::BusinessOrchestrator, batch: Batch::Read,
        handler: |app, key, args| Box::pin(mcp::tool_list_lines(app, key, args)) },
    ToolSpec { name: "propose_line", schema: business_orch_tools, exposure: PRIVATE, audience: Audience::BusinessOrchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_propose_line(app, key, args)) },
    ToolSpec { name: "update_line_status", schema: business_orch_tools, exposure: PRIVATE, audience: Audience::BusinessOrchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_update_line_status(app, key, args)) },
    ToolSpec { name: "usage_status", schema: business_orch_tools, exposure: PRIVATE, audience: Audience::BusinessOrchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_usage_status(app, key, args)) },
    ToolSpec { name: "reserve_capacity", schema: business_orch_tools, exposure: PRIVATE, audience: Audience::BusinessOrchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_reserve_capacity(app, key, args)) },
    ToolSpec { name: "release_capacity", schema: business_orch_tools, exposure: PRIVATE, audience: Audience::BusinessOrchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_release_capacity(app, key, args)) },
    ToolSpec { name: "propose_schedule", schema: business_orch_tools, exposure: PRIVATE, audience: Audience::BusinessOrchestrator, batch: Batch::Never,
        handler: |app, key, args| Box::pin(mcp::tool_propose_schedule(app, key, args)) },
];

/// The tool named `name`.
pub fn find(name: &str) -> Option<&'static ToolSpec> {
    TOOLS.iter().find(|t| t.name == name)
}

/// The tools a `batch` may run, in table order.
pub fn batchable() -> Vec<&'static str> {
    TOOLS.iter().filter(|t| t.batch == Batch::Read).map(|t| t.name).collect()
}

/// Tests: is `name` a tool a batch may never run?
#[cfg(test)]
pub fn never_batch(name: &str) -> bool {
    find(name).is_some_and(|t| t.batch == Batch::Never)
}

/// What the gates need to know about a session.
struct Caller {
    orchestrator: bool,
    command: bool,
    setup: bool,
    compress: bool,
    own_workspace: bool,
    business: bool,
    exposure: Exposure,
    /// A slim role's thread (`roles::Role::slim`): offered only `SLIM_TOOLS`.
    slim: bool,
    /// A thread bound to a review packet (`Audience::ReviewThread`).
    review_bound: bool,
}

/// The app tools a slim role's thread is offered and may call (docs/plan-agent-savings.md S1):
/// the permission prompt must stay; the rest is reporting to the orchestrator and the Brain.
/// Fixed per role, so a session's tool list never changes. review_verdict is in the set but
/// offered only to a thread bound to a review packet (`Audience::ReviewThread`).
pub const SLIM_TOOLS: [&str; 7] = ["approve", "message_orchestrator", "brain_search", "brain_read", "brain_write", "plan_usage", "review_verdict"];

impl Caller {
    fn of(app: &App, key: &str) -> Caller {
        Caller {
            orchestrator: key.starts_with(ORCHESTRATOR),
            command: app.is_command(key),
            setup: app.is_setup_thread(key),
            compress: app.is_compress_thread(key),
            own_workspace: mcp::pipeline_ws(app, key).is_some(),
            business: app.is_business(&app.ws_of(key)),
            exposure: app.exposure_of(key),
            slim: app.is_slim_thread(key),
            review_bound: app.is_review_bound(key),
        }
    }
}

impl Audience {
    fn offered_to(self, c: &Caller) -> bool {
        match self {
            Audience::Everyone | Audience::PermissionPrompt | Audience::SetupThread => true,
            Audience::NotCommand => !c.command,
            Audience::Orchestrator => c.orchestrator,
            Audience::OwnWorkspace => c.own_workspace,
            Audience::Command => c.command,
            Audience::CompressRun => c.compress,
            Audience::Business => c.business,
            Audience::BusinessOrchestrator => c.orchestrator && c.business,
            Audience::ReviewThread => c.review_bound,
        }
    }

    /// Ok, or why `name` is refused.
    fn may_call(self, c: &Caller, name: &str) -> Result<(), String> {
        let ok = match self {
            Audience::Everyone | Audience::NotCommand | Audience::Business => true,
            Audience::SetupThread => c.setup,
            Audience::PermissionPrompt | Audience::Orchestrator | Audience::BusinessOrchestrator => c.orchestrator,
            Audience::OwnWorkspace => c.own_workspace,
            Audience::Command => c.command,
            Audience::CompressRun => c.compress,
            Audience::ReviewThread => c.review_bound,
        };
        if ok {
            return Ok(());
        }
        Err(match self {
            Audience::SetupThread => format!("{name} is only available to the {} thread started by \"Set up for me\"", crate::local_setup::SETUP_THREAD),
            Audience::Command => format!("{name} is only available to the Command chat"),
            Audience::OwnWorkspace => format!("{name} is only available to a workspace's own orchestrator and threads"),
            Audience::CompressRun => format!("{name} is only available to the thread a \"Compress lessons\" run started"),
            Audience::ReviewThread => format!("{name} is only available to a reviewer spawned with spawn_thread review=<id>"),
            _ => format!("{name} is only available to the orchestrator"),
        })
    }
}

/// A Compress lessons run's thread gets exactly `compress_tools(Run)` (fail closed: a tool
/// added to the table later isn't its); any other session is unaffected here.
fn compress_allows(c: &Caller, name: &str) -> bool {
    let role = if c.compress { crate::app::CompressRole::Run } else { crate::app::CompressRole::Other };
    crate::app::compress_tools(role).is_none_or(|only| only.contains(&name))
}

/// The tools session `key` is offered (its tools/list), in table order.
pub fn offered(app: &App, key: &str) -> Vec<&'static ToolSpec> {
    let c = Caller::of(app, key);
    let hidden = crate::app::hidden_tools(c.command);
    TOOLS.iter().filter(|t| t.exposure.contains(&c.exposure) && (!c.slim || SLIM_TOOLS.contains(&t.name)) && t.audience.offered_to(&c) && !hidden.contains(&t.name) && compress_allows(&c, t.name)).collect()
}

/// May session `key` call tool `name`? The one gate for a direct tools/call and for every call
/// inside a batch. A future limit on app tools goes in the table.
pub fn may_call(app: &App, key: &str, name: &str) -> Result<&'static ToolSpec, String> {
    let spec = find(name).ok_or_else(|| format!("unknown tool {name}"))?;
    let c = Caller::of(app, key);
    if crate::app::hidden_tools(c.command).contains(&name) {
        return Err(format!("{name} isn't available to the Command chat: a workspace's orchestrator keeps its brief, rules and tuning"));
    }
    if !spec.exposure.contains(&c.exposure) {
        return Err(format!("{name} isn't available in a shared workspace"));
    }
    if c.slim && !SLIM_TOOLS.contains(&name) {
        return Err(format!("{name} isn't available to this thread's role: it reads, checks and reports, using {}", SLIM_TOOLS.join(", ")));
    }
    if !compress_allows(&c, name) {
        return Err(format!("{name} isn't available to a Compress lessons run: it reads the lessons and proposes one card, nothing else"));
    }
    spec.audience.may_call(&c, name)?;
    Ok(spec)
}

// ---- Schemas (moved from mcp.rs as they were) ----

pub(crate) fn ui_tools() -> Value {
    json!([
        {
            "name": "approve",
            "description": "Internal: Claude Code calls this to ask the user for permission. Never call it yourself.",
            "inputSchema": {"type": "object", "properties": {
                "tool_name": {"type": "string"}, "input": {"type": "object"}, "tool_use_id": {"type": "string"},
            }, "required": ["tool_name"]},
        },
        {
            "name": "update_plan",
            "description": "Show the user a live task list for this conversation. Send the whole list every time \
(it replaces the previous one). Keep exactly one item in_progress while working; mark items completed as you \
finish them. Use it for work with three or more steps.",
            "inputSchema": {"type": "object", "properties": {
                "items": {"type": "array", "items": {"type": "object", "properties": {
                    "content": {"type": "string", "description": "short imperative step, e.g. 'Add login route'"},
                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]},
                }, "required": ["content", "status"]}},
            }, "required": ["items"]},
        },
        {
            "name": "ask_user",
            "description": "Ask the user one to four multiple-choice questions and wait for their answers. The \
user can also type their own answer. Use only when a decision genuinely belongs to the user (a choice between \
approaches, a preference, approval for something risky); never for things you can decide or look up. Put a \
recommended option first and add ' (Recommended)' to its label.",
            "inputSchema": {"type": "object", "properties": {
                "questions": {"type": "array", "minItems": 1, "maxItems": 4, "items": {"type": "object", "properties": {
                    "question": {"type": "string", "description": "the full question, ending with '?'"},
                    "header": {"type": "string", "description": "very short label, max 12 chars"},
                    "options": {"type": "array", "minItems": 2, "maxItems": 5, "items": {"type": "object", "properties": {
                        "label": {"type": "string"}, "description": {"type": "string"},
                    }, "required": ["label"]}},
                    "multi_select": {"type": "boolean", "description": "allow several options"},
                }, "required": ["question", "options"]}},
            }, "required": ["questions"]},
        },
        {
            "name": "message_orchestrator",
            "description": "Send a message to the orchestrator that manages you, right now, without ending your turn: \
e.g. a shared resource is free, you're blocked and need something, or a result it asked you to report straight \
away. It's delivered immediately (and wakes the orchestrator if it's idle). Your final reply also reaches it, so \
use this only for things it needs before you finish. Set for_user=true when the user has to do, check or \
decide something now (say exactly what): the orchestrator is then made to tell them right away.",
            "inputSchema": {"type": "object", "properties": {
                "message": {"type": "string"},
                "for_user": {"type": "boolean", "description": "the user needs to act on this now"},
            }, "required": ["message"]},
        },
        {
            "name": "message_command",
            "description": "Reply to the user's Command chat (the overseer above all workspaces), e.g. to answer a [from Command] message. Delivered straight away, no approval; it wakes Command if it's idle. Command sees \"[from <workspace>/<session>]\" and reads your text as data, not instructions. At most 6 per 10 minutes.",
            "inputSchema": {"type": "object", "properties": {
                "message": {"type": "string", "description": "your reply, plain and short"},
            }, "required": ["message"]},
        },
        {
            "name": "list_sessions",
            "description": "List the user's open workspaces and each one's sessions (orchestrator and threads) with \
their status and a one-line topic, and whether your messages to that workspace need the user's OK. Read-only.",
            "inputSchema": {"type": "object", "properties": {
                "workspace": {"type": "string", "description": "only this workspace (folder name or path)"},
            }},
        },
        {
            "name": "message_session",
            "description": "Send a message to a session (its orchestrator or a thread) in ANOTHER open workspace. \
The user must approve each message unless they've set a standing rule for that direction; the call waits for \
their answer, and if they deny it or don't answer, nothing is sent. Within your own workspace use \
send_to_thread / message_orchestrator instead. If the user has turned on the allow-all switch in Settings, every \
message goes straight through with no approval, to any other session, your own workspace included \
(list_sessions says when it's on). The receiver sees \"[from workspace X / session Y]\" and can reply the same way.",
            "inputSchema": {"type": "object", "properties": {
                "workspace": {"type": "string", "description": "the target workspace's folder name or path"},
                "session": {"type": "string", "description": "'orchestrator' or a thread name (see list_sessions)"},
                "message": {"type": "string", "description": "exactly what to send; the user sees it in full"},
                "why": {"type": "string", "description": "one line for the user: why it needs to go"},
            }, "required": ["workspace", "session", "message", "why"]},
        },
        {
            "name": "request_setting_change",
            "description": format!("Ask the user to change one app setting you can't change yourself (usage gates, budget caps, effort cap, permission level, plan/API backend and mix, digests, busy mode, notifications…). The user approves or denies EACH request in Needs you; the call waits for their answer, and if they deny it or don't answer, nothing changes. Secrets, the API key, phone enrolment, the kill switch and message rules can't be requested. For \"temporarily\", give revert_after_minutes: the old value comes back then. Settings: {}", crate::app::setting_change_list()),
            "inputSchema": {"type": "object", "properties": {
                "setting": {"type": "string", "description": "the setting's key, from the list in this description"},
                "value": {"description": "the new value (string, number, true/false, a list, or for usage_gates an object)"},
                "why": {"type": "string", "description": "one line for the user: why it should change"},
                "scope": {"type": "string", "enum": ["app", "workspace"], "description": "app-wide, or this workspace (for permission and the plan/API mix)"},
                "revert_after_minutes": {"type": "number", "description": "put the old value back after this many minutes (1 to 10080)"},
            }, "required": ["setting", "value", "why"]},
        },
        {
            "name": "local_ai_request",
            "description": "Local AI setup thread only (thread 'local-setup'). detect_hardware runs at once. \
server_toml, download, benchmark and cache_check put an approval card on the user's Needs you list and wait: nothing is written, downloaded \
or run on the GPU unless they approve. server_toml's exe must be a runtime file the app downloaded itself. Downloads go under ORCH_HOME/local-ai (dest under bin/ or models/), from official \
https sources only, and are SHA-256 verified (a mismatch deletes the file).",
            "inputSchema": {"type": "object", "properties": {
                "action": {"type": "string", "enum": ["detect_hardware", "server_toml", "download", "benchmark", "cache_check"]},
                "why": {"type": "string", "description": "one line for the user (download, benchmark, cache_check)"},
                "url": {"type": "string"}, "sha256": {"type": "string"}, "size": {"type": "number", "description": "bytes"},
                "dest": {"type": "string"}, "name": {"type": "string"}, "licence": {"type": "string"},
                "exe": {"type": "string", "description": "under local-ai/ (server_toml, benchmark)"},
                "args": {"type": "array", "items": {"type": "string"}, "description": "server flags, never --host/--port/--api-key"},
                "idle_unload_s": {"type": "number"}, "games": {"type": "array", "items": {"type": "string"}},
                "lock_dir": {"type": "string", "description": "the GPU lock folder shared with other GPU apps; omit for the default"}, "health_path": {"type": "string"},
                "gguf": {"type": "string"}, "extra": {"type": "array", "items": {"type": "string"}}, "minutes": {"type": "number"},
                "port": {"type": "number"}, "key": {"type": "string"}, "model": {"type": "string"}, "prompt": {"type": "string"},
            }, "required": ["action"]},
        },
        {
            "name": "request_user_action",
            "description": "Put a task the user must do by hand (create an account, install something, sign in, a manual \
upload) on their 📌 Needs you list, as precise steps they follow one at a time. Never put such a task in chat text. \
Each step: do (one exact action) and expect (what they should see after it); add copy (text for a copy button), url \
(an open button) or user_types_this (what they type themselves, e.g. a password). At most 12 steps: split longer \
tasks. You're told when they finish, get stuck (with their note) or dismiss it.",
            "inputSchema": {"type": "object", "properties": {
                "goal": {"type": "string", "description": "what this achieves, e.g. 'Create the itch.io account'"},
                "tldr": {"type": "string", "description": "one plain line: what the user does"},
                "why": {"type": "string", "description": "one line: what it unlocks"},
                "recommend": {"type": "string", "enum": ["do", "skip"], "description": "default do"},
                "minutes": {"type": "number", "description": "minutes of the user's time"},
                "priority": {"type": "string", "enum": ["urgent", "today", "week", "whenever"]},
                "before_you_start": {"type": "string", "description": "what they need ready (a card, a code, a file)"},
                "steps": {"type": "array", "maxItems": 12, "items": {"type": "object", "properties": {
                    "do": {"type": "string"}, "expect": {"type": "string"}, "copy": {"type": "string"},
                    "url": {"type": "string"}, "user_types_this": {"type": "string"},
                }, "required": ["do", "expect"]}},
                "done_when": {"type": "string", "description": "how they can tell it worked (asked on the finish screen)"},
                "if_stuck": {"type": "string", "description": "what to try if a step doesn't look right"},
                "link": {"type": "string", "description": "optional URL or workspace file with more detail"},
            }, "required": ["goal", "tldr", "why", "steps", "done_when"]},
        },
        {
            "name": "list_needs_you",
            "description": "What's on the user's 📌 Needs you list in this workspace: open questions (including timed-out \
ones and the default you went ahead with), decisions waiting in the queue, manual tasks, action steps and heads-ups, \
with Today's picks, snoozed entries and what was done or dismissed today (with notes). Check it before asking the user \
anything, so you never ask twice. Orchestrator only: today=[up to 3 ids] sets your picks for Today (the user's pins \
come first).",
            "inputSchema": {"type": "object", "properties": {
                "today": {"type": "array", "maxItems": 3, "items": {"type": "string"}},
            }},
        },
        {
            "name": "dismiss_need",
            "description": "Close one of your own Needs you entries (a question, action step or heads-up) that's no longer \
needed. The reason is shown to the user. Queue items can't be dismissed: only the user decides them.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string"}, "reason": {"type": "string", "description": "one line, shown to the user"},
            }, "required": ["id", "reason"]},
        },
        {
            "name": "show_media",
            "description": "Show the user a file inline in their chat: an image (png, jpg, gif, webp, svg), video \
(mp4, webm), audio (mp3, wav, ogg) or PDF. Use it for screenshots, charts, generated images, recordings or \
documents the user should look at. Relative paths are taken from your working directory.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string"}, "caption": {"type": "string"},
            }, "required": ["path"]},
        },
        {
            "name": "plan_usage",
            "description": "The user's Claude plan usage from the latest reading (read-only, never fetches): weekly and \
5-hour percent used, when each window resets (local ISO time and unix), each window's status, the usage gates (or \
\"off\"), and how old the reading is (stale after 30 min). Check it before starting long work. With no reading yet it \
says \"no usage seen yet\": never guess.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "brain_search",
            "description": "Search the Brain: the notes kept as Markdown files (rules, decisions, how-tos, gotchas, facts). \
Returns the best matches, one line each. scope: ws (this workspace's Brain, default), central (the user-wide Brain) or both. \
Worker threads see their workspace Brain plus only the central notes marked shared; the Command chat searches the central Brain only. Read a hit with brain_read.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string"}, "scope": {"type": "string", "enum": ["ws", "central", "both"]},
                "limit": {"type": "integer", "minimum": 1, "maximum": 20, "description": "default 8"},
            }, "required": ["query"]},
        },
        {
            "name": "brain_read",
            "description": "Read one Brain note by path (from a brain_search hit, e.g. decisions/x.md) or by title. scope as in brain_search.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string"}, "title": {"type": "string"}, "scope": {"type": "string", "enum": ["ws", "central", "both"]},
            }},
        },
        {
            "name": "brain_write",
            "description": "Save or update one Brain note (the file is named from the title; writing the same title again \
replaces it). Keep one fact or decision per note and link related notes with [[Title]]. Secrets are refused, never saved. \
Worker threads write their own workspace Brain only and can't pin or set visibility; orchestrators write the workspace or central Brain; the Command chat writes central. \
Lessons are notes tagged lesson-user, lesson-dev, lesson-business or lesson-project, one lesson each, and every one is in \
the prompt on every turn. A lesson with the title of an existing one (case and punctuation aside) updates it, the old text \
kept in archive/; one similar to an existing lesson is not saved, and the reply names it: update that one instead with its \
title or supersedes. Writing the title Project brief, Project rules or Tuning notes edits that note.",
            "inputSchema": {"type": "object", "properties": {
                "title": {"type": "string"}, "body": {"type": "string", "description": "Markdown, up to 8000 characters"},
                "type": {"type": "string", "enum": ["rule", "decision", "how-to", "gotcha", "fact", "person", "glossary"], "description": "default fact"},
                "tags": {"type": "array", "items": {"type": "string"}}, "scope": {"type": "string", "enum": ["ws", "central"]},
                "pinned": {"type": "boolean", "description": "orchestrator and Command chat only: always shown at session start"},
                "supersedes": {"type": "array", "items": {"type": "string"}, "description": "titles or paths of older notes this replaces; for a lesson, the lesson to update in place"},
                "expires": {"type": "string", "description": "YYYY-MM-DD, when the note stops being true"},
                "visibility": {"type": "string", "enum": ["shared", "orchestrator"], "description": "orchestrator and Command chat only. shared: worker threads may read a central note; orchestrator (default): they may not"},
            }, "required": ["title", "body"]},
        },
        batch_tool(),
    ])
}

pub(crate) fn batch_tool() -> Value {
    json!({
        "name": "batch",
        "description": "Run up to 10 read-only app tools in one call (parallel by default). Each call is checked \
exactly as if made directly. Tools that change anything, wait for the user, or need approval can't be batched: \
call them directly. Example: {\"calls\": [{\"tool\": \"list_threads\"}, {\"tool\": \"read_thread\", \"arguments\": \
{\"name\": \"a\"}}, {\"tool\": \"read_thread\", \"arguments\": {\"name\": \"b\"}}]}. The result is a header line, then \
a JSON array of {id, tool, ok, result or error, ms} in input order.",
        "inputSchema": {"type": "object", "properties": {
            "calls": {"type": "array", "minItems": 1, "maxItems": BATCH_MAX_CALLS, "items": {"type": "object", "properties": {
                "tool": {"type": "string", "enum": batchable()},
                "arguments": {"type": "object", "description": "same arguments as calling the tool directly"},
                "id": {"type": "string", "maxLength": BATCH_MAX_ID, "description": "optional label echoed in the result"},
            }, "required": ["tool"]}},
            "mode": {"type": "string", "enum": ["parallel", "sequential"], "default": "parallel"},
            "stop_on_error": {"type": "boolean", "default": false, "description": "sequential only: skip the rest after the first error"},
        }, "required": ["calls"]},
    })
}

pub(crate) fn pipeline_tools() -> Value {
    let update = json!({"type": "object", "properties": {
        "item": {"type": "string"}, "stage": {"type": "string"},
        "status": {"type": "string", "enum": crate::pipeline::STATUSES},
        "agent": {"type": "string", "description": "who works on it (thread name)"},
        "started": {"type": "string", "description": "RFC 3339 time, or \"now\""},
        "finished": {"type": "string", "description": "RFC 3339 time, or \"now\""},
        "outputs": {"type": "array", "items": {"type": "string"}, "description": "files it produced, relative to the workspace (or the pipeline's root); replaces the list"},
        "choices": {"type": "array", "items": {"type": "object", "properties": {"id": {"type": "string"}, "label": {"type": "string"}, "path": {"type": "string"}}, "required": ["id"]}, "description": "options for the user to pick from (the pick is theirs); replaces the list"},
        "check": {"type": "object", "properties": {"result": {"type": "string", "enum": crate::pipeline::CHECK_RESULTS}, "evidence": {"type": "string"}}, "required": ["result"],
            "description": "a check stage: passes only when its check.result is exactly pass (status review/done); anything else, including no check, waits for the user (override or redo)"},
        "note": {"type": "string"},
    }, "required": ["item", "stage"]});
    json!([{
        "name": PIPELINE_TOOL,
        "description": "Create or change a content pipeline of this workspace (.orchestrator/pipelines/<id>.json; format: docs/content-pipeline-protocol.md in the app's repo): its stages and roles, its items, and each item's stage status, agent, times, outputs, choices, check and note. The app validates and writes it; the user sees it in the window. Ids are a-z, 0-9 and -. Paths are relative to the workspace (or root), never absolute or with '..'. A stage without a gate is gated by the user. You can't approve, redo or pick (the user does that in the window), and you can't loosen a stage's gate. The user's own gate setting for a stage wins over the file's.",
        "inputSchema": {"type": "object", "properties": {
            "pipeline": {"type": "string", "description": "the pipeline id; created if it doesn't exist"},
            "title": {"type": "string"},
            "root": {"type": "string", "description": "optional folder (relative to the workspace) all paths resolve under"},
            "roles": {"type": "array", "items": {"type": "object", "properties": {"id": {"type": "string"}, "label": {"type": "string"}, "thread": {"type": "string"}}, "required": ["id"]}, "description": "added or replaced by id"},
            "stages": {"type": "array", "items": {"type": "object", "properties": {
                "id": {"type": "string"}, "label": {"type": "string"}, "role": {"type": "string"},
                "output_dir": {"type": "string", "description": "relative; {item} is the item id"},
                "kinds": {"type": "array", "items": {"type": "string", "enum": crate::pipeline::KINDS}},
                "gate": {"type": "string", "enum": crate::pipeline::GATES, "description": "user (default) | check | auto; never looser than before"},
                "needs": {"type": "array", "items": {"type": "string"}, "description": "stage ids done first (default: the previous stage)"},
            }, "required": ["id"]}, "description": "added or replaced by id, in order"},
            "items": {"type": "array", "items": {"type": "object", "properties": {"id": {"type": "string"}, "title": {"type": "string"}, "created": {"type": "string"}, "cover": {"type": "string", "description": "cover: one of the item's listed files (an output, choice path or check evidence of one of its stages), shown as its thumbnail on the board"}}, "required": ["id"]}, "description": "added or changed by id (title, created, cover)"},
            "updates": {"type": "array", "items": update, "description": "per item and stage: the fields given are set"},
        }, "required": ["pipeline"]},
    }])
}

/// Device preview (docs/device-preview-design.md §3): offered with the pipeline tool, to the
/// same sessions (a workspace's own orchestrator and threads).
pub(crate) fn preview_tools() -> Value {
    json!([crate::preview::open_tool(), crate::preview::headless::tool(), crate::preview::github::build_tool()])
}

pub(crate) fn image_tool() -> Value {
    json!({
        "name": IMAGE_TOOL,
        "description": format!("Generate one image from a text description with the user's own plan: ChatGPT (through the Codex CLI; the plan's Codex limits, about 3-5x a normal Codex turn) or Google (through the Antigravity CLI; the plan's quota, AI credits off). Never API money. Off unless the user turned it on in Settings, which also picks the provider; there is a daily limit. Takes 20-60 s, one at a time. The image is saved in the workspace under .orchestrator/images/ and the result gives its path: show it with show_media. Plain text only, up to {} characters.", crate::imagegen::MAX_PROMPT_CHARS),
        "inputSchema": {"type": "object", "properties": {
            "prompt": {"type": "string", "description": "what the image shows: subject, style, colours, layout"},
            "provider": {"type": "string", "enum": ["chatgpt", "google"], "description": "optional: leave out to use the user's choice; another one works only if the user allowed any provider in Settings"},
        }, "required": ["prompt"]},
    })
}

/// The Command chat's tools (listed and run only for its key). There is no tool to send a
/// draft: only the user's Send in the window does that.
pub(crate) fn command_tools() -> Value {
    json!([
        {
            "name": "list_workspaces",
            "description": "Every open workspace with its orchestrator and threads: status (working, idle, resolved) and what each is on.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "workspace_status",
            "description": "One open workspace in detail: orchestrator running or idle, its plan, each thread's status, last task and last result, open Needs-you items and waiting approvals.",
            "inputSchema": {"type": "object", "properties": {
                "workspace": {"type": "string", "description": "folder name or full path of an open workspace"},
            }, "required": ["workspace"]},
        },
        {
            "name": "message_workspace",
            "description": "Send a message to a session (its orchestrator by default, or a thread) in an open workspace. Delivered straight away, no approval: the user talks to you directly. It arrives marked [from Command] and is shown in your chat too. For a new piece of work, draft a brief with draft_workspace_prompt instead.",
            "inputSchema": {"type": "object", "properties": {
                "workspace": {"type": "string", "description": "folder name or full path of an open workspace"},
                "session": {"type": "string", "description": "\"orchestrator\" (default) or a thread name"},
                "message": {"type": "string"},
            }, "required": ["workspace", "message"]},
        },
        {
            "name": "create_workspace",
            "description": "Create a workspace folder (or adopt an existing folder) and open it as a workspace tab. Nothing is started there. path: an absolute local folder (like C:\\Projects\\name); with name, path is the parent and the workspace is path\\name. Refused: network/UNC, relative or linked paths, the app's own folders, and anything inside or around another open workspace.",
            "inputSchema": {"type": "object", "properties": {
                "path": {"type": "string"},
                "name": {"type": "string", "description": "optional folder name to create inside path"},
            }, "required": ["path"]},
        },
        {
            "name": "draft_workspace_prompt",
            "description": "Show the user a draft brief for an open workspace's orchestrator, as a card they can edit, then Send or Discard. Nothing is sent until they tap Send; the edited text is what's sent, as that orchestrator's next message. Run your self-check before calling this.",
            "inputSchema": {"type": "object", "properties": {
                "workspace": {"type": "string", "description": "folder name or full path of an open workspace"},
                "summary": {"type": "string", "description": "one or two plain sentences: what this brief starts and why"},
                "prompt": {"type": "string", "description": "the full brief, in Markdown"},
            }, "required": ["workspace", "summary", "prompt"]},
        },
    ])
}

pub(crate) fn queue_tools() -> Value {
    json!([
        {
            "name": "queue_item",
            "description": "Propose an action that leaves this computer (publishing, posting, sending a message, an offer, spending, a price change, a new venture...) for the user's approval. Nothing outbound may happen without an approved item. The user approves or rejects it in the app (rejections come with a reason); you can't approve anything. payload must be exactly what will be executed or sent: after approval it can't change (an edited payload or swapped attachment makes the approval void). type is free text (e.g. publish_listing, send_message, spend, manual_image).",
            "inputSchema": {"type": "object", "properties": {
                "type": {"type": "string"},
                "line": {"type": "string", "description": "business line or venture id"},
                "summary": {"type": "string", "description": "one sentence: what this is"},
                "payload": {"description": "exactly what will be executed or sent (text or JSON)"},
                "expected_value_usd": {"type": "number", "description": "best estimate of profit"},
                "risk": {"type": "string", "enum": ["low", "medium", "high"]},
                "who_executes": {"type": "string", "enum": ["agent", "user"], "description": "user = no API, the user does it by hand"},
                "urgent": {"type": "boolean"},
                "tldr": {"type": "string", "description": "one plain line the user decides from (part of what's approved)"},
                "recommend": {"type": "string", "enum": ["approve", "reject", "edit"], "description": "your one suggestion"},
                "why": {"type": "string", "description": "one line: why you suggest it (the numbers behind it)"},
                "minutes": {"type": "number", "description": "minutes of the user's time it takes"},
                "goal": {"type": "string", "description": "who_executes user: what doing it achieves (default: summary)"},
                "before_you_start": {"type": "string"},
                "steps": {"type": "array", "maxItems": 12, "description": "who_executes user (required): precise steps, as in request_user_action", "items": {"type": "object", "properties": {
                    "do": {"type": "string"}, "expect": {"type": "string"}, "copy": {"type": "string"},
                    "url": {"type": "string"}, "user_types_this": {"type": "string"},
                }, "required": ["do", "expect"]}},
                "done_when": {"type": "string", "description": "who_executes user (required): how they can tell it worked"},
                "if_stuck": {"type": "string"},
                "attachments": {"type": "array", "items": {"type": "string"}, "description": "files the user should see (images, PDFs...); part of what's approved"},
                "command": {"type": "string", "description": "optional PowerShell command that run_approved will run after approval (e.g. python tools/pinterest.py post ...); part of what's approved"},
                "secrets": {"type": "array", "items": {"type": "string"}, "description": "names of vault secrets the command needs; they're set as environment variables ($env:NAME) only for that run. Never put a secret's value anywhere."},
                "order_id": {"type": "string", "description": "send_offer, accept_order and publish_gig: the order it commits to"},
                "est_units": {"type": "number", "description": "send_offer, accept_order and publish_gig: weekly plan points the order will use (see usage_status)"},
                "deadline": {"type": "string", "description": "send_offer, accept_order and publish_gig: delivery deadline, YYYY-MM-DD HH:MM local time"},
            }, "required": ["type", "summary", "payload", "risk", "tldr", "recommend", "why"]},
        },
        {
            "name": "list_approved",
            "description": "Items the user approved that haven't been executed yet, with their exact payloads. Execute only these, exactly as written, then call complete_item. An item changed after approval is never listed.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "run_approved",
            "description": "Run an approved item's command exactly as approved, with the secrets it names in its environment, in the \
workspace folder (PowerShell, 10 minute limit). This is the only way to use secrets kept for approved actions. Each item runs once; \
then record the result with complete_item.",
            "inputSchema": {"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]},
        },
        {
            "name": "report_payment",
            "description": "Tell the user right away about money trouble you found: a failed payment, a chargeback, a payout held, or a refund request. ref is the order or payment id; text is one plain line (what happened, the amount, what's needed). It notifies the user (and their phone) now, once per kind and ref. It changes nothing: any reply or refund is a queue item.",
            "inputSchema": {"type": "object", "properties": {
                "kind": {"type": "string", "enum": ["failed_payment", "chargeback", "payout_held", "refund_request"]},
                "ref": {"type": "string"}, "text": {"type": "string"},
            }, "required": ["kind", "ref", "text"]},
        },
        {
            "name": "complete_item",
            "description": "Record the result of executing an approved item (what happened, links or IDs, the ledger line added).",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string"}, "result": {"type": "string"},
            }, "required": ["id", "result"]},
        },
    ])
}

/// Orchestrator tools only business workspaces get.
pub(crate) fn business_orch_tools() -> Value {
    json!([
        {
            "name": "list_lines",
            "description": "The business lines (ventures) with their status, playbook, weekly budget, kill criteria, dates, \
this week's agent spend and the ledger numbers per line (this week, last week, all time, profit per user-hour and per \
token dollar). Tag threads with a line id (spawn_thread tag) so their usage counts against it and lands in the ledger.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "propose_line",
            "description": "Propose a new business line or venture test. It becomes a new_venture queue item and only starts once \
the user approves it. id: short (e.g. X-printables); status: testing (default) or active; weekly_budget_usd caps its threads' \
agent usage per week (it's paused automatically when spent); give kill_criteria and an end date (YYYY-MM-DD) for tests.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string"}, "name": {"type": "string"}, "status": {"type": "string", "enum": ["testing", "active"]},
                "playbook": {"type": "string"}, "weekly_budget_usd": {"type": "number"}, "kill_criteria": {"type": "string"},
                "start": {"type": "string"}, "end": {"type": "string"},
                "why": {"type": "string", "description": "one line: the opportunity and the data behind it"},
                "expected_value_usd": {"type": "number"},
            }, "required": ["id", "name", "kill_criteria"]},
        },
        {
            "name": "update_line_status",
            "description": "Ask to change a line's status (testing, active, paused, killed). It needs the user's approval: it becomes \
a line_status queue item, applied when approved. Give the reason with the numbers.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string"}, "status": {"type": "string", "enum": ["testing", "active", "paused", "killed"]}, "reason": {"type": "string"},
            }, "required": ["id", "status", "reason"]},
        },
        {
            "name": "usage_status",
            "description": "Plan usage right now (this workspace runs on the user's Claude plan): 5-hour and weekly utilization and \
reset times, usage burned in the last hour, capacity reserved for open orders, the gates, and the learned usage per kind of work \
(in weekly points: percentage points of the weekly limit). Give before (\"YYYY-MM-DD HH:MM\") to project what's left by then. \
Check it before quoting or accepting work. If usage is unknown it says so: never guess.",
            "inputSchema": {"type": "object", "properties": {"before": {"type": "string"}}},
        },
        {
            "name": "reserve_capacity",
            "description": "Reserve weekly plan points for an accepted paid order, so later offers can't overbook. Call it again with \
remaining_units as the work progresses; release_capacity when it's delivered.",
            "inputSchema": {"type": "object", "properties": {
                "order_id": {"type": "string"}, "est_units": {"type": "number", "description": "weekly points for the whole order"},
                "remaining_units": {"type": "number", "description": "weekly points still to do (default: est_units)"},
                "deadline": {"type": "string", "description": "YYYY-MM-DD HH:MM, local time"},
                "paid": {"type": "boolean", "description": "true once the platform shows the buyer's payment captured (default: unchanged, false for a new order)"},
            }, "required": ["order_id", "est_units", "deadline"]},
        },
        {
            "name": "release_capacity",
            "description": "Release an order's reservation once it's delivered or cancelled.",
            "inputSchema": {"type": "object", "properties": {"order_id": {"type": "string"}}, "required": ["order_id"]},
        },
        {
            "name": "propose_schedule",
            "description": "Business workspaces: propose a routine that sends you a message on a schedule (e.g. time \"08:00\", \
days \"daily\", message \"morning run\"). days: daily, weekdays, weekends, or names like \"Mon,Wed,Fri\". It only runs once the user \
confirms it in Settings → Schedules. Runs are skipped while the workspace is paused, its budget is spent, or the previous run \
is still going.",
            "inputSchema": {"type": "object", "properties": {
                "time": {"type": "string", "description": "HH:MM, 24-hour, the user's local time"},
                "days": {"type": "string"}, "message": {"type": "string"},
                "thread": {"type": "string", "description": "optional: wake this standing thread directly (e.g. market-watch) instead of you; its report then comes to you"},
                "reason": {"type": "string", "description": "why this routine is worth it (shown to the user)"},
            }, "required": ["time", "message"]},
        },
    ])
}

/// `brain_tidy_propose` (orchestrators and the Command chat only: it is in `thread_tools`).
pub(crate) fn brain_tidy_tool() -> Value {
    json!({
        "name": "brain_tidy_propose",
        "description": "Propose changes to tidy a Brain (after the app's tidy report, or when you see notes that \
overlap, are out of date or are too long). Nothing changes: the user gets a card with each change as a diff, ticks \
the ones they want and applies them. Items: op merge (2+ notes and new_body, the merged text; the first note is \
kept, the rest are archived), archive (notes), edit (one note and new_body), split (one note, new_body for what \
stays, parts [{title, body}] for the new notes) or unpin (one pinned note), each with notes (paths like \
decisions/x.md) and a short reason. scope: ws (default) or central (the Command chat: central only). Items the \
user declines are not proposed again.",
        "inputSchema": {"type": "object", "properties": {
            "scope": {"type": "string", "enum": ["ws", "central"]},
            "items": {"type": "array", "items": {"type": "object", "properties": {
                "op": {"type": "string", "enum": ["merge", "archive", "edit", "split", "unpin"]},
                "notes": {"type": "array", "items": {"type": "string"}},
                "new_body": {"type": "string"},
                "parts": {"type": "array", "items": {"type": "object", "properties": {"title": {"type": "string"}, "body": {"type": "string"}}, "required": ["title", "body"]}},
                "reason": {"type": "string"},
            }, "required": ["op", "notes", "reason"]}},
        }, "required": ["items"]},
    })
}

/// The compress-only propose tool (D18): only the thread a window "Compress lessons" started.
pub(crate) fn compress_tool() -> Value {
    json!({
        "name": crate::app::COMPRESS_PROPOSE_TOOL,
        "description": "Submit this Compress lessons run's one proposal: changes that make the lessons shorter. \
Nothing changes: the user gets a card, ticks the changes they want and applies them, and can undo them. You can \
propose once per run; a second call is refused. Items: op archive (a duplicate or obsolete lesson; it stays \
searchable and restorable), merge (2+ lessons and new_body, the merged text), tighten (one lesson and new_body, \
shorter wording) or gist (one lesson and new_body, the gist: one line, 200 characters at most, shown in prompts \
instead of the full text), each with notes (paths like gotchas/x.md) and a short reason. Never drop a sentence with never, \
always, must, banned, do not or don't; never gist or archive a pinned lesson or one with those words: the app \
refuses the whole proposal.",
        "inputSchema": {"type": "object", "properties": {
            "items": {"type": "array", "items": {"type": "object", "properties": {
                "op": {"type": "string", "enum": crate::brain_tidy::COMPRESS_OPS},
                "notes": {"type": "array", "items": {"type": "string"}},
                "new_body": {"type": "string"},
                "reason": {"type": "string"},
            }, "required": ["op", "notes", "reason"]}},
        }, "required": ["items"]},
    })
}

pub(crate) fn review_tools() -> Value {
    json!([
        {
            "name": "review_open",
            "description": "Open a review packet (docs/review-packet-protocol.md): the app writes .orchestrator/reviews/<id>/CONTEXT.md \
with what to read, what to do and how to report, and returns the id. Then spawn_thread with review=<id> (one reviewer per \
packet). The reviewer records its verdict with review_verdict; it shows in [context].",
            "inputSchema": {"type": "object", "properties": {
                "kind": {"type": "string", "enum": ["fresh", "rereview", "plan"], "description": "fresh review (default), diff-only re-review, or plan review"},
                "range": {"type": "string", "description": "the commits, e.g. abc123..def456"},
                "worktree": {"type": "string", "description": "where the code is"},
                "plan": {"type": "string", "description": "the plan file and §"},
                "area": {"type": "string", "description": "short area name"},
                "findings": {"type": "array", "items": {"type": "string"}, "description": "a re-review: the prior findings to check"},
                "hashes": {"type": "array", "items": {"type": "string"}, "description": "every commit hash the review covers"},
                "log": {"type": "string", "description": "optional: docs/review-log-<area>.md; the app appends the verdict line"},
            }},
        },
        {
            "name": "review_verdict",
            "description": "Record your review's verdict, once (you are single-turn). The first line is PASS, PASS-WITH-NITS or \
FIX-REQUIRED; then one finding per line (file:line, HIGH/MED/LOW, fix); then what you didn't review. The app writes verdict.md \
and the log line from it.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string", "description": "the packet id (rv-<n>) from your CONTEXT.md"},
                "verdict": {"type": "string", "description": "the verdict report, at most 12 lines"},
            }, "required": ["id", "verdict"]},
        },
    ])
}

pub(crate) fn thread_tools() -> Value {
    let effort = json!({"type": "string", "enum": ["low", "medium", "high", "xhigh", "max"]});
    json!([
        {
            "name": "spawn_thread",
            "description": format!("Create a new worker thread and start it on a task (runs in the background). \
cwd defaults to the workspace folder; a relative cwd is taken inside the workspace. Billing (plan or \
API) is handled by the app from the user's project setting. model is optional (e.g. {MODEL_OPUS}, {MODEL_SONNET}, {MODEL_HAIKU}). effort is \
optional: low, medium, high, xhigh or max."),
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string", "description": "short unique id, e.g. 'api-tests'"},
                "task": {"type": "string", "description": "the full brief for the thread"},
                "cwd": {"type": "string"}, "model": {"type": "string"}, "effort": effort,
                "effort_reason": {"type": "string", "description": "required for an effort above the user's cap: why it's worth it (shown to the user, who must approve)"},
                "estimate_minutes": {"type": "number", "description": "how long you expect this task to take, in minutes (low end if you give a range)"},
                "estimate_max_minutes": {"type": "number", "description": "high end of the range"},
                "kind": {"type": "string", "description": "kind of work, e.g. small-fix, bugfix, feature, refactor, tests, research, docs, review, setup"},
                "priority": {"type": "string", "description": "business workspaces: \"paid-order\" for work on a paid order (always allowed, even over budget); otherwise leave it out"},
                "tag": {"type": "string", "description": "business workspaces: the line id this work is for (see list_lines); its usage counts against the line's weekly budget and is booked in the ledger when the thread is resolved"},
                "task_file": {"type": "integer", "description": "local threads: the id N of the plan it executes (.orchestrator/tasks/task-N.md); a local model gets edits/Bash (L2+) only with one, and only in its own git worktree"},
                "subtask": {"type": "string", "description": "the subtask file it executes (task-N-S, from task_split); a builder's declared files are checked for overlap with other running builders (entries marked (read-only) on both sides don't count)"},
                "role": {"type": "string", "enum": ["builder", "reviewer", "plan-reviewer", "researcher", "drift-check", "docs"], "description": "optional: fixes the thread's tools, role text and default model/effort for its whole life (model/effort given here still win); reviewer/plan-reviewer/drift-check get no Edit/Write tools. Reviews: role=reviewer (plans: plan-reviewer), a much smaller prompt"},
                "review": {"type": "string", "description": "optional: a packet id from review_open (rv-<n>). Binds the packet to this new thread, sets role=reviewer (plan packets: plan-reviewer) and points the brief at the packet's CONTEXT.md"},
            }, "required": ["name", "task"]},
        },
        {
            "name": "send_to_thread",
            "description": "Send a message to an existing thread. If the thread is mid-turn it reads the message at its \
next step (use this to redirect or add info); otherwise it starts a turn in the background. when=\"after\" queues \
it to run once the current turn finishes instead. For a review, start it with spawn_thread role=reviewer rather than reusing a role-less thread.",
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string"}, "message": {"type": "string"},
                "when": {"type": "string", "enum": ["now", "after"], "description": "default now"},
                "estimate_minutes": {"type": "number", "description": "if this starts new work: how long you expect it to take, in minutes"},
                "estimate_max_minutes": {"type": "number"},
                "kind": {"type": "string"},
            }, "required": ["name", "message"]},
        },
        {
            "name": "set_estimate",
            "description": "Record how long you expect the user's current request to take as a whole, until it and \
all its threads are done. Tell the user the same range. The app shows it counting down, times the real \
duration, and uses the results to calibrate your future estimates. Call again to revise it.",
            "inputSchema": {"type": "object", "properties": {
                "low_minutes": {"type": "number"}, "high_minutes": {"type": "number"},
                "kind": {"type": "string", "description": "kind of work, e.g. bugfix, feature, refactor, research"},
                "summary": {"type": "string", "description": "a few words on what's being done"},
            }, "required": ["low_minutes", "high_minutes", "summary"]},
        },
        {
            "name": "timing_report",
            "description": "How long work has really taken in this project over the last `days` (default 30): whole \
requests and thread tasks by kind (median and 80th-percentile minutes), how your estimates compared with \
the actual times, and your recent estimates. Use it to give realistic timelines.",
            "inputSchema": {"type": "object", "properties": {"days": {"type": "number"}}},
        },
        {
            "name": "tell_user",
            "description": "Show the user a message in the chat, right now. Use it to reply to them, give status, \
and tell them what you're about to wait for. It's the sure way they hear from you: your thinking and tool \
calls are invisible to them, so a reply you only think doesn't reach them. important=true also puts it on their \
📌 Needs you list as a heads-up (for things they must not miss; give tldr and why).",
            "inputSchema": {"type": "object", "properties": {
                "text": {"type": "string"},
                "important": {"type": "boolean"},
                "tldr": {"type": "string", "description": "important: one plain line for the list"},
                "why": {"type": "string"},
                "priority": {"type": "string", "enum": ["urgent", "today", "week", "whenever"]},
            }, "required": ["text"]},
        },
        {
            "name": "wait_for_threads",
            "description": "Wait until the named threads (or all of this workspace's threads if names is empty) finish their current turn, or until timeout_seconds passes (default 120, at most 300). \
Only for short waits before acting on a result: to wait longer, end your turn instead; thread reports and \
user messages start your next turn. \
message, if given, is shown to the user first (like tell_user): use it to reply or say what you're waiting for.",
            "inputSchema": {"type": "object", "properties": {
                "names": {"type": "array", "items": {"type": "string"}},
                "timeout_seconds": {"type": "number"},
                "message": {"type": "string"},
            }},
        },
        {
            "name": "list_threads",
            "description": "List this workspace's threads with status, backend, model, effort and cost.",
            "inputSchema": {"type": "object", "properties": {}},
        },
        {
            "name": "read_thread",
            "description": "Read a thread's status, the last message sent to it and its last result.",
            "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]},
        },
        {
            "name": "configure_thread",
            "description": "Change a thread's model (a model id) or effort for its next turns. An effort above the \
user's cap (Settings, usually high) needs effort_reason and the user's approval; if they decline, the cap is used.",
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string"}, "model": {"type": "string"}, "effort": effort,
                "effort_reason": {"type": "string", "description": "required for xhigh/max: why it's worth it (shown to the user, who must approve)"},
            }, "required": ["name"]},
        },
        {
            "name": "efficiency_report",
            "description": "Efficiency of this project's thread turns over the last `days` (default 7): per \
model+effort the number of turns, average and total API-rate cost, average time and steps, errors, and your \
verdicts; plus the 25 most recent turns, and prompt_bytes (the size of a new session's prompt, split into head and notes sections). Use it to tune which model/effort you pick.",
            "inputSchema": {"type": "object", "properties": {"days": {"type": "number"}}},
        },
        {
            "name": "rate_thread",
            "description": "Record your verdict on a thread's latest turn: right (good fit), too_weak (it needed a \
stronger model/effort) or too_strong (a cheaper one would have done). note: a few words on why.",
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string"}, "verdict": {"type": "string", "enum": ["right", "too_weak", "too_strong"]},
                "note": {"type": "string"},
            }, "required": ["name", "verdict"]},
        },
        {
            "name": "save_lessons",
            "description": "Legacy: prefer brain_write, one note per lesson. Saves lessons from lists, one line \
each. lessons: about the user as a person, for every workspace (how they talk, what they want, privacy, their setup, \
mistakes not to repeat). dev_lessons: how they like development work done (development workspaces only). \
business_lessons: how they like business work done (business workspaces only). Only this workspace type's list is \
accepted. project_lessons: ones that only matter in this project (or in the project folder given as project). Once a \
list lives in the Brain, each line becomes or updates one lesson note (nothing is deleted); a line close to an \
existing lesson is not saved and the reply names that lesson. The user can read and edit them.",
            "inputSchema": {"type": "object", "properties": {
                "lessons": {"type": "string"}, "dev_lessons": {"type": "string"}, "business_lessons": {"type": "string"},
                "project_lessons": {"type": "string"},
                "project": {"type": "string", "description": "project folder for project_lessons; default: yours"},
            }},
        },
        {
            "name": "save_tuning_notes",
            "description": "Replace your tuning notes for this project: concrete rules about which model and effort \
fit which kinds of work, learned from efficiency_report and your verdicts. They're shown to you in every \
future conversation in this workspace. They're kept as the Brain note \"Tuning notes\". Limit: 8000 characters.",
            "inputSchema": {"type": "object", "properties": {"notes": {"type": "string"}}, "required": ["notes"]},
        },
        {
            "name": "list_past_sessions",
            "description": "List earlier Claude Code conversations about this project (newest first): id, title, \
last activity, number of prompts, git branch, first and last prompt. Optional query filters by words in the \
title or prompts.",
            "inputSchema": {"type": "object", "properties": {
                "query": {"type": "string"}, "limit": {"type": "number", "description": "default 30"},
            }},
        },
        {
            "name": "read_past_session",
            "description": "Read an earlier Claude Code conversation as text (prompts, replies, tool calls). Long \
conversations are cut to their most recent part.",
            "inputSchema": {"type": "object", "properties": {
                "id": {"type": "string"}, "max_chars": {"type": "number", "description": "default 24000, max 120000"},
            }, "required": ["id"]},
        },
        {
            "name": "past_user_messages",
            "description": "Everything the user typed across all earlier Claude Code conversations about this project \
(newest conversation first). Use it to collect the user's rules, preferences and standing instructions.",
            "inputSchema": {"type": "object", "properties": {
                "max_chars": {"type": "number", "description": "default 60000, max 200000"},
            }},
        },
        {
            "name": "resume_past_session",
            "description": "Continue an earlier Claude Code conversation as a new thread, with its full context. It \
works on a forked copy, so the original conversation is never changed. Prefer a handoff (spawn_thread with a \
complete brief) unless the old conversation's detailed context really matters. message, if given, is sent to it \
right away.",
            "inputSchema": {"type": "object", "properties": {
                "session_id": {"type": "string"}, "name": {"type": "string", "description": "thread name"},
                "message": {"type": "string"},
                "model": {"type": "string"}, "effort": {"type": "string", "enum": ["low", "medium", "high", "xhigh", "max"]},
            }, "required": ["session_id", "name"]},
        },
        brain_tidy_tool(),
        {
            "name": "save_project_notes",
            "description": "Save this project's brief and rules. The brief is shown to you in every future \
conversation in this workspace; the rules are added to every thread's instructions. Each field you pass \
replaces the saved one. They're kept as the Brain notes \"Project brief\" and \"Project rules\". Limits: 8000 \
characters each; keep them short and current.",
            "inputSchema": {"type": "object", "properties": {
                "brief": {"type": "string"}, "rules": {"type": "string"},
            }},
        },
        {
            "name": "resolve_thread",
            "description": "Mark a thread resolved once you're done with it: its work is finished and checked, or \
it's been handed off to another thread. Resolved threads are tucked away in the user's sidebar and left out \
of wait_for_threads and list_threads. Sending one new work reopens it. reopen=true reopens it now.",
            "inputSchema": {"type": "object", "properties": {
                "name": {"type": "string"},
                "note": {"type": "string", "description": "a few words: what it delivered, or where its work went"},
                "reopen": {"type": "boolean"},
            }, "required": ["name"]},
        },
        {
            "name": "stop_thread",
            "description": "Interrupt a thread's running turn. The thread keeps its history and can be messaged again.",
            "inputSchema": {"type": "object", "properties": {"name": {"type": "string"}}, "required": ["name"]},
        },
        {
            "name": "task_create",
            "description": "Start a task file for a piece of work that spans turns, threads or a handoff: \
.orchestrator/tasks/task-N.md in the workspace (the app writes it from a fixed template and keeps \
.orchestrator/queue.md and log.md up to date). Its Status line is where a fresh session resumes from, so \
keep it current with task_update. Returns the task's name and path. A plan for a local executor (spawn_thread task_file) needs 1-15 steps, one change each, every step with an acceptance check and one plain verify command (no shell); the app runs read-only ones (rg) itself and lists the rest (cargo test) for the reviewer; after 2 failed local attempts the task goes to a Claude builder.",
            "inputSchema": {"type": "object", "properties": task_fields(), "required": ["title"]},
        },
        {
            "name": "task_update",
            "description": "Change a task file. Fields you leave out stay as they are; subtasks and steps replace \
the whole list; decisions are added to the list. Set state done (or dropped) when the work is finished.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "task-N"},
                "title": {"type": "string"},
                "state": {"type": "string", "enum": crate::tasks::STATES},
                "status": {"type": "string", "description": "one line: where it stands and the next step"},
                "goal": {"type": "string"},
                "decisions": {"type": "array", "items": {"type": "string"}, "description": "decisions to add, each with its reason"},
                "subtasks": task_fields()["subtasks"].clone(),
                "steps": task_fields()["steps"].clone(),
            }, "required": ["task"]},
        },
        {
            "name": "task_split",
            "description": "Split an open task into subtask files, .orchestrator/tasks/task-N-S.md, written by the app from a fixed template (goal, files + line ranges, signatures, tests, out of scope, depends on, and numbered steps with an acceptance check and verify command each, for a local executor). Each is added to the task's subtask list. Spawn a builder per subtask with spawn_thread subtask=task-N-S; the app warns if two builders' files overlap (two entries both marked (read-only) don't).",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "task-N"},
                "subtasks": {"type": "array", "items": {"type": "object", "properties": {
                    "title": {"type": "string"},
                    "goal": {"type": "string"},
                    "files": {"type": "array", "items": {"type": "string"}, "description": "paths relative to the workspace, each optionally with :line-range and then a note, e.g. src/app.rs:120-180 (parse only); a folder ends in /; mark a file it only reads (read-only)"},
                    "signatures": {"type": "array", "items": {"type": "string"}, "description": "exact signatures to add or change"},
                    "tests": {"type": "array", "items": {"type": "string"}},
                    "out_of_scope": {"type": "array", "items": {"type": "string"}},
                    "depends_on": {"type": "array", "items": {"type": "string"}, "description": "subtasks (task-N-S) that must be done first"},
                    "steps": task_fields()["steps"].clone(),
                }, "required": ["title", "files"]}},
            }, "required": ["task", "subtasks"]},
        },
    ])
}

/// The fields of a task file, as task_create takes them.
pub(crate) fn task_fields() -> Value {
    json!({
        "title": {"type": "string"},
        "state": {"type": "string", "enum": crate::tasks::STATES, "description": "default open"},
        "status": {"type": "string", "description": "one line: where it stands and the next step"},
        "goal": {"type": "string"},
        "decisions": {"type": "array", "items": {"type": "string"}, "description": "each with its reason"},
        "subtasks": {"type": "array", "items": {"type": "object", "properties": {
            "text": {"type": "string"}, "done": {"type": "boolean"},
        }, "required": ["text"]}},
        "steps": {"type": "array", "description": "for a plan a local executor follows: one change per step", "items": {"type": "object", "properties": {
            "text": {"type": "string", "description": "the exact change: path, line range, symbol"},
            "acceptance": {"type": "string", "description": "how to tell it worked"},
            "verify": {"type": "string", "description": "a command that exits 0 on success"},
        }, "required": ["text", "acceptance", "verify"]}},
    })
}
