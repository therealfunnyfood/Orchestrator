//! Tools the app gives each Claude Code session, served as an MCP server
//! (streamable HTTP, JSON responses) at /mcp/{key} on the app's local server.
//! Every session gets the UI tools (task list, questions, media); the
//! orchestrator also gets the thread tools.

use crate::app::{App, COMMAND_TOOLS, ORCHESTRATOR};
use crate::config::{MODEL_HAIKU, MODEL_OPUS, MODEL_SONNET};
use crate::store::ThreadRow;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

const MAX_RESULT_CHARS: usize = 12000;

fn ui_tools() -> Value {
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

fn batch_tool() -> Value {
    json!({
        "name": "batch",
        "description": "Run up to 10 read-only app tools in one call (parallel by default). Each call is checked \
exactly as if made directly. Tools that change anything, wait for the user, or need approval can't be batched: \
call them directly. Example: {\"calls\": [{\"tool\": \"list_threads\"}, {\"tool\": \"read_thread\", \"arguments\": \
{\"name\": \"a\"}}, {\"tool\": \"read_thread\", \"arguments\": {\"name\": \"b\"}}]}. The result is a header line, then \
a JSON array of {id, tool, ok, result or error, ms} in input order.",
        "inputSchema": {"type": "object", "properties": {
            "calls": {"type": "array", "minItems": 1, "maxItems": BATCH_MAX_CALLS, "items": {"type": "object", "properties": {
                "tool": {"type": "string", "enum": BATCHABLE},
                "arguments": {"type": "object", "description": "same arguments as calling the tool directly"},
                "id": {"type": "string", "maxLength": BATCH_MAX_ID, "description": "optional label echoed in the result"},
            }, "required": ["tool"]}},
            "mode": {"type": "string", "enum": ["parallel", "sequential"], "default": "parallel"},
            "stop_on_error": {"type": "boolean", "default": false, "description": "sequential only: skip the rest after the first error"},
        }, "required": ["calls"]},
    })
}

/// The tools a `batch` may run. Read-only only: each arm in `call()` was read, and none of
/// these writes state, emits a user-visible event, waits for anyone or spends. Left out
/// because their arm can write: list_needs_you (`today` marks entries), usage_status (refreshes
/// plan usage over the network and stores it), list_approved (voids changed items).
///
/// Careful: `App::approve` allows every app tool without asking, so the batch itself is never
/// prompted. That is safe only because everything listed here is read-only and gated per
/// session. Adding a tool that writes would let it skip the permission prompt.
pub const BATCHABLE: [&str; 14] = [
    "plan_usage", "list_sessions", "list_threads", "read_thread", "timing_report", "efficiency_report", "list_past_sessions",
    "read_past_session", "past_user_messages", "list_lines", "list_workspaces", "workspace_status",
    "brain_search", "brain_read",
];

/// Never batchable, whatever BATCHABLE says (a test checks the two don't meet): tools that
/// approve, ask or wait for the user, spend, change settings or other sessions, or nest.
pub const NEVER_BATCH: [&str; 29] = [
    "approve", "ask_user", "request_setting_change", "request_user_action", "wait_for_threads", "spawn_thread",
    "send_to_thread", "stop_thread", "resolve_thread", "configure_thread", "run_approved", "queue_item", "report_payment",
    "complete_item", "local_ai_request", "create_workspace", "message_orchestrator", "message_session",
    "message_command", "message_workspace", "tell_user", "reserve_capacity", "release_capacity", "batch",
    "preview_screenshot", "preview_build", "generate_image", "brain_write", "brain_tidy_propose",
];

const BATCH_MAX_CALLS: usize = 10;
const BATCH_MAX_ID: usize = 40;
const BATCH_MAX_INPUT: usize = 16 * 1024;
const BATCH_MAX_CALL_RESULT: usize = 8 * 1024;
const BATCH_MAX_OUTPUT: usize = 48 * 1024;
const BATCH_CALL_TIMEOUT: Duration = Duration::from_secs(20);
const BATCH_TIMEOUT: Duration = Duration::from_secs(60);

/// Every MCP tool any agent session can be offered, exactly (design §6.3, R10). A new tool
/// fails `mcp_tool_set_is_exactly_the_allowlist` until it's reviewed and added here: check it
/// can't approve, spend, enrol, change safety settings or act as the user.
#[allow(dead_code)] // read by the test below
pub const MCP_TOOL_ALLOWLIST: [&str; 64] = [
    "approve", "update_plan", "plan_usage", "ask_user", "message_orchestrator", "message_command", "list_sessions", "message_session", "request_setting_change",
    "request_user_action", "list_needs_you", "dismiss_need", "show_media", "local_ai_request",
    "queue_item", "list_approved", "run_approved", "report_payment", "complete_item",
    "list_lines", "propose_line", "update_line_status", "usage_status", "reserve_capacity", "release_capacity", "propose_schedule",
    "spawn_thread", "send_to_thread", "set_estimate", "timing_report", "tell_user", "wait_for_threads", "list_threads", "read_thread",
    "configure_thread", "efficiency_report", "rate_thread", "save_lessons", "save_tuning_notes", "list_past_sessions",
    "read_past_session", "past_user_messages", "resume_past_session", "save_project_notes", "resolve_thread", "stop_thread",
    "task_create", "task_update", "task_split", "pipeline_update", "preview_open", "preview_screenshot", "preview_build",
    "list_workspaces", "workspace_status", "message_workspace", "create_workspace", "draft_workspace_prompt", "batch",
    "generate_image", "brain_search", "brain_read", "brain_write", "brain_tidy_propose",
];

/// Content pipelines (docs/content-pipeline-protocol.md): any orchestrator or thread of a
/// workspace changes that workspace's manifests, and only those (the workspace comes from the
/// session key, never from an argument). It can't approve, redo or pick (those are the user's,
/// in the window) and can't loosen a stage's gate.
const PIPELINE_TOOL: &str = "pipeline_update";

/// The workspace a pipeline_update or preview_open from `key` writes: its own, known
/// workspace. None for the Command chat (it has no pipelines or preview) and for a key the app
/// doesn't know.
fn pipeline_ws(app: &App, key: &str) -> Option<String> {
    if app.is_command(key) {
        return None;
    }
    app.ws_of_known(key)
}

fn pipeline_tools() -> Value {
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
fn preview_tools() -> Value {
    json!([crate::preview::open_tool(), crate::preview::headless::tool(), crate::preview::github::build_tool()])
}

/// generate_image (imagegen.rs): offered to a workspace's own orchestrator and threads, listed
/// even when the setting is off (a call then says how to turn it on).
const IMAGE_TOOL: &str = "generate_image";

fn image_tool() -> Value {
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
fn command_tools() -> Value {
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

/// Approval queue tools: every session in a business workspace gets these. There is no
/// tool to approve or reject: only the user can, in the app's window.
pub const QUEUE_TOOLS: [&str; 5] = ["queue_item", "list_approved", "run_approved", "report_payment", "complete_item"];

fn queue_tools() -> Value {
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
fn business_orch_tools() -> Value {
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

/// A thread task's estimate from spawn_thread / send_to_thread arguments.
fn task_estimate(args: &Value, task: &str) -> Option<crate::app::Estimate> {
    let low = args.get("estimate_minutes").and_then(Value::as_f64)?;
    crate::app::Estimate::from_minutes(low, args.get("estimate_max_minutes").and_then(Value::as_f64), arg(args, "kind").unwrap_or(""), task)
}

/// `brain_tidy_propose` (orchestrators and the Command chat only: it is in `thread_tools`).
fn brain_tidy_tool() -> Value {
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

fn thread_tools() -> Value {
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
                "subtask": {"type": "string", "description": "the subtask file it executes (task-N-S, from task_split); a builder's declared files are checked for overlap with other running builders"},
                "role": {"type": "string", "enum": ["builder", "reviewer", "plan-reviewer", "researcher", "drift-check", "docs"], "description": "optional: fixes the thread's tools, role text and default model/effort for its whole life (model/effort given here still win); reviewer/plan-reviewer/drift-check get no Edit/Write tools"},
            }, "required": ["name", "task"]},
        },
        {
            "name": "send_to_thread",
            "description": "Send a message to an existing thread. If the thread is mid-turn it reads the message at its \
next step (use this to redirect or add info); otherwise it starts a turn in the background. when=\"after\" queues \
it to run once the current turn finishes instead.",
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
verdicts; plus the 25 most recent turns. Use it to tune which model/effort you pick.",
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
            "description": "Split an open task into subtask files, .orchestrator/tasks/task-N-S.md, written by the app from a fixed template (goal, files + line ranges, signatures, tests, out of scope, depends on, and numbered steps with an acceptance check and verify command each, for a local executor). Each is added to the task's subtask list. Spawn a builder per subtask with spawn_thread subtask=task-N-S; the app warns if two builders' files overlap.",
            "inputSchema": {"type": "object", "properties": {
                "task": {"type": "string", "description": "task-N"},
                "subtasks": {"type": "array", "items": {"type": "object", "properties": {
                    "title": {"type": "string"},
                    "goal": {"type": "string"},
                    "files": {"type": "array", "items": {"type": "string"}, "description": "paths relative to the workspace, each optionally with :line-range, e.g. src/app.rs:120-180"},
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
fn task_fields() -> Value {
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

fn strings(args: &Value, k: &str) -> Vec<String> {
    args.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

fn subtasks_arg(args: &Value) -> Option<Vec<crate::tasks::Subtask>> {
    args.get("subtasks").and_then(Value::as_array).map(|a| a.iter().map(|s| crate::tasks::Subtask {
        done: s.get("done").and_then(Value::as_bool).unwrap_or(false),
        text: arg(s, "text").unwrap_or("").to_string(),
    }).collect())
}

fn steps_arg(args: &Value) -> Option<Vec<crate::tasks::Step>> {
    args.get("steps").and_then(Value::as_array).map(|a| a.iter().map(|s| crate::tasks::Step {
        text: arg(s, "text").unwrap_or("").to_string(),
        acceptance: arg(s, "acceptance").unwrap_or("").to_string(),
        verify: arg(s, "verify").unwrap_or("").to_string(),
    }).collect())
}

fn summary(app: &App, t: &ThreadRow) -> String {
    let status = app.status_of(&t.name, &t.status);
    format!(
        "- {}: {status}, model={}{}, effort={}, turns={}, cost=${:.4}, cwd={}",
        t.name,
        if t.model.is_empty() { "default" } else { &t.model },
        t.next_model.as_deref().map(|m| format!(" (-> {} after handoff)", if m.is_empty() { "default" } else { m })).unwrap_or_default(),
        if t.effort.is_empty() { "default" } else { &t.effort },
        t.turns,
        t.cost_usd,
        t.cwd
    )
}

/// A thread the caller may touch: it must exist and be in the caller's own workspace.
/// Thread names are global, so every tool that takes one goes through this. A thread with
/// no workspace recorded belongs to nobody's: refused.
pub(crate) fn own_thread(app: &App, key: &str, name: &str) -> Result<ThreadRow, String> {
    let ws = app.ws_of(key);
    let st = app.store.lock().unwrap();
    match st.get(name) {
        Some(t) if !t.workspace.trim().is_empty() && crate::store::same_path(&t.workspace, &ws) => Ok(t.clone()),
        _ => Err(format!("no thread named '{name}' in this workspace")),
    }
}

fn arg<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k).and_then(Value::as_str)
}

/// Notes the orchestrator reads on every turn have a size limit.
fn check_len(what: &str, text: &str, max: usize) -> Result<(), String> {
    let n = text.trim().chars().count();
    if n > max {
        return Err(format!("{what} too long ({n} characters, limit {max}): merge duplicates, drop what's outdated or done, and save again"));
    }
    Ok(())
}

pub const MEDIA_EXTS: [&str; 15] =
    ["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "mp4", "webm", "mov", "mp3", "wav", "ogg", "m4a", "pdf"];

/// Show the media file at `path` (already checked) in session `key`'s thread.
fn emit_media(app: &App, key: &str, path: &std::path::Path, caption: &str) {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    app.hub.emit(key, json!({"kind": "media", "path": path.to_string_lossy(), "ext": ext, "size": size, "caption": caption}));
}

/// Working directory of a session (thread folder, or the workspace for the orchestrator).
fn session_cwd(app: &App, key: &str) -> String {
    if key.starts_with(ORCHESTRATOR) {
        return app.ws_of(key);
    }
    app.store.lock().unwrap().get(key).map(|t| t.cwd.clone()).unwrap_or_else(|| app.ws_of(key))
}

pub(crate) fn answer_text(questions: &Value, answers: &Value) -> String {
    let qs = questions.as_array().cloned().unwrap_or_default();
    let ans = answers.as_array().cloned().unwrap_or_default();
    let mut out = vec![];
    for (i, q) in qs.iter().enumerate() {
        let a = ans.get(i).cloned().unwrap_or(Value::Null);
        let mut picked: Vec<String> = a.get("selected").and_then(Value::as_array)
            .map(|v| v.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
        if let Some(other) = a.get("other").and_then(Value::as_str).filter(|o| !o.trim().is_empty()) {
            picked.push(format!("(own answer) {other}"));
        }
        let q_text = q.get("question").and_then(Value::as_str).unwrap_or("?");
        let who = a.get("via").and_then(Value::as_str).map(|v| format!(" (via {v}, not the user)")).unwrap_or_default();
        out.push(format!("Q: {q_text}\nA{who}: {}", if picked.is_empty() { "(no answer)".into() } else { picked.join("; ") }));
    }
    out.join("\n\n")
}

/// Soft effort cap: above the cap needs the user's OK, asked right here (the tool
/// call waits for the answer). Returns the effort to use.
async fn approved_effort(app: &Arc<App>, key: &str, thread: &str, requested: Option<&str>, reason: &str) -> Result<Option<String>, String> {
    let Some(e) = requested else { return Ok(None) };
    let cap = app.effort_cap();
    if crate::config::effort_rank(e) <= crate::config::effort_rank(&cap) {
        return Ok(Some(e.to_string()));
    }
    let why = if reason.trim().is_empty() { "no reason given".to_string() } else { reason.trim().to_string() };
    let questions = json!([{
        "header": "Effort",
        "question": format!("Run thread {thread} at {e} effort? {e} uses much more of your plan than {cap}. Reason: {why}"),
        "options": [
            {"label": format!("Yes, use {e}"), "description": "Worth it for this task"},
            {"label": format!("No, use {cap}"), "description": "Keep usage down"},
        ],
    }]);
    let answer = app.ask_user_with(key, questions, json!({"effort": e})).await?;
    let yes = answer.pointer("/0/selected").and_then(Value::as_array)
        .is_some_and(|s| s.iter().any(|v| v.as_str().is_some_and(|t| t.starts_with("Yes"))));
    Ok(Some(if yes { e.to_string() } else { cap }))
}

/// A tool result cut to at most `max` bytes (read_thread, each call in a batch). Redacted
/// before the cut: a cut through a secret would leave its first part in clear.
fn cut_result(result: &str, max: usize) -> String {
    let (mut result, cut) = crate::vault::redact_clip(result, crate::vault::Shape::AsIs, crate::vault::Cut::Bytes(max));
    if cut > 0 {
        result.push_str("\n...[truncated]");
    }
    result
}

async fn call(app: &Arc<App>, key: &str, name: &str, args: &Value) -> Result<String, String> {
    match name {
        "message_orchestrator" => {
            if key.starts_with(ORCHESTRATOR) {
                return Err("you are the orchestrator; use send_to_thread to message threads".into());
            }
            let text = arg(args, "message").or(arg(args, "text")).filter(|m| !m.trim().is_empty()).ok_or("message is required")?;
            let for_user = args.get("for_user").and_then(Value::as_bool).unwrap_or(false);
            app.message_orchestrator(key, text, for_user)?;
            Ok(if for_user { "delivered to the orchestrator, which will pass it on to the user".into() } else { "delivered to the orchestrator".into() })
        }
        "message_command" => app.message_command(key, arg(args, "message").unwrap_or("")),
        "list_sessions" => app.list_sessions(key, arg(args, "workspace")),
        "list_workspaces" => app.cmd_list_workspaces(key),
        "workspace_status" => app.cmd_workspace_status(key, arg(args, "workspace").ok_or("workspace is required")?),
        "message_workspace" => app.cmd_message(key, arg(args, "workspace").ok_or("workspace is required")?,
            arg(args, "session").unwrap_or(""), arg(args, "message").unwrap_or("")),
        "create_workspace" => app.cmd_create_workspace(key, arg(args, "path").ok_or("path is required")?, arg(args, "name")),
        "draft_workspace_prompt" => app.cmd_draft(key, arg(args, "workspace").ok_or("workspace is required")?,
            arg(args, "prompt").unwrap_or(""), arg(args, "summary").unwrap_or("")),
        "message_session" => app.message_session(key, args).await,
        "request_setting_change" => app.request_setting_change(key, args).await,
        "local_ai_request" => app.local_ai_request(key, args).await,
        "update_plan" => {
            let items = args.get("items").cloned().unwrap_or(json!([]));
            if !items.is_array() {
                return Err("items must be a list".into());
            }
            let done = items.as_array().unwrap().iter().filter(|i| i.get("status").and_then(Value::as_str) == Some("completed")).count();
            app.set_plan(key, items.clone());
            Ok(format!("plan updated ({done}/{} done)", items.as_array().unwrap().len()))
        }
        "ask_user" => {
            let questions = args.get("questions").cloned().ok_or("questions is required")?;
            if questions.as_array().map_or(true, |q| q.is_empty()) {
                return Err("questions must be a non-empty list".into());
            }
            let answers = app.ask_user(key, questions.clone()).await?;
            Ok(answer_text(&questions, &answers))
        }
        "show_media" => {
            let raw = arg(args, "path").ok_or("path is required")?;
            let mut path = std::path::PathBuf::from(raw);
            if !path.is_absolute() {
                path = std::path::Path::new(&session_cwd(app, key)).join(path);
            }
            if !path.is_file() {
                return Err(format!("no file at {}", path.display()));
            }
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            if !MEDIA_EXTS.contains(&ext.as_str()) {
                return Err(format!("can't show .{ext} files; supported: {}", MEDIA_EXTS.join(", ")));
            }
            emit_media(app, key, &path, arg(args, "caption").unwrap_or(""));
            Ok(format!("showing {} to the user", path.display()))
        }
        "spawn_thread" | "send_to_thread" | "resume_past_session" if app.is_paused(&app.ws_of(key)) => {
            Err("the user has paused this workspace: don't start or message threads until they resume it".into())
        }
        "spawn_thread" => {
            let n = arg(args, "name").ok_or("name is required")?;
            let priority = arg(args, "priority").unwrap_or("");
            app.budget_gate(&app.ws_of(key), priority)?;
            app.usage_gate(&app.ws_of(key), priority)?;
            let tag = arg(args, "tag").unwrap_or("").trim();
            app.line_gate(&app.ws_of(key), tag, priority)?;
            let task = arg(args, "task").ok_or("task is required")?;
            let subtask = arg(args, "subtask").filter(|s| !s.trim().is_empty()).map(|s| App::check_subtask(&app.ws_of(key), s)).transpose()?;
            // An unknown role is an error; none keeps today's behaviour. Explicit model/effort win,
            // then the user's own thread settings, then the role's defaults (`roles::pick`).
            let role = arg(args, "role").filter(|r| !r.trim().is_empty()).map(crate::roles::lookup).transpose()?;
            let s = app.settings();
            let cap = app.effort_cap();
            let effort = match crate::roles::spawn_effort(arg(args, "effort"), &s.thread_effort, role, &cap) {
                crate::roles::Effort::Ask(e) => approved_effort(app, key, n, Some(e), arg(args, "effort_reason").unwrap_or("")).await?,
                crate::roles::Effort::Use(e) => Some(e.to_string()),
                crate::roles::Effort::AppDefault => None,
            };
            let model = crate::roles::pick(arg(args, "model"), &s.thread_model, role.map(|r| r.model));
            let row = app.create_thread_as(&app.ws_of(key), n, arg(args, "cwd"), None, model, effort.as_deref(), role)?;
            if let Some(s) = &subtask {
                app.set_thread_subtask(n, s);
            }
            app.note_thread_estimate(n, task_estimate(args, task));
            if !priority.is_empty() {
                app.set_thread_priority(n, priority);
            }
            if !tag.is_empty() {
                app.set_thread_tag(n, tag);
            }
            if let Some(id) = args.get("task_file").and_then(Value::as_u64) {
                app.set_thread_task_file(n, u32::try_from(id).map_err(|_| "task_file is too large")?);
            }
            let sent = app.recall_for_new_task(&app.ws_of(key), task);
            app.send_to_thread(n, &sent, "orchestrator", vec![], false)?;
            let warn = app.overlap_warning(n).map(|w| format!("\n{w}")).unwrap_or_default();
            Ok(format!(
                "started thread {} in {} (model {}, effort {}){warn}",
                row.name, row.cwd, if row.model.is_empty() { "default" } else { &row.model }, if row.effort.is_empty() { "medium" } else { &row.effort }
            ))
        }
        "send_to_thread" => {
            let n = arg(args, "name").ok_or("name is required")?;
            let msg = arg(args, "message").ok_or("message is required")?;
            own_thread(app, key, n)?;
            let now = arg(args, "when") != Some("after");
            app.note_thread_estimate(n, task_estimate(args, msg));
            let msg = &app.recall_for_send(n, &app.ws_of(key), msg, now);
            Ok(match app.send_to_thread(n, msg, "orchestrator", vec![], now)? {
                "injected" => {
                    app.estimate_landed_mid_turn(n);
                    format!("delivered to {n} mid-turn; it reads it at its next step")
                }
                "queued" => format!("queued for {n}; runs after its current turn"),
                _ => format!("sent to {n}"),
            })
        }
        "wait_for_threads" => {
            let mut names: Vec<String> = args
                .get("names")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
                .unwrap_or_default();
            if names.is_empty() {
                names = app.thread_names_here(&app.ws_of(key));
            } else {
                names.retain(|n| own_thread(app, key, n).is_ok());
            }
            if let Some(m) = arg(args, "message").filter(|m| !m.trim().is_empty()) {
                app.tell_user(key, m);
            }
            if let Some(m) = app.unanswered(key) {
                return Ok(format!(
                    "Not waiting yet: {m}\n\n\
Your thinking and tool calls aren't a reply (the user may not see them or their results). Call tell_user with your reply now \
(or pass it as message to wait_for_threads), then wait."
                ));
            }
            if app.take_owed_lesson(key) {
                return Ok("Not waiting yet: the user corrected you and you haven't saved the lesson. Save it with \
brain_write (one note: what went wrong and the rule that prevents it, tagged lesson-user, lesson-dev, lesson-business \
or lesson-project; to change a lesson, write its title again or pass supersedes), then wait again.".into());
            }
            if let Some(gap) = app.silent_for(key, 20.0 * 60.0) {
                return Ok(format!(
                    "Not waiting yet: you haven't written anything the user can see in {} minutes. They can't see \
your thinking, tool calls or their results. Call wait_for_threads again with message set to a one- or \
two-line status (what's done, what's running, anything they need to do or that you said you'd tell them).",
                    (gap / 60.0).round()
                ));
            }
            let secs = args.get("timeout_seconds").and_then(Value::as_f64).unwrap_or(120.0).clamp(1.0, 300.0);
            app.wait_threads(key, &names, Duration::from_secs_f64(secs)).await;
            // Take the user's held messages first, without the store locked: formatting them
            // locks the store (lesson notes), and std mutexes deadlock if locked twice.
            let held = app.take_held(key);
            let nudged = app.take_nudge(key);
            let inbox = app.drain_inbox(key);
            let mut lines: Vec<String> = {
                let st = app.store.lock().unwrap();
                names.iter().filter_map(|n| st.get(n)).map(|t| summary(app, t)).collect()
            };
            let still: Vec<&String> = names.iter().filter(|n| app.busy(n)).collect();
            let still_list = still.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ");
            let early = held.is_some() || nudged.is_some() || inbox.is_some();
            if let Some(inbox) = inbox {
                lines.push(format!("\n[messages from threads]\n{inbox}"));
                lines.push("\n(The user sees none of this. If any of it needs them, or is something you said you'd tell them, \
tell them now as text before your next tool call.)".into());
            }
            if let Some(h) = held {
                lines.push(format!("\n{h}"));
            } else if nudged == Some(true) {
                lines.push("(the user sent you a message, which follows this result: reply to them as text before anything else)".into());
            } else if nudged == Some(false) {
                lines.push("(a message from a thread or the app follows this result; it's not from the user)".into());
            }
            if early && !still.is_empty() {
                lines.push(format!("(returned early; still running: {still_list})"));
            } else if !still.is_empty() {
                lines.push(format!("still running after timeout: {still_list}"));
                lines.push("Don't wait again: if you have nothing else to do, tell the user what's running and end your turn. \
Each thread's messages and final report start your next turn.".into());
            }
            Ok(if lines.is_empty() { "no threads".into() } else { lines.join("\n") })
        }
        "list_threads" => {
            let ws = app.ws_of(key);
            let st = app.store.lock().unwrap();
            let rows = st.in_workspace(&ws);
            let (done, open): (Vec<_>, Vec<_>) = rows.iter().partition(|t| t.resolved);
            let mut out = if open.is_empty() { "no open threads".to_string() } else { open.iter().map(|t| summary(app, t)).collect::<Vec<_>>().join("\n") };
            if !done.is_empty() {
                out += &format!("\nresolved: {}", done.iter().map(|t| t.name.as_str()).collect::<Vec<_>>().join(", "));
            }
            Ok(if rows.is_empty() { "no threads yet".into() } else { out })
        }
        "read_thread" => {
            let n = arg(args, "name").ok_or("name is required")?;
            let t = &own_thread(app, key, n)?;
            let result = if t.last_result.is_empty() { "(no result yet)".to_string() } else { cut_result(&t.last_result, MAX_RESULT_CHARS) };
            Ok(format!(
                "{}\ntranscript: {}\n\nlast message sent:\n{}\n\nlast result:\n{result}",
                summary(app, t),
                app.hub.path(n).display(),
                t.last_prompt
            ))
        }
        "list_past_sessions" => {
            let q = arg(args, "query").unwrap_or("").to_lowercase();
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(30).clamp(1, 200) as usize;
            let a = app.clone();
            let ws = app.ws_of(key);
            let all = tokio::task::spawn_blocking(move || a.past_sessions(&ws)).await.map_err(|e| e.to_string())?;
            let total = all.len();
            let words: Vec<&str> = q.split_whitespace().collect();
            let hits: Vec<_> = all
                .into_iter()
                .filter(|s| {
                    let hay = format!("{} {} {}", s.title, s.first_prompt, s.last_prompt).to_lowercase();
                    words.iter().all(|w| hay.contains(w))
                })
                .take(limit)
                .collect();
            if hits.is_empty() {
                return Ok(format!("no matching past conversations ({total} in total)"));
            }
            let now = crate::store::now();
            let lines: Vec<String> = hits
                .iter()
                .map(|s| {
                    let age = (now - s.last_active) / 86400.0;
                    let when = if age < 1.0 { format!("{:.0}h ago", age * 24.0) } else { format!("{age:.0}d ago") };
                    format!(
                        "- {} | {} | {when} | {} prompts{} | first: {} | last: {}",
                        s.id, s.title, s.prompts,
                        if s.branch.is_empty() { String::new() } else { format!(" | branch {}", s.branch) },
                        s.first_prompt, s.last_prompt
                    )
                })
                .collect();
            Ok(format!("{} of {total} past conversations:\n{}", hits.len(), lines.join("\n")))
        }
        "read_past_session" => {
            let id = arg(args, "id").ok_or("id is required")?.to_string();
            let max = args.get("max_chars").and_then(Value::as_u64).unwrap_or(24000).clamp(2000, 120000) as usize;
            let a = app.clone();
            let ws = app.ws_of(key);
            tokio::task::spawn_blocking(move || {
                let s = a.past_sessions(&ws).into_iter().find(|s| s.id == id).ok_or(format!("no past session {id}"))?;
                Ok::<String, String>(format!("# {}\n(last active {:.0} days ago, {} prompts)\n{}",
                    s.title, (crate::store::now() - s.last_active) / 86400.0, s.prompts, crate::claude_projects::condense(&s.path, max)))
            })
            .await
            .map_err(|e| e.to_string())?
        }
        "past_user_messages" => {
            let max = args.get("max_chars").and_then(Value::as_u64).unwrap_or(60000).clamp(5000, 200000) as usize;
            let a = app.clone();
            let ws = app.ws_of(key);
            tokio::task::spawn_blocking(move || crate::claude_projects::all_user_messages(&a.past_sessions(&ws), max))
                .await
                .map_err(|e| e.to_string())
        }
        "resume_past_session" => {
            let sid = arg(args, "session_id").ok_or("session_id is required")?.to_string();
            let name = arg(args, "name").ok_or("name is required")?.to_string();
            let (msg, backend, model, effort) = (
                arg(args, "message").unwrap_or("").to_string(),
                arg(args, "backend").map(str::to_string),
                arg(args, "model").map(str::to_string),
                arg(args, "effort").map(str::to_string),
            );
            let a = app.clone();
            let ws = app.ws_of(key);
            let row = tokio::task::spawn_blocking(move || {
                a.resume_past_session(&ws, &name, &sid, &msg, backend.as_deref(), model.as_deref(), effort.as_deref())
            })
            .await
            .map_err(|e| e.to_string())??;
            Ok(format!("thread {} continues that conversation (forked copy) in {}", row.name, row.cwd))
        }
        "task_create" => {
            let root = std::path::PathBuf::from(app.ws_of(key));
            let t = crate::tasks::Task {
                title: arg(args, "title").unwrap_or("").into(),
                state: arg(args, "state").unwrap_or("").into(),
                status: arg(args, "status").unwrap_or("").into(),
                goal: arg(args, "goal").unwrap_or("").into(),
                decisions: strings(args, "decisions"),
                subtasks: subtasks_arg(args).unwrap_or_default(),
                steps: steps_arg(args).unwrap_or_default(),
                ..Default::default()
            };
            let t = crate::tasks::create(&root, t)?;
            Ok(format!("created {} at {}/tasks/{}.md{}", t.name(), crate::tasks::DIR, t.name(), crate::tasks::warnings_suffix(&crate::tasks::lint_task(&t))))
        }
        "task_split" => {
            let root = std::path::PathBuf::from(app.ws_of(key));
            let id = crate::tasks::parse_id(arg(args, "task").ok_or("task is required")?)?;
            let subs = args.get("subtasks").and_then(Value::as_array).ok_or("subtasks is required")?;
            let subs = subs.iter().map(|s| Ok(crate::tasks::SubtaskFile {
                title: arg(s, "title").unwrap_or("").into(),
                goal: arg(s, "goal").unwrap_or("").into(),
                files: strings(s, "files").iter().map(|f| crate::tasks::FileRange::parse(f)).collect::<Result<_, String>>()?,
                signatures: strings(s, "signatures"),
                tests: strings(s, "tests"),
                out_of_scope: strings(s, "out_of_scope"),
                depends_on: strings(s, "depends_on"),
                steps: steps_arg(s).unwrap_or_default(),
                ..Default::default()
            })).collect::<Result<Vec<_>, String>>()?;
            let out = crate::tasks::split(&root, id, subs)?;
            let names: Vec<String> = out.iter().map(|s| format!("{}/tasks/{}.md", crate::tasks::DIR, s.name())).collect();
            let warn: Vec<String> = out.iter().flat_map(crate::tasks::lint_subtask).collect();
            Ok(format!("wrote {}{}", names.join(", "), crate::tasks::warnings_suffix(&warn)))
        }
        "pipeline_update" => {
            let ws = pipeline_ws(app, key).ok_or("pipeline_update is only for a workspace's own orchestrator and threads")?;
            let (m, msg) = crate::pipeline::update(std::path::Path::new(&ws), args)?;
            app.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": m.id}));
            // The gate floor learns the new file; stages now ready for review get an entry
            // (outputs are hashed: off the async workers).
            let a = app.clone();
            tokio::task::spawn_blocking(move || a.pipeline_scan(&ws));
            Ok(msg)
        }
        IMAGE_TOOL => {
            let ws = pipeline_ws(app, key).ok_or("generate_image is only for a workspace's own orchestrator and threads")?;
            let s = app.settings();
            let provider = crate::imagegen::pick_provider(&s.image_gen, s.image_gen_any_provider, arg(args, "provider"))?;
            let prompt = crate::imagegen::check_prompt(arg(args, "prompt").unwrap_or(""))?;
            let (data, ws) = (&app.paths.data_dir, std::path::Path::new(&ws));
            if provider == "google" {
                let job = crate::imagegen::agy::AgyJob::for_workspace(data, ws, s.image_gen_daily_cap)?;
                return crate::imagegen::agy::generate(&job, &prompt).await.map(|g| g.text());
            }
            let job = crate::imagegen::Job::for_workspace(data, ws, s.image_gen_daily_cap)?;
            crate::imagegen::generate(&job, &prompt).await.map(|g| g.text())
        }
        "preview_open" => {
            // Device preview (§3, S2): this workspace's panel only; every URL passes the S1
            // rules in apply_view. The window badges the tab and never switches to it (§2).
            let ws = pipeline_ws(app, key).ok_or("preview_open is only for a workspace's own orchestrator and threads")?;
            // S6: the cloud source too; a session starts on its own only with the user's opt-in.
            let msg = crate::preview::open_msg(args)?;
            app.preview_set_in(&ws, &msg)?;
            let port = app.port.load(std::sync::atomic::Ordering::Relaxed);
            let st = {
                let mut s = app.store.lock().unwrap();
                let p = &mut s.notes_mut(&ws).preview;
                if msg["source"] == "cloud" {
                    crate::preview::agent_opened_cloud(p);
                }
                p.clone()
            };
            app.hub.broadcast(json!({"kind": "preview", "workspace": ws}));
            Ok(crate::preview::open_result(&crate::preview::view_json(&st, port, &app.token)))
        }
        "preview_screenshot" => {
            // Device preview (§3, S3): what this workspace's panel may show now (loopback or the
            // URL the user loaded), in a hidden headless browser inside its own job.
            use crate::preview::headless;
            let ws = pipeline_ws(app, key).ok_or("preview_screenshot is only for a workspace's own orchestrator and threads")?;
            let (msg, show) = headless::screenshot_args(args)?;
            let port = app.port.load(std::sync::atomic::Ordering::Relaxed);
            let mut st = app.store.lock().unwrap().notes(&ws).map(|n| n.preview.clone()).unwrap_or_default();
            crate::preview::apply_view(&mut st, &msg, port, &app.token)?; // a copy: the panel isn't changed
            // S6: the panel shows the cloud device; its saved web URL isn't what the user sees.
            if st.source == "cloud" {
                return Err(crate::preview::PreviewError::Unsupported(crate::preview::CLOUD_AGENT).to_string());
            }
            let (url, w, h) = headless::target(&st, port, &app.token)?;
            let exe = headless::find_browser().ok_or("no headless browser: install Microsoft Edge or Google Chrome")?;
            let dir = std::path::Path::new(&ws).join(".orchestrator").join("preview");
            std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let out = dir.join(format!("web-{}.png", chrono::Utc::now().format("%Y%m%d-%H%M%S-%3f")));
            let scratch = app.paths.data_dir.join("preview-headless");
            let (o, u) = (out.clone(), url.clone());
            tokio::task::spawn_blocking(move || headless::screenshot(&exe, &u, w, h, &o, &scratch, headless::TIMEOUT)).await.map_err(|e| e.to_string())??;
            if show {
                emit_media(app, key, &out, "Device preview (web)");
            }
            Ok(headless::result(&out, &url, w, h))
        }
        "preview_build" => {
            // Device preview (§3, S7): this workspace's build only (the repo is the user's, set in
            // the window). `start` asks the user in Needs you; it never approves or dispatches on
            // its own unless the user's opt-in is on. `upload` sends a checked file inside the
            // workspace.
            let ws = pipeline_ws(app, key).ok_or("preview_build is only for a workspace's own orchestrator and threads")?;
            match arg(args, "action").unwrap_or("") {
                "start" => {
                    let a = crate::preview::github::BuildArgs::parse(args, &["action", "why"])?;
                    app.preview_build_request(&ws, key, a, arg(args, "why").unwrap_or(""))
                }
                "status" => {
                    if args.as_object().is_some_and(|o| o.keys().any(|k| k != "action")) {
                        return Err("status takes only action".into());
                    }
                    Ok(app.preview_build_status(&ws))
                }
                "upload" => {
                    if args.as_object().is_some_and(|o| o.keys().any(|k| k != "action" && k != "path")) {
                        return Err("upload takes only action and path".into());
                    }
                    app.preview_upload_agent(&ws, arg(args, "path").unwrap_or(""))
                }
                _ => Err("action is start, status or upload".into()),
            }
        }
        "task_update" => {
            let root = std::path::PathBuf::from(app.ws_of(key));
            let id = crate::tasks::parse_id(arg(args, "task").ok_or("task is required")?)?;
            let u = crate::tasks::Update {
                title: arg(args, "title").map(str::to_string),
                state: arg(args, "state").map(str::to_string),
                status: arg(args, "status").map(str::to_string),
                goal: arg(args, "goal").map(str::to_string),
                add_decisions: strings(args, "decisions"),
                subtasks: subtasks_arg(args),
                steps: steps_arg(args),
            };
            let t = crate::tasks::update(&root, id, u)?;
            Ok(format!("updated {} ({}). Status: {}{}", t.name(), t.state, t.status, crate::tasks::warnings_suffix(&crate::tasks::lint_task(&t))))
        }
        "set_estimate" => {
            let low = args.get("low_minutes").and_then(Value::as_f64).ok_or("low_minutes is required")?;
            let high = args.get("high_minutes").and_then(Value::as_f64);
            let est = crate::app::Estimate::from_minutes(low, high, arg(args, "kind").unwrap_or(""), arg(args, "summary").unwrap_or(""))
                .ok_or("low_minutes must be more than 0")?;
            let range = format!("{:.1}-{:.1} min", est.low_s / 60.0, est.high_s / 60.0).replace(".0", "");
            app.set_job_estimate(key, est);
            Ok(format!("recorded {range}; the clock runs until you and all threads are idle"))
        }
        "timing_report" => {
            let days = args.get("days").and_then(Value::as_f64).unwrap_or(30.0).clamp(0.1, 365.0);
            Ok(serde_json::to_string_pretty(&app.timing_json(&app.ws_of(key), days)).unwrap_or_default())
        }
        "efficiency_report" => {
            let days = args.get("days").and_then(Value::as_f64).unwrap_or(7.0).clamp(0.1, 90.0);
            Ok(serde_json::to_string_pretty(&app.efficiency_json(&app.ws_of(key), days)).unwrap_or_default())
        }
        "rate_thread" => {
            let n = arg(args, "name").ok_or("name is required")?;
            own_thread(app, key, n)?;
            app.rate_thread(n, arg(args, "verdict").unwrap_or(""), arg(args, "note").unwrap_or(""))?;
            Ok("recorded".into())
        }
        "tell_user" => {
            let t = arg(args, "text").filter(|t| !t.trim().is_empty()).ok_or("text is required")?;
            let ts = app.tell_user(key, t);
            if args.get("important").and_then(Value::as_bool).unwrap_or(false) {
                let id = app.need_heads_up(key, t, args, ts);
                return Ok(format!("shown to the user and added to Needs you as {id}"));
            }
            Ok("shown to the user".into())
        }
        "request_user_action" => app.need_action(key, args),
        "list_needs_you" => {
            let today = args.get("today").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect());
            app.need_list(key, today)
        }
        "dismiss_need" => app.need_dismiss_agent(key, arg(args, "id").ok_or("id is required")?, arg(args, "reason").unwrap_or("")),
        "save_lessons" => {
            let own = app.ws_of(key);
            let ws = match arg(args, "project").map(str::trim).filter(|p| !p.is_empty()) {
                Some(p) if std::path::Path::new(p).is_dir() => p.to_string(),
                Some(p) => return Err(format!("no such project folder: {p}")),
                None => own.clone(),
            };
            app.save_lessons(key, Some(&own), crate::app::Lessons {
                general: arg(args, "lessons"), dev: arg(args, "dev_lessons"), business: arg(args, "business_lessons"),
                project: arg(args, "project_lessons").map(|l| (ws.as_str(), l)),
            })
        }
        "list_lines" => Ok(serde_json::to_string_pretty(&app.money_json(&app.ws_of(key))).unwrap_or_default()),
        "propose_line" => app.line_propose(key, args),
        "update_line_status" => app.line_status_propose(
            key,
            arg(args, "id").ok_or("id is required")?,
            arg(args, "status").ok_or("status is required")?,
            arg(args, "reason").unwrap_or(""),
        ),
        "plan_usage" => Ok(app.plan_usage_status(key)),
        "usage_status" => app.usage_status(key, args.get("before").and_then(crate::app::parse_when)).await,
        "reserve_capacity" => app.reserve_capacity(
            key,
            arg(args, "order_id").ok_or("order_id is required")?,
            args.get("est_units").and_then(Value::as_f64).ok_or("est_units is required")?,
            args.get("remaining_units").and_then(Value::as_f64),
            args.get("deadline").and_then(crate::app::parse_when).ok_or("deadline is required (YYYY-MM-DD HH:MM)")?,
            args.get("paid").and_then(Value::as_bool),
        ),
        "release_capacity" => app.release_capacity(key, arg(args, "order_id").ok_or("order_id is required")?),
        "report_payment" => app.report_payment(
            key,
            arg(args, "kind").ok_or("kind is required")?,
            arg(args, "ref").ok_or("ref is required")?,
            arg(args, "text").unwrap_or(""),
        ),
        "propose_schedule" => app.schedule_propose(
            key,
            arg(args, "time").ok_or("time is required")?,
            arg(args, "days").unwrap_or("daily"),
            arg(args, "message").ok_or("message is required")?,
            arg(args, "thread").unwrap_or(""),
            arg(args, "reason").unwrap_or(""),
        ),
        "queue_item" => {
            let cwd = session_cwd(app, key);
            let mut files = vec![];
            for a in args.get("attachments").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                let mut p = std::path::PathBuf::from(a);
                if !p.is_absolute() {
                    p = std::path::Path::new(&cwd).join(p);
                }
                if !p.is_file() {
                    return Err(format!("attachment not found: {}", p.display()));
                }
                files.push(p.to_string_lossy().into_owned());
            }
            app.queue_add(key, args, files)
        }
        "list_approved" => app.queue_list_approved(key),
        "run_approved" => app.queue_run(key, arg(args, "id").ok_or("id is required")?).await,
        "complete_item" => {
            let id = arg(args, "id").ok_or("id is required")?;
            app.queue_complete(key, id, arg(args, "result").unwrap_or(""))
        }
        "save_tuning_notes" => {
            let notes = arg(args, "notes").ok_or("notes is required")?;
            check_len("notes", notes, crate::brain::NOTE_MAX_CHARS)?;
            app.save_tuning(&app.ws_of(key), notes)?;
            Ok("saved".into())
        }
        "save_project_notes" => {
            if let Some(b) = arg(args, "brief") {
                check_len("brief", b, crate::brain::NOTE_MAX_CHARS)?;
            }
            if let Some(r) = arg(args, "rules") {
                check_len("rules", r, crate::brain::NOTE_MAX_CHARS)?;
            }
            app.save_notes(&app.ws_of(key), arg(args, "brief"), arg(args, "rules"))?;
            Ok("saved".into())
        }
        "configure_thread" => {
            let n = arg(args, "name").ok_or("name is required")?;
            own_thread(app, key, n)?;
            let effort = approved_effort(app, key, n, arg(args, "effort"), arg(args, "effort_reason").unwrap_or("")).await?;
            app.configure_thread(n, None, arg(args, "model"), effort.as_deref())?;
            Ok(format!("updated {n}"))
        }
        "resolve_thread" => {
            let n = arg(args, "name").ok_or("name is required")?;
            let reopen = args.get("reopen").and_then(Value::as_bool).unwrap_or(false);
            let row = own_thread(app, key, n)?;
            if !reopen && row.standing {
                return Err(format!("{n} is a standing thread (a schedule wakes it), so it stays open; the user can resolve it or delete its schedule"));
            }
            app.set_resolved(n, !reopen, arg(args, "note").unwrap_or(""), "orchestrator")?;
            Ok(if reopen { format!("reopened {n}") } else { format!("resolved {n}") })
        }
        "stop_thread" => {
            let n = arg(args, "name").ok_or("name is required")?;
            own_thread(app, key, n)?;
            Ok(if app.stop(n) { "stopped".into() } else { "thread was not running".into() })
        }
        "brain_search" => app.brain_search_agent(key, args),
        "brain_read" => app.brain_read_agent(key, args),
        "brain_write" => app.brain_write_agent(key, args),
        "brain_tidy_propose" => app.brain_tidy_propose(key, args),
        other => Err(format!("unknown tool {other}")),
    }
}

/// The one tool only the local AI setup thread may call (see `handle`'s tools/call gate).
const SETUP_TOOL: &str = "local_ai_request";

/// May session `key` call tool `name`? The one gate for a direct tools/call and for every call
/// inside a batch. A future limit on app tools (for example per local level) goes here.
fn may_call(app: &App, key: &str, name: &str) -> Result<(), String> {
    // local_ai_request: the setup thread "Set up for me" started, and no other session
    // (not the orchestrator or the Command chat either).
    if name == SETUP_TOOL {
        return if app.is_setup_thread(key) { Ok(()) } else {
            Err(format!("{name} is only available to the {} thread started by \"Set up for me\"", crate::local_setup::SETUP_THREAD))
        };
    }
    if COMMAND_TOOLS.contains(&name) {
        return if app.is_command(key) { Ok(()) } else { Err(format!("{name} is only available to the Command chat")) };
    }
    if crate::app::hidden_tools(app.is_command(key)).contains(&name) {
        return Err(format!("{name} isn't available to the Command chat: a workspace's orchestrator keeps its brief, rules and tuning"));
    }
    if name == PIPELINE_TOOL || name == IMAGE_TOOL || name == crate::preview::OPEN_TOOL || name == crate::preview::headless::SCREENSHOT_TOOL || name == crate::preview::github::BUILD_TOOL {
        return if pipeline_ws(app, key).is_some() { Ok(()) } else {
            Err(format!("{name} is only available to a workspace's own orchestrator and threads"))
        };
    }
    if key.starts_with(ORCHESTRATOR)
        || ["update_plan", "ask_user", "show_media", "message_orchestrator", "message_command", "request_user_action", "list_needs_you", "dismiss_need", "list_sessions", "message_session", "request_setting_change", "batch", "plan_usage", "brain_search", "brain_read", "brain_write"].contains(&name)
        || QUEUE_TOOLS.contains(&name)
    {
        Ok(())
    } else {
        Err(format!("{name} is only available to the orchestrator"))
    }
}

/// The tools session `key` is offered (its tools/list).
fn session_tools(app: &App, key: &str) -> Vec<Value> {
    let mut tools = ui_tools().as_array().cloned().unwrap_or_default();
    if app.is_command(key) {
        // Its replies come in through message_command; it never sends one itself.
        tools.retain(|t| t["name"] != "message_command");
    }
    let hidden = crate::app::hidden_tools(app.is_command(key));
    if key.starts_with(ORCHESTRATOR) {
        tools.extend(thread_tools().as_array().cloned().unwrap_or_default());
    }
    if pipeline_ws(app, key).is_some() {
        tools.extend(pipeline_tools().as_array().cloned().unwrap_or_default());
        tools.extend(preview_tools().as_array().cloned().unwrap_or_default());
        tools.push(image_tool());
    }
    if app.is_command(key) {
        tools.extend(command_tools().as_array().cloned().unwrap_or_default());
    }
    tools.retain(|t| !hidden.contains(&t["name"].as_str().unwrap_or_default()));
    if app.is_business(&app.ws_of(key)) {
        tools.extend(queue_tools().as_array().cloned().unwrap_or_default());
        if key.starts_with(ORCHESTRATOR) {
            tools.extend(business_orch_tools().as_array().cloned().unwrap_or_default());
        }
    }
    tools
}

fn session_tool_names(app: &App, key: &str) -> Vec<String> {
    session_tools(app, key).iter().filter_map(|t| t["name"].as_str().map(str::to_string)).collect()
}

/// One call inside a batch: batchable, allowed for this session exactly as a direct call, and
/// offered to it; then the tool's own arm, with its own gates.
async fn batch_one(app: &Arc<App>, key: &str, tool: &str, args: &Value) -> Result<String, String> {
    if !BATCHABLE.contains(&tool) || NEVER_BATCH.contains(&tool) {
        return Err(format!("{tool} can't be batched: call it directly"));
    }
    may_call(app, key, tool)?;
    if !session_tool_names(app, key).iter().any(|n| n == tool) {
        return Err(format!("{tool} isn't offered to this session"));
    }
    call(app, key, tool, args).await
}

/// The `batch` tool. Err only when the batch as a whole is invalid; a failed call is an
/// error in its own entry.
async fn batch(app: &Arc<App>, key: &str, args: &Value) -> Result<String, String> {
    let out = run_batch(args, BATCH_CALL_TIMEOUT, BATCH_TIMEOUT, |tool, a| async move { batch_one(app, key, &tool, &a).await }).await;
    if out.is_ok() {
        // run_batch accepted it, so `calls` is an array of 1 to BATCH_MAX_CALLS.
        let n = args.get("calls").and_then(Value::as_array).map_or(0, Vec::len) as u64;
        app.batch_calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        app.batch_inner.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
    }
    out
}

/// Checks the batch, runs each call through `exec` with the time limits, and builds the
/// output within the size limits.
async fn run_batch<F, Fut>(args: &Value, per_call: Duration, total: Duration, exec: F) -> Result<String, String>
where
    F: Fn(String, Value) -> Fut,
    Fut: std::future::Future<Output = Result<String, String>>,
{
    let calls = args.get("calls").and_then(Value::as_array).ok_or("calls must be an array of calls")?;
    if calls.is_empty() || calls.len() > BATCH_MAX_CALLS {
        return Err(format!("a batch has 1 to {BATCH_MAX_CALLS} calls (got {})", calls.len()));
    }
    let size = serde_json::to_string(calls).map_or(usize::MAX, |s| s.len());
    if size > BATCH_MAX_INPUT {
        return Err(format!("calls too large ({size} bytes, limit {BATCH_MAX_INPUT})"));
    }
    let mut parsed = vec![];
    for (i, c) in calls.iter().enumerate() {
        let n = i + 1;
        let tool = c.get("tool").and_then(Value::as_str).ok_or(format!("call {n}: tool is required"))?;
        if tool == "batch" {
            return Err("a batch can't contain another batch".into());
        }
        if tool.chars().count() > 64 {
            return Err(format!("call {n}: tool name too long"));
        }
        let a = match c.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(v) if v.is_object() => v.clone(),
            Some(_) => return Err(format!("call {n}: arguments must be an object")),
        };
        let id = match c.get("id") {
            None | Some(Value::Null) => Value::Null,
            Some(Value::String(s)) if s.chars().count() <= BATCH_MAX_ID => json!(s),
            Some(_) => return Err(format!("call {n}: id must be a string of at most {BATCH_MAX_ID} characters")),
        };
        parsed.push((id, tool.to_string(), a));
    }
    let sequential = match args.get("mode") {
        None | Some(Value::Null) => false,
        Some(m) if m == "parallel" => false,
        Some(m) if m == "sequential" => true,
        Some(_) => return Err("mode must be parallel or sequential".into()),
    };
    let stop_on_error = match args.get("stop_on_error") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err("stop_on_error must be true or false".into()),
    };
    let start = tokio::time::Instant::now();
    // Read tools have no side effects, so dropping a timed-out call's future is safe.
    let one = |tool: String, a: Value| {
        let fut = exec(tool, a);
        async move {
            let t0 = tokio::time::Instant::now();
            let limit = per_call.min(total.saturating_sub(start.elapsed()));
            let r = if limit.is_zero() {
                Err("timed out".into())
            } else {
                tokio::time::timeout(limit, fut).await.unwrap_or_else(|_| Err("timed out".into()))
            };
            (r, t0.elapsed().as_millis() as u64)
        }
    };
    let results: Vec<(Result<String, String>, u64)> = if sequential {
        let mut out = vec![];
        let mut failed = false;
        for (_, tool, a) in &parsed {
            if failed && stop_on_error {
                out.push((Err("skipped: an earlier call failed".to_string()), 0));
                continue;
            }
            let r = one(tool.clone(), a.clone()).await;
            failed |= r.0.is_err();
            out.push(r);
        }
        out
    } else {
        futures_util::future::join_all(parsed.iter().map(|(_, tool, a)| one(tool.clone(), a.clone()))).await
    };
    // Each entry cut to BATCH_MAX_CALL_RESULT; the whole output kept under BATCH_MAX_OUTPUT,
    // with room kept for the header and a short entry for every call still to come.
    const HEADER_ROOM: usize = 120;
    const SHORT_ENTRY: usize = 800;
    let mut entries = vec![];
    let mut used = 2;
    let mut ok = 0;
    for (i, ((id, tool, _), (r, ms))) in parsed.iter().zip(results).enumerate() {
        let clip = |t: &str| cut_result(t, BATCH_MAX_CALL_RESULT);
        let mut e = match &r {
            Ok(t) => json!({"id": id, "tool": tool, "ok": true, "result": clip(t), "ms": ms}),
            Err(t) => json!({"id": id, "tool": tool, "ok": false, "error": clip(t), "ms": ms}),
        };
        let rest = (parsed.len() - i - 1) * SHORT_ENTRY;
        if used + e.to_string().len() + 1 + rest > BATCH_MAX_OUTPUT - HEADER_ROOM {
            e = json!({"id": id, "tool": tool, "ok": false, "error": "output budget used up", "ms": ms});
        }
        if e["ok"] == true {
            ok += 1;
        }
        used += e.to_string().len() + 1;
        entries.push(e);
    }
    let n = entries.len();
    let errors = n - ok;
    Ok(format!(
        "batch: {n} call{}, {ok} ok, {errors} error{}, {} ms\n{}",
        if n == 1 { "" } else { "s" },
        if errors == 1 { "" } else { "s" },
        start.elapsed().as_millis(),
        Value::Array(entries)
    ))
}

/// Handle one JSON-RPC message for session `key`. Returns None for notifications.
pub async fn handle(app: &Arc<App>, key: &str, msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned()?;
    let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        "initialize" => json!({
            "protocolVersion": params.get("protocolVersion").cloned().unwrap_or(json!("2025-06-18")),
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": "app", "version": env!("CARGO_PKG_VERSION")},
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools": session_tools(app, key)}),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            if name == "approve" {
                let tool = args.get("tool_name").and_then(Value::as_str).unwrap_or("").to_string();
                let input = args.get("input").cloned().unwrap_or(json!({}));
                let decision = app.approve(key, &tool, input).await;
                return Some(json!({"jsonrpc": "2.0", "id": id, "result": {
                    "content": [{"type": "text", "text": decision.to_string()}], "isError": false,
                }}));
            }
            let outcome = match may_call(app, key, name) {
                Ok(()) if name == "batch" => batch(app, key, &args).await,
                Ok(()) => call(app, key, name, &args).await,
                Err(e) => Err(e),
            };
            match outcome {
                Ok(text) => json!({"content": [{"type": "text", "text": text}], "isError": false}),
                Err(e) => json!({"content": [{"type": "text", "text": format!("error: {e}")}], "isError": true}),
            }
        }
        _ => {
            return Some(json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("unknown method {method}")}}));
        }
    };
    Some(json!({"jsonrpc": "2.0", "id": id, "result": result}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(v: Value) -> Vec<String> {
        v.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
    }

    /// Agents (threads and the orchestrator) only reach the app through these tools and the
    /// HTTP API. Neither may be able to approve or reject a queue item.
    #[test]
    fn no_agent_tool_can_decide_a_queue_item() {
        let all: Vec<String> = [ui_tools(), thread_tools(), queue_tools(), business_orch_tools(), command_tools(), pipeline_tools(), preview_tools(), json!([image_tool()])].into_iter().flat_map(names).collect();
        for n in &all {
            // "approve" is Claude Code's permission-prompt tool (tool approvals in the
            // chat), unrelated to the queue.
            if n == "approve" {
                continue;
            }
            assert!(!n.contains("approve") || n == "list_approved" || n == "run_approved", "tool {n} looks like it could approve");
            assert!(!n.contains("reject") && !n.contains("decide"), "tool {n} looks like it could decide");
        }
        assert_eq!(names(queue_tools()), QUEUE_TOOLS.to_vec());
    }

    /// wry defines a global `ipc` in the desktop window; a top-level `ipc` in app.js stops
    /// the whole script from loading there (it still works in a browser, so it's easy to miss).
    #[test]
    fn ui_script_does_not_redeclare_the_ipc_global() {
        let files = [("app.js", include_str!("../ui/app.js")), ("pipe_decide.js", include_str!("../ui/pipe_decide.js")),
            ("pipe_items.js", include_str!("../ui/pipe_items.js")), ("pipe_cast.js", include_str!("../ui/pipe_cast.js")),
            ("pipe_review.js", include_str!("../ui/pipe_review.js")), ("pipe_compare.js", include_str!("../ui/pipe_compare.js")),
            ("pipe_board.js", include_str!("../ui/pipe_board.js")), ("pipe_status.js", include_str!("../ui/pipe_status.js")),
            ("pipe_sheet.js", include_str!("../ui/pipe_sheet.js")), ("pipe_check.js", include_str!("../ui/pipe_check.js")),
            ("pipe_watch.js", include_str!("../ui/pipe_watch.js")), ("pipe_export.js", include_str!("../ui/pipe_export.js")),
            ("pipe_start.js", include_str!("../ui/pipe_start.js")), ("pipe_trail.js", include_str!("../ui/pipe_trail.js")),
            ("pipe_phone.js", include_str!("../ui/pipe_phone.js"))];
        for (name, js) in files {
            for decl in ["function ipc(", "const ipc ", "let ipc ", "var ipc ", "class ipc "] {
                assert!(!js.lines().any(|l| l.starts_with(decl)), "{name} declares a top-level `ipc`: {decl}");
            }
        }
    }

    /// One UI send site per pipeline decision op (wave-3 plan S0): across every ui/*.js,
    /// exactly one `ipcCall("pipeline_decide"` (in `pipeSend`) and one `ipcCall("pipeline_pick"`
    /// (in `pipePick`), both in app.js, so no module (batch review, keys) adds its own path.
    /// review-w3-s0 LOW-1: the op names themselves are counted, whatever the quotes.
    #[test]
    fn pipeline_decisions_have_one_ui_send_site_each() {
        let ui: Vec<(String, String)> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/ui")).unwrap().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "js"))
            .map(|e| (e.file_name().to_string_lossy().to_string(), std::fs::read_to_string(e.path()).unwrap())).collect();
        assert!(ui.iter().any(|(n, _)| n == "app.js") && ui.len() >= 9, "ui/*.js not found");
        // The bare op name, so every quote style (", ', `) is caught: once in all of ui/, in
        // app.js, and that once is inside the send-site function below. A name built from parts
        // ("pipeline_" + "decide") isn't seen here. The seal admits window code, so review must
        // catch it; pipe_review.js, pipe_board.js and pipe_sheet.js also ban ipcCall outright.
        for op in ["pipeline_decide", "pipeline_pick"] {
            let sites: Vec<(&str, usize)> = ui.iter().map(|(n, js)| (n.as_str(), js.matches(op).count())).filter(|(_, c)| *c > 0).collect();
            assert_eq!(sites, [("app.js", 1)], "{op}: named once in ui/*.js, in app.js's send site");
        }
        let app = include_str!("../ui/app.js").replace("\r\n", "\n");
        assert!(app.contains("function pipeSend(pid, item, stage, verdict, fingerprint, note) {\n  return ipcCall(\"pipeline_decide\", { pipeline: pid, item, stage, verdict, fingerprint, note });\n}"),
            "pipeSend is the decide send site");
        assert!(app.contains("function pipePick(pid, item, stage, choice, fingerprint) {\n  return ipcCall(\"pipeline_pick\", { pipeline: pid, item, stage, choice, fingerprint });\n}"),
            "pipePick is the pick send site");
    }

    /// The phone feed is read-only, except the signed decide route: every other
    /// /api/business route is a GET, and decide only goes through phone_decide (which
    /// checks the signature before anything is decided).
    #[test]
    fn business_feed_routes_are_read_only() {
        let web = include_str!("web.rs");
        let routes: Vec<&str> = web.lines().filter(|l| l.contains(".route(\"/api/business")).collect();
        assert!(routes.len() >= 5, "feed routes not found");
        for r in routes {
            // The phone's write routes: each goes through its phone_* handler, which checks a
            // signature where it matters (decide, unpause, done) or can't decide anything
            // (revise drafts, pause stops, file adds a file).
            if let Some(h) = ["/decide\"", "/revise\"", "/pause\"", "/unpause\"", "/file\"", "/done\""].iter().find(|h| r.contains(*h)) {
                let handler = match *h { "/decide\"" => "phone_decide", "/revise\"" => "phone_revise", "/pause\"" => "phone_pause",
                    "/unpause\"" => "phone_unpause", "/file\"" => "phone_manual_file", _ => "phone_manual_done" };
                assert!(r.contains(&format!("post({handler})")), "{h} must go through {handler}: {r}");
                continue;
            }
            assert!(r.contains(", get(") && !r.contains("post(") && !r.contains("patch(") && !r.contains("delete("), "not read-only: {r}");
        }
    }

    /// Only the user creates, widens or approves cross-workspace rules: no tool for it, and
    /// the MCP handlers never call the window-only functions.
    #[test]
    fn no_agent_tool_can_allow_cross_workspace_messages() {
        let all: Vec<String> = [ui_tools(), thread_tools(), queue_tools(), business_orch_tools(), command_tools(), pipeline_tools(), preview_tools(), json!([image_tool()])].into_iter().flat_map(names).collect();
        for n in &all {
            assert!(!n.contains("rule") && !n.contains("allow") && !n.contains("xws"), "tool {n} looks like it could set a message rule");
        }
        let me = include_str!("mcp.rs");
        let body = &me[..me.find("#[cfg(test)]").unwrap()];
        for f in ["xws_user", "xws_decide", "xws_rule_add", "xws_rule_revoke", "xws_set_allow_all"] {
            assert!(!body.contains(f), "mcp.rs must not call {f}");
        }
    }

    /// Only the user approves or denies a setting change: no tool for it, the MCP handlers
    /// never call the window-only functions, and web.rs can't either.
    #[test]
    fn no_agent_or_http_path_can_approve_a_setting_change() {
        let all: Vec<String> = [ui_tools(), thread_tools(), queue_tools(), business_orch_tools(), command_tools(), pipeline_tools(), preview_tools(), json!([image_tool()])].into_iter().flat_map(names).collect();
        assert!(all.iter().any(|n| n == "request_setting_change"));
        for n in &all {
            assert!(!n.contains("setting") || n == "request_setting_change", "tool {n} looks like it could change settings");
        }
        let me = include_str!("mcp.rs");
        let body = &me[..me.find("#[cfg(test)]").unwrap()];
        let web = include_str!("web.rs");
        for f in ["setreq_user", "setreq_decide", "setreq_revert_cancel", "setting_apply", "SetDecision", "setting_req",
            // 0.7.3: the phone's signed settings changes, setreq answers and the switches.
            "settings_apply", "setreq_v1_answer", "set_phone_switch"] {
            assert!(!body.contains(f), "mcp.rs must not call {f}");
            assert!(!web.contains(f), "web.rs must not call {f}");
        }
        assert!(include_str!("main.rs").contains("\"setting_req\" =>"), "handle_ipc must handle setting_req");
    }

    /// Only the user's Send in the window delivers a Command draft: no tool sends one, and
    /// neither the MCP handlers nor web.rs call the window-only function.
    #[test]
    fn no_agent_or_http_path_can_send_a_command_draft() {
        let all: Vec<String> = [ui_tools(), thread_tools(), queue_tools(), business_orch_tools(), command_tools(), pipeline_tools(), preview_tools(), json!([image_tool()])].into_iter().flat_map(names).collect();
        for n in &all {
            assert!(!n.contains("send_draft") && !(n.contains("draft") && n != "draft_workspace_prompt"), "tool {n} looks like it could send a draft");
        }
        let me = include_str!("mcp.rs");
        let body = &me[..me.find("#[cfg(test)]").unwrap()];
        let web = include_str!("web.rs");
        for f in ["cmd_draft_user", "cmd_drafts"] {
            assert!(!body.contains(f), "mcp.rs must not call {f}");
            assert!(!web.contains(f), "web.rs must not call {f}");
        }
        assert!(!web.contains("draft\""), "web.rs must not have a draft route");
        let main = include_str!("main.rs");
        assert!(main.contains("\"cmd_draft\" =>") && main.contains("app.cmd_draft_user("), "handle_ipc must handle cmd_draft");
        assert_eq!(names(command_tools()), COMMAND_TOOLS.to_vec());
    }

    /// Only the user approves or redoes a pipeline stage (content pipelines P13, design §4):
    /// the window's handle_ipc hands `pipeline_decide` a WindowSeal; no MCP tool, web.rs route
    /// or API handler calls it, and no agent tool is about pipeline decisions.
    #[test]
    fn no_agent_or_http_path_can_decide_a_pipeline_stage() {
        let me = include_str!("mcp.rs");
        let body = &me[..me.find("#[cfg(test)]").unwrap()];
        let web = include_str!("web.rs");
        for f in ["pipeline_decide", "pipeline_set_gate", "pipeline_gate", "pipeline_pick", "pipeline_archive", "pipeline_decisions", "test_seal",
                  "pipeline_open_folder", "pipeline_report", "pipeline_template"] {
            assert!(!body.contains(f), "mcp.rs must not call {f}");
            assert!(!web.contains(f), "web.rs must not call {f}");
        }
        let api: Vec<(String, String)> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api")).unwrap().flatten()
            .map(|e| (e.path().display().to_string(), std::fs::read_to_string(e.path()).unwrap_or_default())).collect();
        assert!(api.len() > 5, "src/api not found");
        for (name, src) in &api {
            for f in [".pipeline_decide(", ".pipeline_set_gate(", ".pipeline_pick(", ".pipeline_archive(", ".pipeline_open_folder(", ".pipeline_report(", ".pipeline_template("] {
                assert!(!src.contains(f), "{name} must not call {f}");
            }
        }
        let all: Vec<String> = [ui_tools(), thread_tools(), queue_tools(), business_orch_tools(), command_tools(), pipeline_tools(), preview_tools(), json!([image_tool()])].into_iter().flat_map(names).collect();
        assert_eq!(all.iter().filter(|n| n.starts_with("pipeline")).collect::<Vec<_>>(), ["pipeline_update"]);
        let main = include_str!("main.rs");
        assert!(main.contains("\"pipeline_decide\" =>") && main.contains("app.pipeline_decide(&WindowSeal(()), "), "handle_ipc decides with the window's seal");
        assert!(!main[..main.find("const USER_OPS").unwrap() + 400].contains("\"pipeline_decide\""), "not a USER_OPS op (those run without a seal)");
        assert!(main.contains("\"pipeline_gate\" =>") && main.contains("app.pipeline_set_gate(&WindowSeal(()), "), "handle_ipc sets a gate with the window's seal");
        assert!(!main[..main.find("const USER_OPS").unwrap() + 400].contains("\"pipeline_gate\""), "not a USER_OPS op");
        assert!(main.contains("\"pipeline_pick\" =>") && main.contains("app.pipeline_pick(&WindowSeal(()), "), "handle_ipc picks with the window's seal");
        assert!(!main[..main.find("const USER_OPS").unwrap() + 400].contains("\"pipeline_pick\""), "not a USER_OPS op");
        assert!(main.contains("\"pipeline_archive\" =>") && main.contains("app.pipeline_archive(&WindowSeal(()), "), "handle_ipc archives with the window's seal");
        assert!(!main[..main.find("const USER_OPS").unwrap() + 400].contains("\"pipeline_archive\""), "not a USER_OPS op");
        let side = include_str!("app/pipeline_app.rs");
        assert!(side.contains("pub fn pipeline_decide(self: &Arc<Self>, _window: &crate::WindowSeal,"), "pipeline_decide needs the window's proof");
        assert!(side.contains("pub fn pipeline_set_gate(self: &Arc<Self>, _window: &crate::WindowSeal,"), "pipeline_set_gate needs the window's proof");
        assert!(side.contains("pub fn pipeline_pick(self: &Arc<Self>, _window: &crate::WindowSeal,"), "pipeline_pick needs the window's proof");
        assert!(side.contains("    fn decide_checked(&self,"), "the shared checks are private: only the sealed entry points reach them");
        // Wave 5 (S2a): the phone's entry points are called only by the signed intent routes
        // (and the tests of the two); `Compare::None` (no fingerprint) comes only from a
        // phone's `Via::Phone`, built only in those entry points.
        assert!(side.contains("pub(crate) fn pipeline_decide_by(self: &Arc<Self>,") && side.contains("pub(crate) fn pipeline_pick_by(self: &Arc<Self>,"));
        let allowed = ["v1_pipeline_intents.rs", "v1_pipeline_intent_tests.rs", "pipeline_lock_tests.rs"];
        let mut dirs = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        let mut seen = 0;
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    dirs.push(p);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    seen += 1;
                    let src = std::fs::read_to_string(&p).unwrap();
                    let name = p.file_name().unwrap().to_string_lossy().to_string();
                    // Built here, so this file doesn't name them itself. Any call form
                    // (`app.x(`, `App::x(`, `Self::x(`): every `x(` that isn't the definition.
                    for f in ["pipeline_decide", "pipeline_pick"].map(|f| format!("{f}_by(")) {
                        let calls = src.matches(&f).count() - src.matches(&format!("fn {f}")).count();
                        assert!(calls == 0 || allowed.contains(&name.as_str()), "{} must not call {f}", p.display());
                    }
                }
            }
        }
        assert!(seen > 100, "src not found");
        let code: Vec<&str> = side.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        let none: Vec<&&str> = code.iter().filter(|l| l.contains("Compare::None") && !l.contains("matches!(compare, Compare::None)")).collect();
        assert!(none.len() == 1 && none[0].contains("Via::Phone(etag) => (Compare::None,"), "Compare::None only from Via::Phone: {none:?}");
        let phone: Vec<&&str> = code.iter().filter(|l| l.contains("Via::Phone(") && !l.contains("Via::Phone(etag) =>") && !l.contains("Via::Phone(_) =>")).collect();
        assert!(phone.len() == 2 && phone.iter().all(|l| l.contains("self.decide_core(&w.path,")), "Via::Phone only in the _by entry points: {phone:?}");
        let status = include_str!("app/pipeline_status.rs");
        assert!(status.contains("pub fn pipeline_archive(self: &Arc<Self>, _w: &crate::WindowSeal,"), "pipeline_archive needs the window's proof");
        // Wave 4 (S0): open folder (P28), report (P29) and template (P4) are window-only too.
        let export = include_str!("app/pipeline_export.rs");
        let start = include_str!("app/pipeline_start.rs");
        for (op, src) in [("pipeline_open_folder", export), ("pipeline_report", export), ("pipeline_template", start)] {
            assert!(main.contains(&format!("\"{op}\" =>")) && main.contains(&format!("app.{op}(&WindowSeal(()), ")), "handle_ipc runs {op} with the window's seal");
            assert!(!main[..main.find("const USER_OPS").unwrap() + 400].contains(&format!("\"{op}\"")), "{op} is not a USER_OPS op");
            assert!(src.contains(&format!("pub fn {op}(self: &Arc<Self>, _w: &crate::WindowSeal,")), "{op} needs the window's proof");
        }
        // Tests never reach Explorer: the real opener exists only outside cfg(test).
        let real = export.find("fn explorer(").expect("the real opener");
        assert!(export[..real].trim_end().ends_with("#[cfg(not(test))]"), "the real opener is cfg(not(test))");
        assert!(export.replace("\r\n", "\n").contains("#[cfg(test)]\n    {\n        record\n    }"), "opener() is the recording stub under cfg(test)");
        assert_eq!(export.matches("explorer.exe").count(), 1, "Explorer named once, in explorer_exe() (the resolver; the spawn stays cfg(not(test)))");
    }

    /// Only the user approves a local AI download or GPU run: the window's handle_ipc mints
    /// `Approved`; mcp.rs and web.rs never call the window-only functions (design §8.4).
    #[test]
    fn no_agent_or_http_path_can_approve_a_local_ai_download() {
        let me = include_str!("mcp.rs");
        let body = &me[..me.find("#[cfg(test)]").unwrap()];
        let web = include_str!("web.rs");
        // The HTTP API's handlers too (phone intents, v1 routes).
        let api: Vec<(String, String)> = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/api")).unwrap().flatten()
            .map(|e| (e.path().display().to_string(), std::fs::read_to_string(e.path()).unwrap_or_default())).collect();
        assert!(api.len() > 5, "src/api not found");
        for f in ["local_ai_user", "local_setup_start", "setup_thread_create", "Approved::by_window", "local_ai_req\"", "WindowSeal"] {
            assert!(!body.contains(f), "mcp.rs must not call {f}");
            assert!(!web.contains(f), "web.rs must not call {f}");
        }
        // routes.rs only classifies the op names; no api file may call the functions (api/mod.rs's own
        // test already proves only main.rs's window_entry builds a WindowSeal).
        for f in [".local_ai_user(", ".local_setup_start(", ".setup_thread_create(", "Approved::by_window"] {
            for (name, src) in &api {
                assert!(!src.contains(f), "{name} must not call {f}");
            }
        }
        let main = include_str!("main.rs");
        assert!(main.contains("\"local_ai_req\" =>") && main.contains("\"local_setup_start\" =>"), "handle_ipc must handle the local AI ops");
        let helpers = include_str!("local_setup.rs");
        let code = &helpers[..helpers.find("#[cfg(test)]").unwrap()];
        assert_eq!(code.matches("Approved { action }").count(), 1, "Approved is built only in by_window");
        let app_side = include_str!("app/local_setup_app.rs");
        let code = &app_side[..app_side.find("#[cfg(test)]").unwrap()];
        assert_eq!(code.matches("Approved::by_window(").count(), 1, "only local_ai_user mints an approval");
    }

    /// Pairing is the window's (§1.3): src/api holds the one pre-auth route, so nothing there
    /// (nor mcp.rs or web.rs) may start, confirm, cancel or end a pairing, or open the QR
    /// window. The route's only way in is `pairing_answer` (review-073b-q MED).
    #[test]
    fn no_agent_or_http_path_can_drive_pairing() {
        use crate::test_scan::production;
        // Production code only: test files are skipped, inline test modules cut.
        let mut files: Vec<(String, String)> = crate::test_scan::sources().into_iter()
            .filter(|(n, _)| (n.starts_with("api/") && !n.ends_with("tests.rs")) || n == "mcp.rs" || n == "web.rs")
            .map(|(n, s)| { let p = production(&n, &s); (n, p) }).collect();
        assert!(files.len() > 12, "src/api not found");
        files.sort();
        let window_only = [
            ".client_enroll_begin(", ".client_enroll_begin_qr(", ".client_enroll_bundle(", ".client_enroll_ask(",
            ".client_enroll_confirm(", ".client_enroll_cancel(", ".qr_window_ended(", ".pairing_shutdown(",
            ".client_set_grants(", ".client_grants_ask(", ".allow_ask(",
            "native_qr::open(", "native_qr::close(", "native_qr::answered(", "native_allow::ask(",
        ];
        for (name, code) in &files {
            for f in window_only {
                assert!(!code.contains(f), "{name} must not call {f}: pairing is the window's");
            }
        }
        // The pre-auth route reaches the App only through pairing_answer.
        let routes = &files.iter().find(|(n, _)| n.ends_with("v1_routes.rs")).expect("v1_routes.rs").1;
        let block = &routes[routes.find("pub async fn pairing(").expect("the pairing route")..];
        let block = &block[..block.find("\n}").unwrap_or(block.len())];
        let app_calls: Vec<&str> = block.match_indices("app.").map(|(i, _)| &block[i..(i + 24).min(block.len())]).collect();
        assert!(app_calls.iter().all(|c| c.starts_with("app.store.lock()") || c.starts_with("app.v1.qr_slots") || c.starts_with("app.pairing_answer(")), "{app_calls:?}");
    }

    #[test]
    fn http_api_has_no_route_to_queue_decisions() {
        let web = include_str!("web.rs");
        for f in ["queue_decide", "queue_approve_low_risk", "set_workspace_kind", "set_outbound_paused", "set_workspace_paused", "vault_set", "vault_remove", "preview_secret_set", "preview_secret_clear", ".set_app(", ".remove_app(", "set_budget", "schedule_user", "set_capacity_settings", "inbox_from_clipboard", "set_notify", "queue_user_done", "set_phone_feed", "phone_enroll", "phone_revoke", "client_enroll", "qr_window_ended", "pairing_shutdown", "pairing_answer", "client_revoke", "client_clear_suspect", "client_set_chat_intent_only", "client_set_grants", "client_grants_ask", "set_phone_decide", "line_user", "need_user", "need_answer", "set_busy", "set_digests", "digest_now", "xws_user", "xws_decide", "xws_rule_add", "xws_rule_revoke", "xws_set_allow_all", "setreq_user", "setreq_decide", "setreq_revert_cancel", "settings_apply", "setreq_v1_answer", "set_phone_switch", "set_permission_in", "set_mix_in", "set_lesson_scope_in", "set_notify_in", "set_digests_in", "submit_orchestrator", "send_to_thread", "edit_message", "app.answer(", "set_project_permission", "set_thread_permission", "create_thread", "set_mix", "configure_thread", "configure_orchestrator", "reset_orchestrator", "delete_thread", "remove_queued", "send_now", "clear_queue", "download_and_launch", "save_resumes_for_update", "quit_app", "save_lessons", "save_notes", "import_project", "close_workspace", "cmd_draft_user", "handle_ipc", "brain_pin_user", "brain_set_commit", "brain_open_obsidian", "brain_list_json", "brain_note_json", "brain_tidy_apply", "brain_tidy_diff_json"] {
            assert!(!web.contains(f), "web.rs must not call {f}: agents can reach the HTTP API");
        }
    }

    /// Device preview tokens (design §5) are set and cleared only by the window's IPC: no MCP
    /// tool, HTTP route (src/api, web.rs) or other agent path calls them or the vault's
    /// app-level writes, and handle_ipc hands them the window's seal.
    #[test]
    fn no_agent_or_http_path_can_set_preview_secrets() {
        use crate::test_scan::production;
        let files: Vec<(String, String)> = crate::test_scan::sources().into_iter()
            .filter(|(n, _)| n != "main.rs" && n != "app.rs" && n != "vault.rs")
            .map(|(n, s)| { let p = production(&n, &s); (n, p) }).collect();
        assert!(files.iter().any(|(n, _)| n == "mcp.rs") && files.iter().any(|(n, _)| n == "web.rs") && files.iter().any(|(n, _)| n.starts_with("api/")), "sources not found");
        for (name, code) in &files {
            for f in ["preview_secret_set(", "preview_secret_clear(", ".set_app(", ".remove_app("] {
                assert!(!code.contains(f), "{name} must not call {f}: preview tokens are the window's");
            }
        }
        let main = include_str!("main.rs");
        assert!(main.contains("app.preview_secret_set(&WindowSeal(()), ") && main.contains("app.preview_secret_clear(&WindowSeal(()), "), "handle_ipc sets and clears with the window's seal");
        let app = include_str!("app.rs");
        assert!(app.contains("pub fn preview_secret_set(&self, seal: &crate::WindowSeal,") && app.contains("pub fn preview_secret_clear(&self, seal: &crate::WindowSeal,"), "both need the window's seal");
        let vault = include_str!("vault.rs");
        assert!(vault.contains("pub fn set_app(&self, _seal: &crate::WindowSeal,") && vault.contains("pub fn remove_app(&self, _seal: &crate::WindowSeal,"), "the vault's app-level writes need the window's seal");
        assert!(!MCP_TOOL_ALLOWLIST.iter().any(|t| t.contains("secret")), "no MCP tool for secrets");
    }

    /// Agents hold the HTTP token, so no HTTP route may speak as the user (send, edit, answer,
    /// a thread with a task, permission levels, the effort cap, the API key), spend (the API
    /// backend, the plan/API mix, model/effort/backend of a session) or destroy (installing an
    /// update, resetting the orchestrator, deleting a thread, removing queued messages).
    /// Those are IPC only.
    #[test]
    fn http_api_has_no_route_that_acts_as_the_user() {
        let web = include_str!("web.rs");
        assert!(!web.contains("\"you\""), "web.rs must not act as \"you\"");
        for r in ["\"/api/send\"", "\"/api/answer\"", "\"/api/edit\"", "\"/api/permission\"", "\"/api/threads", "\"/api/mix\"",
            "\"/api/update/install\"", "\"/api/orchestrator\"", "\"/api/queue\"", "\"/api/lessons\"", "\"/api/notes\"", "\"/api/import\"",
            "\"/api/workspace/close\""] {
            assert!(!web.contains(r), "web.rs must not have the route {r}");
        }
        assert!(web.contains("USER_ONLY_SETTINGS"), "/api/settings must refuse the gate and secret settings");
        for k in ["max_effort", "permission_default", "api_key", "clear_api_key", "orch_backend", "thread_backend", "api_mix",
            "local_url", "local_token", "local_models", "local_slots", "local_levels", "local_context", "local_uncensored", "local_uncensored_ok", "local_bash_allow",
            "local_enabled", "local_model_mode", "local_model_path", "local_engine"] {
            assert!(crate::app::USER_ONLY_SETTINGS.contains(&k), "{k} must be window-only");
        }
        let main = include_str!("main.rs");
        for op in ["\"send\"", "\"edit\"", "\"answer\"", "\"thread_create\"", "\"permission\"", "\"settings_user\"",
            "\"mix\"", "\"configure\"", "\"orch_reset\"", "\"thread_delete\"", "\"queue_msg\"", "\"update_install\"",
            "\"brief_note_user\"", "\"lessons_user\"", "\"import\"", "\"workspace_close\"", "\"local_test\"", "\"brain_pin\"", "\"brain_commit\"", "\"brain_open\"", "\"brain_list\"", "\"brain_note\"", "\"brain_tidy_apply\"", "\"brain_tidy_diff\""] {
            assert!(main.contains(op), "handle_ipc must handle {op}");
        }
    }

    /// The full tool set equals MCP_TOOL_ALLOWLIST, and the call handler dispatches no name
    /// outside it (design §6.3, R10).
    #[test]
    fn mcp_tool_set_is_exactly_the_allowlist() {
        use std::collections::BTreeSet;
        let all: Vec<String> = [ui_tools(), thread_tools(), queue_tools(), business_orch_tools(), command_tools(), pipeline_tools(), preview_tools(), json!([image_tool()])].into_iter().flat_map(names).collect();
        let listed: BTreeSet<&str> = all.iter().map(String::as_str).collect();
        assert_eq!(listed.len(), all.len(), "a tool is listed twice");
        let allowed: BTreeSet<&str> = MCP_TOOL_ALLOWLIST.iter().copied().collect();
        assert_eq!(allowed.len(), MCP_TOOL_ALLOWLIST.len(), "a name is in MCP_TOOL_ALLOWLIST twice");
        assert_eq!(listed, allowed, "the MCP tool set changed: review the new tool, then update MCP_TOOL_ALLOWLIST");
        let me = include_str!("mcp.rs").replace("\r\n", "\n");
        let start = me.find("async fn call(").unwrap();
        let body = &me[start..start + me[start..].find("\n}\n").unwrap()];
        let mut arms = 0;
        for line in body.lines().filter(|l| l.starts_with("        \"") && l.contains("=>")) {
            for name in line.split("=>").next().unwrap().split('|') {
                // `"name"`, or `"name" if guard`.
                let name = name.trim().trim_start_matches('"');
                let name = &name[..name.find('"').unwrap_or(name.len())];
                arms += 1;
                assert!(allowed.contains(name), "call() dispatches {name}, which isn't in MCP_TOOL_ALLOWLIST");
            }
        }
        assert!(arms >= 40, "found only {arms} dispatch arms: the parser broke");
    }
}

#[cfg(test)]
mod cut_tests {
    use crate::vault::tests::{add_secret, leak};

    /// read_thread cuts a result at MAX_RESULT_CHARS bytes: a secret across the cut is
    /// redacted before it.
    #[test]
    fn read_thread_redacts_before_the_cut() {
        let secret = "cut_readth_Gk7Ys2Wn9Fe4";
        add_secret("CUT_READTH", secret);
        for k in [6, 12, secret.len() - 1] {
            let out = super::cut_result(&format!("{}{secret} tail", "q".repeat(super::MAX_RESULT_CHARS - k)), super::MAX_RESULT_CHARS);
            assert_eq!(leak(&out, secret), None, "cut {k} bytes in");
        }
        assert!(super::cut_result(&"q".repeat(super::MAX_RESULT_CHARS + 5), super::MAX_RESULT_CHARS).ends_with("...[truncated]"));
    }

    /// H5: a model change waiting for its handoff shows in list_threads/read_thread.
    #[test]
    fn summary_shows_a_pending_model_change() {
        let (app, ws, _) = crate::app::v1_test_app();
        let mut t = app.create_thread(&ws, "pm", None, None, Some("opus"), None).unwrap();
        assert!(!super::summary(&app, &t).contains("after handoff"), "{}", super::summary(&app, &t));
        t.next_model = Some("sonnet".into());
        assert!(super::summary(&app, &t).contains("model=opus (-> sonnet after handoff),"), "{}", super::summary(&app, &t));
    }

    /// generate_image is listed for a workspace's orchestrator, refuses while image_gen is off
    /// (the default) with how to turn it on, and checks the prompt only once it's on. The prompts
    /// here are empty or bad, so even without the off guard nothing could reach a real Codex.
    #[tokio::test]
    async fn generate_image_is_off_by_default() {
        let (app, _ws, orch) = crate::app::v1_test_app();
        let call = |args: serde_json::Value| {
            let (app, orch) = (app.clone(), orch.clone());
            async move {
                let r = super::handle(&app, &orch, &serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "generate_image", "arguments": args}})).await.unwrap();
                (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
            }
        };
        let r = super::handle(&app, &orch, &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
        assert!(r["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "generate_image"));
        assert_eq!(app.settings().image_gen, "off");
        let (err, text) = call(serde_json::json!({"prompt": ""})).await;
        assert!(err && text.contains("image generation is off") && text.contains("Settings"), "{text}");
        assert!(app.update_settings(&serde_json::json!({"image_gen": "agy"})).is_err(), "providers are chatgpt and google");
        assert!(app.update_settings(&serde_json::json!({"image_gen_any_provider": "yes"})).is_err(), "a bool only");
        assert!(!app.settings().image_gen_any_provider, "another provider per call is off by default");
        assert!(crate::app::USER_ONLY_SETTINGS.contains(&"image_gen_any_provider"), "window-only");
        assert!(app.update_settings(&serde_json::json!({"image_gen_daily_cap": 0})).is_err());
        assert!(app.update_settings(&serde_json::json!({"image_gen_daily_cap": crate::imagegen::CAP_MAX + 1})).is_err());
        app.update_settings(&serde_json::json!({"image_gen": "chatgpt", "image_gen_daily_cap": 3})).unwrap();
        assert_eq!((app.settings_json()["image_gen"].as_str(), app.settings().image_gen_daily_cap), (Some("chatgpt"), 3));
        let (err, text) = call(serde_json::json!({"prompt": "a\u{7}b"})).await;
        assert!(err && text.contains("control character"), "{text}");
    }

    /// Task files are the orchestrator's: a thread neither sees task_create/task_update nor
    /// can call them, and a refused call writes nothing.
    #[tokio::test]
    async fn task_tools_are_orchestrator_only() {
        let (app, ws, orch) = crate::app::v1_test_app();
        let list = |key: String| {
            let app = app.clone();
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
                r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>()
            }
        };
        let call = |key: String, name: &'static str, args: serde_json::Value| {
            let app = app.clone();
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": name, "arguments": args}})).await.unwrap();
                (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
            }
        };
        let worker = list("t-worker".into()).await;
        assert!(!worker.iter().any(|n| n.starts_with("task_")), "{worker:?}");
        let task_file = std::path::Path::new(&ws).join(".orchestrator/tasks/task-1.md");
        let (err, text) = call("t-worker".into(), "task_create", serde_json::json!({"title": "sneaky"})).await;
        assert!(err && text.contains("only available to the orchestrator"), "{text}");
        assert!(!std::path::Path::new(&ws).join(".orchestrator").exists(), "a refused call writes nothing");
        let (err, _) = call("t-worker".into(), "task_update", serde_json::json!({"task": "task-1", "status": "x"})).await;
        assert!(err);
        // The orchestrator can.
        let o = list(orch.clone()).await;
        assert!(o.contains(&"task_create".to_string()) && o.contains(&"task_update".to_string()));
        let (err, text) = call(orch.clone(), "task_create", serde_json::json!({"title": "real"})).await;
        assert!(!err && text.contains("task-1"), "{text}");
        assert!(text.contains("
WARNING:") && text.contains("no status"), "no status warns: {text}");
        assert!(task_file.exists());
        let (err, text) = call(orch.clone(), "task_update", serde_json::json!({"task": "task-1", "status": "step 1"})).await;
        assert!(!err && !text.contains("WARNING"), "a task with a status doesn't warn: {text}");
        let (err, text) = call(orch.clone(), "task_update", serde_json::json!({"task": "../task-1", "status": "x"})).await;
        assert!(err && text.contains("not a task id"), "{text}");
        // W3c: task_split is the orchestrator's too, and writes only inside .orchestrator/tasks/.
        assert!(!worker.contains(&"task_split".to_string()) && o.contains(&"task_split".to_string()));
        let split = serde_json::json!({"task": "task-1", "subtasks": [{"title": "a", "files": ["src/a.rs:1-9"],
            "steps": [{"text": "edit", "acceptance": "ok", "verify": "cargo test -q a"}]}]});
        let (err, _) = call("t-worker".into(), "task_split", split.clone()).await;
        assert!(err);
        let (err, text) = call(orch.clone(), "task_split", serde_json::json!({"task": "task-1", "subtasks": [{"title": "a", "files": ["../x.rs"]}]})).await;
        assert!(err && text.contains("relative"), "{text}");
        let (err, text) = call(orch.clone(), "task_split", split).await;
        assert!(!err && text.contains(".orchestrator/tasks/task-1-1.md"), "{text}");
        assert!(text.contains("
WARNING:") && text.contains("task-1-1 has no goal") && !text.contains("no tests or steps"), "{text}");
        let full = serde_json::json!({"task": "task-1", "subtasks": [{"title": "b", "goal": "g", "tests": ["t"]}]});
        let (err, text) = call(orch.clone(), "task_split", full).await;
        assert!(!err && !text.contains("WARNING"), "a complete subtask doesn't warn: {text}");
        let sub = crate::tasks::load_subtask(std::path::Path::new(&ws), 1, 1).unwrap();
        assert_eq!((sub.files[0].lines.as_str(), sub.steps[0].verify.as_str()), ("1-9", "cargo test -q a"));
    }

    /// pipeline_update writes only the caller's own workspace (taken from its key, never an
    /// argument): a session of another workspace changes its own files, not this one's; an
    /// unknown key and the Command chat can't call it; a write announces itself to the window.
    #[tokio::test]
    async fn pipeline_update_is_scoped_to_the_callers_workspace() {
        let (app, ws, orch) = crate::app::v1_test_app();
        let other = std::path::Path::new(&ws).parent().unwrap().join("other");
        std::fs::create_dir_all(&other).unwrap();
        let other = other.to_string_lossy().to_string();
        {
            let mut st = app.store.lock().unwrap();
            st.orchestrators.insert(orch.clone(), crate::store::OrchRow { workspace: ws.clone(), ..Default::default() });
            st.threads.push(crate::store::ThreadRow { name: "t-a".into(), workspace: ws.clone(), ..Default::default() });
            st.threads.push(crate::store::ThreadRow { name: "t-b".into(), workspace: other.clone(), ..Default::default() });
        }
        let call = |key: &str, args: serde_json::Value| {
            let (app, key) = (app.clone(), key.to_string());
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "pipeline_update", "arguments": args}})).await.unwrap();
                (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
            }
        };
        let listed = |key: &str| {
            let (app, key) = (app.clone(), key.to_string());
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
                r["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "pipeline_update")
            }
        };
        let file = |w: &str| std::path::Path::new(w).join(".orchestrator/pipelines/p.json");
        let mut rx = app.hub.tx.subscribe();
        let make = serde_json::json!({"pipeline": "p", "stages": [{"id": "s"}], "items": [{"id": "i"}]});
        assert!(listed(&orch).await && listed("t-a").await);
        let (err, text) = call("t-a", make.clone()).await;
        assert!(!err && text.starts_with("created"), "{text}");
        let mine = std::fs::read(file(&ws)).unwrap();
        let ev: serde_json::Value = serde_json::from_str(&rx.try_recv().unwrap()).unwrap();
        assert_eq!((ev["kind"].as_str(), ev["id"].as_str(), ev["workspace"].as_str()), (Some("pipeline"), Some("p"), Some(ws.as_str())));
        // Another workspace's thread: its call lands in its own workspace; this one's file is untouched.
        let (err, text) = call("t-b", serde_json::json!({"pipeline": "p", "stages": [{"id": "s", "gate": "auto"}], "items": [{"id": "x"}]})).await;
        assert!(!err, "{text}");
        assert!(file(&other).exists());
        assert_eq!(std::fs::read(file(&ws)).unwrap(), mine, "another workspace's key changed this workspace");
        let (err, text) = call("t-b", serde_json::json!({"pipeline": "p", "workspace": ws})).await;
        assert!(err && text.contains("unknown field"), "{text}");
        // The orchestrator of this workspace can too.
        let (err, text) = call(&orch, serde_json::json!({"pipeline": "p", "updates": [{"item": "i", "stage": "s", "status": "working"}]})).await;
        assert!(!err, "{text}");
        // The Command chat (a known key whose folder is the Command home) is refused, nothing written.
        let (ck, cdir) = (app.command_key(), app.command_dir());
        std::fs::create_dir_all(&cdir).unwrap();
        app.store.lock().unwrap().orchestrators.insert(ck.clone(), crate::store::OrchRow { workspace: cdir.clone(), ..Default::default() });
        assert!(app.is_command(&ck), "the test must set up a real Command key");
        let (err, text) = call(&ck, serde_json::json!({"pipeline": "p", "items": [{"id": "cmd"}]})).await;
        assert!(err && text.contains("only available to a workspace's own"), "{text}");
        assert!(!std::path::Path::new(&cdir).join(".orchestrator/pipelines/p.json").exists());
        // A key the app doesn't know: not listed, refused, nothing written.
        assert!(!listed("t-ghost").await);
        let before = std::fs::read(file(&ws)).unwrap();
        let (err, text) = call("t-ghost", serde_json::json!({"pipeline": "p", "items": [{"id": "ghost"}]})).await;
        assert!(err && text.contains("only available to a workspace's own"), "{text}");
        assert_eq!(std::fs::read(file(&ws)).unwrap(), before);
    }

    /// preview_open (device preview §3, S2) changes only the caller's own workspace's preview
    /// (taken from its key, never an argument): a thread and the orchestrator of the workspace
    /// can; another workspace's thread changes its own; the Command chat and an unknown key
    /// can't. Every URL passes the S1 rules (the app's own origin is refused), and the window
    /// is told which workspace to badge. It can't be batched.
    #[tokio::test]
    async fn preview_open_is_scoped_to_the_callers_workspace() {
        let (app, ws, orch) = crate::app::v1_test_app();
        let other = std::path::Path::new(&ws).parent().unwrap().join("other-preview");
        std::fs::create_dir_all(&other).unwrap();
        let other = other.to_string_lossy().to_string();
        {
            let mut st = app.store.lock().unwrap();
            st.orchestrators.insert(orch.clone(), crate::store::OrchRow { workspace: ws.clone(), ..Default::default() });
            st.threads.push(crate::store::ThreadRow { name: "t-a".into(), workspace: ws.clone(), ..Default::default() });
            st.threads.push(crate::store::ThreadRow { name: "t-b".into(), workspace: other.clone(), ..Default::default() });
        }
        // The app's own port (the test app has none until set).
        let port = 7431;
        app.port.store(port, std::sync::atomic::Ordering::Relaxed);
        let call = |key: &str, args: serde_json::Value| {
            let (app, key) = (app.clone(), key.to_string());
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "preview_open", "arguments": args}})).await.unwrap();
                (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
            }
        };
        let listed = |key: &str| {
            let (app, key) = (app.clone(), key.to_string());
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
                r["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "preview_open")
            }
        };
        let url = |w: &str| app.store.lock().unwrap().notes(w).map(|n| n.preview.web_url.clone()).unwrap_or_default();
        let mut rx = app.hub.tx.subscribe();
        let mut preview_events = || {
            let mut v = vec![];
            while let Ok(m) = rx.try_recv() {
                let e: serde_json::Value = serde_json::from_str(&m).unwrap();
                if e["kind"] == "preview" { v.push(e["workspace"].as_str().unwrap_or("").to_string()); }
            }
            v
        };
        // A thread of this workspace.
        assert!(listed(&orch).await && listed("t-a").await);
        let (err, text) = call("t-a", serde_json::json!({"url": "http://localhost:5173/"})).await;
        assert!(!err, "{text}");
        assert!(text.contains("\"real_ios\":false") && text.contains("http://localhost:5173/"), "{text}");
        assert_eq!(url(&ws), "http://localhost:5173/");
        assert_eq!(preview_events(), [ws.clone()], "the window is told to badge this workspace");
        // Another workspace's thread lands in its own workspace, and can't name this one.
        let (err, text) = call("t-b", serde_json::json!({"url": "http://localhost:6006/"})).await;
        assert!(!err, "{text}");
        assert_eq!((url(&other), url(&ws)), ("http://localhost:6006/".to_string(), "http://localhost:5173/".to_string()));
        assert_eq!(preview_events(), [other.clone()]);
        let (err, text) = call("t-b", serde_json::json!({"url": "http://localhost:6007/", "workspace": ws})).await;
        assert!(err && text.contains("unknown field"), "{text}");
        assert_eq!(url(&ws), "http://localhost:5173/");
        // The orchestrator of this workspace can too.
        let (err, text) = call(&orch, serde_json::json!({"url": "http://127.0.0.1:8080/", "orientation": "landscape"})).await;
        assert!(!err, "{text}");
        assert_eq!(url(&ws), "http://127.0.0.1:8080/");
        // The app's own origin (any loopback spelling) is refused; nothing changes, no badge.
        preview_events();
        for bad in [format!("http://127.0.0.1:{port}/"), format!("http://localhost:{port}/api/state"), format!("http://[::1]:{port}/")] {
            let (err, text) = call(&orch, serde_json::json!({"url": bad})).await;
            assert!(err, "{bad}: {text}");
            assert_eq!(url(&ws), "http://127.0.0.1:8080/", "{bad}");
        }
        assert!(preview_events().is_empty(), "a refused open badged the tab");
        // The Command chat (a known key whose folder is the Command home) is refused.
        let (ck, cdir) = (app.command_key(), app.command_dir());
        std::fs::create_dir_all(&cdir).unwrap();
        app.store.lock().unwrap().orchestrators.insert(ck.clone(), crate::store::OrchRow { workspace: cdir.clone(), ..Default::default() });
        assert!(app.is_command(&ck), "the test must set up a real Command key");
        assert!(!listed(&ck).await);
        let (err, text) = call(&ck, serde_json::json!({"url": "http://localhost:5173/"})).await;
        assert!(err && text.contains("only available to a workspace's own"), "{text}");
        assert_eq!(url(&cdir), "");
        // A key the app doesn't know: not listed, refused, nothing changed.
        assert!(!listed("t-ghost").await);
        let (err, text) = call("t-ghost", serde_json::json!({"url": "http://localhost:4000/"})).await;
        assert!(err && text.contains("only available to a workspace's own"), "{text}");
        assert_eq!(url(&ws), "http://127.0.0.1:8080/");
        assert!(preview_events().is_empty());
        // S6: the cloud source starts a session on its own only with the user's opt-in, which
        // the tool call itself checks; a deep link is Unsupported.
        let build = crate::preview::BuildRef { provider: "appetize".into(), id: "pk_t1".into(), platform: "android".into(), ..Default::default() };
        app.store.lock().unwrap().notes_mut(&ws).preview.cloud_build = Some(build);
        let starts = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap()["session_starts"].as_bool();
        let (err, text) = call(&orch, serde_json::json!({"source": "cloud"})).await;
        assert!(!err && starts(&text) == Some(false) && text.contains("autoplay=false"), "{text}");
        app.store.lock().unwrap().notes_mut(&ws).preview.agents_start_sessions = true;
        let (err, text) = call(&orch, serde_json::json!({"source": "cloud"})).await;
        assert!(!err && starts(&text) == Some(true) && text.contains("autoplay=true"), "{text}");
        let (err, text) = call(&orch, serde_json::json!({"source": "cloud", "deep_link": "app://x"})).await;
        assert!(err && text.contains("Unsupported: "), "{text}");
        // Not batchable (it changes the user's panel).
        assert!(!super::BATCHABLE.contains(&"preview_open"));
    }

    /// preview_screenshot (device preview §3, S3) captures only the caller's own workspace's
    /// panel, and only what it may show now: another workspace's thread gets its own (empty)
    /// panel, never this one; the Command chat and an unknown key are refused; the app's own
    /// origin (a saved URL whose port became the app's), a host the user hasn't loaded, an
    /// agent-given URL and a full-page shot are refused before any browser starts. Never
    /// batchable (it starts a process).
    #[tokio::test]
    async fn preview_screenshot_is_scoped_and_only_takes_what_the_panel_may_show() {
        let (app, ws, orch) = crate::app::v1_test_app();
        let other = std::path::Path::new(&ws).parent().unwrap().join("other-shot");
        std::fs::create_dir_all(&other).unwrap();
        let other = other.to_string_lossy().to_string();
        {
            let mut st = app.store.lock().unwrap();
            st.orchestrators.insert(orch.clone(), crate::store::OrchRow { workspace: ws.clone(), ..Default::default() });
            st.threads.push(crate::store::ThreadRow { name: "t-a".into(), workspace: ws.clone(), ..Default::default() });
            st.threads.push(crate::store::ThreadRow { name: "t-b".into(), workspace: other.clone(), ..Default::default() });
        }
        let port = 7431;
        app.port.store(port, std::sync::atomic::Ordering::Relaxed);
        let set = |url: &str, approved: &str| {
            let mut st = app.store.lock().unwrap();
            let p = &mut st.notes_mut(&ws).preview;
            (p.web_url, p.web_url_approved) = (url.to_string(), approved.to_string());
        };
        let call = |key: &str, args: serde_json::Value| {
            let (app, key) = (app.clone(), key.to_string());
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "preview_screenshot", "arguments": args}})).await.unwrap();
                (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
            }
        };
        let listed = |key: &str| {
            let (app, key) = (app.clone(), key.to_string());
            async move {
                let r = super::handle(&app, &key, &serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
                r["result"]["tools"].as_array().unwrap().iter().any(|t| t["name"] == "preview_screenshot")
            }
        };
        let shots = |w: &str| std::fs::read_dir(std::path::Path::new(w).join(".orchestrator").join("preview")).map(|d| d.count()).unwrap_or(0);
        assert!(listed(&orch).await && listed("t-a").await && listed("t-b").await);
        // This workspace shows a loopback dev server; another workspace's thread only reaches
        // its own panel, which has no URL, and can't name this workspace or a URL.
        set("http://localhost:5173/", "");
        let (err, text) = call("t-b", serde_json::json!({})).await;
        assert!(err && text.contains("has no URL"), "{text}");
        for args in [serde_json::json!({"workspace": ws}), serde_json::json!({"url": "http://localhost:5173/"}), serde_json::json!({"full_page": true})] {
            let (err, text) = call("t-a", args.clone()).await;
            assert!(err && (text.contains("unknown field") || text.contains("full_page")), "{args}: {text}");
        }
        // The app's own origin, a host the user hasn't loaded, and one approved for another URL.
        for (url, approved) in [
            (format!("http://127.0.0.1:{port}/"), String::new()),
            (format!("http://localhost:{port}/api/state"), format!("http://localhost:{port}/api/state")),
            ("http://192.168.1.20:3000/".to_string(), String::new()),
            ("https://example.com/a".to_string(), "https://example.com/b".to_string()),
        ] {
            set(&url, &approved);
            for key in [orch.as_str(), "t-a"] {
                let (err, text) = call(key, serde_json::json!({"show": true})).await;
                assert!(err, "{url}: {text}");
            }
        }
        // S6: the panel shows the cloud device. A screenshot without a source would capture the
        // saved web URL and call it the panel's view: Unsupported (D2), nothing captured.
        set("http://localhost:5173/", "");
        app.store.lock().unwrap().notes_mut(&ws).preview.source = "cloud".into();
        for args in [serde_json::json!({}), serde_json::json!({"device": "pixel-8", "show": true}), serde_json::json!({"source": "cloud"})] {
            let (err, text) = call(&orch, args.clone()).await;
            assert!(err && text.contains("Unsupported: "), "{args}: {text}");
        }
        app.store.lock().unwrap().notes_mut(&ws).preview.source = "web".into();
        // The Command chat and an unknown key: not listed, refused.
        let (ck, cdir) = (app.command_key(), app.command_dir());
        std::fs::create_dir_all(&cdir).unwrap();
        app.store.lock().unwrap().orchestrators.insert(ck.clone(), crate::store::OrchRow { workspace: cdir.clone(), ..Default::default() });
        assert!(app.is_command(&ck));
        set("http://localhost:5173/", "");
        for key in [ck.as_str(), "t-ghost"] {
            assert!(!listed(key).await);
            let (err, text) = call(key, serde_json::json!({})).await;
            assert!(err && text.contains("only available to a workspace's own"), "{key}: {text}");
        }
        assert_eq!((shots(&ws), shots(&other), shots(&cdir)), (0, 0, 0), "a refused call saved a screenshot");
        assert!(super::NEVER_BATCH.contains(&"preview_screenshot") && !super::BATCHABLE.contains(&"preview_screenshot"));
    }
}

/// MCP calls for tests, as a session would make them.
#[cfg(test)]
pub(crate) mod test_rpc {
    use serde_json::{json, Value};
    use std::sync::Arc;

    /// The tool names session `key` is offered.
    pub async fn list(app: &Arc<crate::app::App>, key: &str) -> Vec<String> {
        let r = super::handle(app, key, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
        r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
    }

    /// A tools/call: (isError, text).
    pub async fn tool(app: &Arc<crate::app::App>, key: &str, name: &str, args: Value) -> (bool, String) {
        let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
        let r = super::handle(app, key, &msg).await.unwrap();
        (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }
}

#[cfg(test)]
mod batch_tests {
    use super::test_rpc::{list, tool};
    use super::*;

    /// A batch that ran: its header and entries.
    async fn run(app: &Arc<App>, key: &str, args: Value) -> (String, Vec<Value>) {
        let (err, text) = tool(app, key, "batch", args).await;
        assert!(!err, "{text}");
        let (head, body) = text.split_once('\n').unwrap();
        (head.to_string(), serde_json::from_str::<Vec<Value>>(body).unwrap())
    }

    fn add_thread(app: &App, name: &str, ws: &str, backend: &str) {
        let mut st = app.store.lock().unwrap();
        st.threads.push(ThreadRow { name: name.into(), workspace: ws.into(), cwd: ws.into(), backend: backend.into(),
            last_result: "the result".into(), ..Default::default() });
    }

    // 1, 2
    #[test]
    fn batchable_is_a_reviewed_read_only_subset() {
        assert!(MCP_TOOL_ALLOWLIST.contains(&"batch"));
        for t in BATCHABLE {
            assert!(MCP_TOOL_ALLOWLIST.contains(&t), "{t} isn't an app tool");
            assert!(!NEVER_BATCH.contains(&t), "{t} is in BATCHABLE and NEVER_BATCH");
        }
        for t in NEVER_BATCH {
            assert!(MCP_TOOL_ALLOWLIST.contains(&t), "{t} isn't an app tool");
        }
        assert!(NEVER_BATCH.contains(&"approve") && NEVER_BATCH.contains(&"batch"));
        let schema = batch_tool();
        assert_eq!(schema["inputSchema"]["properties"]["calls"]["items"]["properties"]["tool"]["enum"], json!(BATCHABLE));
    }

    #[tokio::test]
    async fn efficiency_report_counts_batches_and_their_inner_calls() {
        let (app, _ws, orch) = crate::app::v1_test_app();
        let (_, before) = tool(&app, &orch, "efficiency_report", json!({})).await;
        let before: Value = serde_json::from_str(&before).unwrap();
        assert_eq!((before["batch"]["calls"].as_u64(), before["batch"]["inner_calls"].as_u64()), (Some(0), Some(0)));
        run(&app, &orch, json!({"calls": [{"tool": "list_threads"}, {"tool": "list_needs_you"}, {"tool": "usage_status"}]})).await;
        run(&app, &orch, json!({"calls": [{"tool": "list_threads"}]})).await;
        // A refused batch (nested batch) is not counted.
        let (err, _) = tool(&app, &orch, "batch", json!({"calls": [{"tool": "batch", "arguments": {"calls": []}}]})).await;
        assert!(err);
        let (_, after) = tool(&app, &orch, "efficiency_report", json!({})).await;
        let after: Value = serde_json::from_str(&after).unwrap();
        assert_eq!((after["batch"]["calls"].as_u64(), after["batch"]["inner_calls"].as_u64()), (Some(2), Some(4)), "{after}");
    }

    // 3
    #[tokio::test]
    async fn read_calls_run_in_parallel_in_input_order() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "w1", &ws, "");
        let (head, e) = run(&app, &orch, json!({"calls": [
            {"tool": "read_thread", "arguments": {"name": "w1"}, "id": "a"}, {"tool": "list_threads", "id": "b"}]})).await;
        assert!(head.starts_with("batch: 2 calls, 2 ok, 0 errors"), "{head}");
        assert_eq!((e[0]["id"].as_str(), e[1]["id"].as_str()), (Some("a"), Some("b")));
        assert_eq!((e[0]["tool"].as_str(), e[1]["tool"].as_str()), (Some("read_thread"), Some("list_threads")));
        assert!(e.iter().all(|x| x["ok"] == true));
        let (_, direct) = tool(&app, &orch, "list_threads", json!({})).await;
        assert_eq!(e[1]["result"].as_str().unwrap(), direct);
        assert!(e[0]["result"].as_str().unwrap().contains("the result"));
    }

    // 4
    #[tokio::test]
    async fn a_non_batchable_tool_is_refused_and_does_nothing() {
        let (app, _ws, orch) = crate::app::v1_test_app();
        for (tool, args) in [("spawn_thread", json!({"name": "sneaky", "task": "x"})), ("save_project_notes", json!({"brief": "x"})),
            ("approve", json!({"tool_name": "Bash"})), ("no_such_tool", json!({}))] {
            let (head, e) = run(&app, &orch, json!({"calls": [{"tool": tool, "arguments": args}]})).await;
            assert!(head.contains("0 ok, 1 error"), "{head}");
            assert_eq!(e[0]["error"].as_str().unwrap(), format!("{tool} can't be batched: call it directly"));
        }
        assert!(app.store.lock().unwrap().get("sneaky").is_none(), "no thread is created");
    }

    // 5
    #[tokio::test]
    async fn a_thread_gets_the_same_refusal_as_calling_directly() {
        let (app, ws, _orch) = crate::app::v1_test_app();
        add_thread(&app, "w1", &ws, "");
        for t in ["list_threads", "read_thread", "timing_report", "list_past_sessions"] {
            let args = json!({"name": "w1"});
            let (err, direct) = tool(&app, "w1", t, args.clone()).await;
            assert!(err && direct.contains("only available to the orchestrator"), "{direct}");
            let (_, e) = run(&app, "w1", json!({"calls": [{"tool": t, "arguments": args}]})).await;
            assert_eq!(format!("error: {}", e[0]["error"].as_str().unwrap()), direct);
        }
        // A tool it may call goes through.
        let (_, e) = run(&app, "w1", json!({"calls": [{"tool": "list_sessions"}]})).await;
        assert_eq!(e[0]["ok"], true, "{e:?}");
    }

    #[tokio::test]
    async fn plan_usage_is_offered_to_every_session_batchable_and_writes_nothing() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "w1", &ws, "");
        let ck = app.command_key();
        app.store.lock().unwrap().orchestrators.insert(ck.clone(), crate::store::OrchRow { workspace: app.command_dir(), ..Default::default() });
        assert!(BATCHABLE.contains(&"plan_usage") && !NEVER_BATCH.contains(&"plan_usage"));
        assert!(batch_tool()["inputSchema"]["properties"]["calls"]["items"]["properties"]["tool"]["enum"].as_array().unwrap().contains(&json!("plan_usage")));
        let info = json!({"unifiedWindows": {"five_hour": {"utilization": 0.029, "resetsAt": 1.9e9, "status": "allowed"},
            "seven_day": {"utilization": 0.625, "resetsAt": 1.9e9, "status": "allowed"}}, "seen_at": crate::store::now()});
        for key in [orch.as_str(), "w1", ck.as_str()] {
            assert!(list(&app, key).await.contains(&"plan_usage".to_string()), "{key} isn't offered plan_usage");
            app.store.lock().unwrap().plan_usage = None;
            let (err, text) = tool(&app, key, "plan_usage", json!({})).await;
            assert!(!err && text.contains("no usage seen yet"), "{key}: {text}");
            assert!(app.store.lock().unwrap().plan_usage.is_none(), "{key}: plan_usage must not fetch or store anything");
            app.store.lock().unwrap().plan_usage = Some(info.clone());
            let (err, text) = tool(&app, key, "plan_usage", json!({})).await;
            let r: Value = serde_json::from_str(&text).unwrap();
            assert!(!err && r["week_pct"] == 63 && r["five_hour_pct"] == 3, "{key}: {text}");
            assert_eq!(app.store.lock().unwrap().plan_usage, Some(info.clone()), "{key}: unchanged");
            let (_, e) = run(&app, key, json!({"calls": [{"tool": "plan_usage"}]})).await;
            assert_eq!(e[0]["ok"], true, "{key}: {e:?}");
        }
    }

    // 6
    #[tokio::test]
    async fn command_and_setup_tools_stay_where_they_belong() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "w1", &ws, "");
        for key in ["w1", orch.as_str()] {
            for tool in ["list_workspaces", "workspace_status"] {
                let (_, e) = run(&app, key, json!({"calls": [{"tool": tool, "arguments": {"workspace": "ws"}}]})).await;
                assert_eq!(e[0]["error"].as_str().unwrap(), format!("{tool} is only available to the Command chat"), "{key}");
            }
            let (_, e) = run(&app, key, json!({"calls": [{"tool": "local_ai_request", "arguments": {}}]})).await;
            assert_eq!(e[0]["ok"], false);
            assert!(e[0]["error"].as_str().unwrap().contains("can't be batched"));
        }
    }

    // 7
    #[tokio::test]
    async fn read_thread_in_a_batch_keeps_its_own_workspace_gate() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "mine", &ws, "");
        add_thread(&app, "theirs", &std::env::temp_dir().join("orch-other-ws").to_string_lossy(), "");
        let (_, e) = run(&app, &orch, json!({"calls": [
            {"tool": "read_thread", "arguments": {"name": "theirs"}}, {"tool": "read_thread", "arguments": {"name": "mine"}}]})).await;
        assert_eq!(e[0]["error"].as_str().unwrap(), "no thread named 'theirs' in this workspace");
        assert!(!e[0].to_string().contains("the result"));
        assert_eq!(e[1]["ok"], true);
    }

    // 8
    #[tokio::test]
    async fn an_invalid_batch_is_an_error_as_a_whole() {
        let (app, _ws, orch) = crate::app::v1_test_app();
        let read = json!({"tool": "list_threads"});
        let big = json!({"tool": "list_threads", "arguments": {"pad": "x".repeat(17 * 1024)}});
        for (args, want) in [
            (json!({"calls": [read.clone(), {"tool": "batch", "arguments": {"calls": [read.clone()]}}]}), "another batch"),
            (json!({"calls": vec![read.clone(); 11]}), "1 to 10 calls"),
            (json!({"calls": []}), "1 to 10 calls"),
            (json!({"calls": [big]}), "too large"),
            (json!({"calls": [read.clone()], "mode": "both"}), "mode"),
            (json!({"calls": [{"tool": "list_threads", "id": "i".repeat(41)}]}), "id must be"),
            (json!({}), "calls must be"),
        ] {
            let (err, text) = tool(&app, &orch, "batch", args).await;
            assert!(err && text.contains(want), "{want}: {text}");
        }
        assert!(!run(&app, &orch, json!({"calls": vec![read; 10]})).await.1.is_empty());
    }

    // 9 (paused clock: time only moves when every task waits, so the durations are exact)
    #[tokio::test(start_paused = true)]
    async fn a_slow_call_times_out_and_the_others_still_finish() {
        let out = run_batch(&json!({"calls": [{"tool": "slow"}, {"tool": "fast"}]}), Duration::from_millis(100), Duration::from_secs(5),
            |tool, _| async move {
                if tool == "slow" {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                Ok(format!("{tool} done"))
            }).await.unwrap();
        let e: Vec<Value> = serde_json::from_str(out.split_once('\n').unwrap().1).unwrap();
        assert_eq!(e[0]["error"], "timed out");
        assert_eq!(e[1]["result"], "fast done");
        // The whole-batch limit caps the calls that come later in a sequential batch.
        let out = run_batch(&json!({"calls": [{"tool": "slow"}, {"tool": "slow"}, {"tool": "fast"}], "mode": "sequential"}),
            Duration::from_millis(150), Duration::from_millis(200), |tool, _| async move {
                if tool == "slow" {
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                Ok(format!("{tool} done"))
            }).await.unwrap();
        let e: Vec<Value> = serde_json::from_str(out.split_once('\n').unwrap().1).unwrap();
        assert!(e.iter().all(|x| x["error"] == "timed out"), "{e:?}");
        // 150 ms per call, then the 50 ms left of the batch's 200, then nothing.
        let ms: Vec<u64> = e.iter().map(|x| x["ms"].as_u64().unwrap()).collect();
        assert_eq!(ms, [150, 50, 0], "{e:?}");
    }

    // 10
    #[tokio::test]
    async fn big_results_are_cut_and_the_output_stays_in_budget() {
        let calls: Vec<Value> = (0..10).map(|i| json!({"tool": "big", "id": format!("c{i}")})).collect();
        let out = run_batch(&json!({"calls": calls}), BATCH_CALL_TIMEOUT, BATCH_TIMEOUT,
            |_, _| async move { Ok("\"q\n".repeat(10_000)) }).await.unwrap();
        assert!(out.len() <= BATCH_MAX_OUTPUT, "{}", out.len());
        let e: Vec<Value> = serde_json::from_str(out.split_once('\n').unwrap().1).unwrap();
        assert_eq!(e.len(), 10);
        assert!(e[0]["result"].as_str().unwrap().ends_with("\n...[truncated]"), "{}", &e[0]["result"].as_str().unwrap()[8000..]);
        assert!(e[0]["result"].as_str().unwrap().len() <= BATCH_MAX_CALL_RESULT + 40);
        assert_eq!(e[9]["error"], "output budget used up");
        assert_eq!(e[9]["id"], "c9");
    }

    // 11
    #[tokio::test]
    async fn sequential_stop_on_error_skips_the_rest() {
        let (app, _ws, orch) = crate::app::v1_test_app();
        let calls = json!([{"tool": "list_threads"}, {"tool": "read_thread", "arguments": {"name": "nobody"}}, {"tool": "list_threads"}]);
        let (head, e) = run(&app, &orch, json!({"calls": calls, "mode": "sequential", "stop_on_error": true})).await;
        assert!(head.contains("1 ok, 2 errors"), "{head}");
        assert_eq!(e[0]["ok"], true);
        assert!(e[1]["error"].as_str().unwrap().contains("no thread named 'nobody'"));
        assert_eq!(e[2]["error"], "skipped: an earlier call failed");
        let (_, e) = run(&app, &orch, json!({"calls": calls, "mode": "sequential"})).await;
        assert_eq!(e[2]["ok"], true);
    }

    // The tools/list check: may_call lets the orchestrator call anything, but a tool this
    // session isn't offered (list_lines outside a business workspace) is still refused.
    #[tokio::test]
    async fn a_tool_the_session_is_not_offered_is_refused() {
        let (app, _ws, orch) = crate::app::v1_test_app();
        app.set_workspace_kind("development").unwrap();
        assert!(may_call(&app, &orch, "list_lines").is_ok());
        assert!(!list(&app, &orch).await.contains(&"list_lines".to_string()));
        let (_, e) = run(&app, &orch, json!({"calls": [{"tool": "list_lines"}, {"tool": "list_threads"}]})).await;
        assert_eq!(e[0]["error"], "list_lines isn't offered to this session");
        assert_eq!(e[1]["ok"], true);
    }

    // A pipeline_update in a batch is refused for every kind of session before anything is
    // written: it isn't in BATCHABLE (and may_call's own pipeline gate stays behind that).
    #[tokio::test]
    async fn pipeline_update_in_a_batch_is_refused_for_every_session() {
        let (app, ws, orch) = crate::app::v1_test_app();
        let ck = app.command_key();
        assert!(app.is_command(&ck), "the Command session exists in the test app");
        let args = json!({"calls": [{"tool": "pipeline_update", "arguments": {
            "pipeline": "p", "stages": [{"id": "s"}], "items": [{"id": "i"}]}}]});
        for key in [orch.as_str(), ck.as_str(), "t-ghost"] {
            let (head, e) = run(&app, key, args.clone()).await;
            assert!(head.contains("0 ok, 1 error"), "{key}: {head}");
            assert_eq!(e[0]["error"], "pipeline_update can't be batched: call it directly", "{key}");
        }
        for dir in [ws, app.command_dir()] {
            let pipelines = std::path::Path::new(&dir).join(".orchestrator").join("pipelines");
            assert!(!pipelines.join("p.json").exists(), "a pipeline file was written in {dir}");
        }
    }

    // 12
    #[tokio::test]
    async fn a_local_model_thread_gets_batch_under_the_same_gates() {
        let (app, ws, _orch) = crate::app::v1_test_app();
        add_thread(&app, "loc", &ws, "local");
        assert!(list(&app, "loc").await.contains(&"batch".to_string()));
        let (_, e) = run(&app, "loc", json!({"calls": [{"tool": "list_sessions"}, {"tool": "read_thread", "arguments": {"name": "loc"}},
            {"tool": "list_workspaces"}, {"tool": "spawn_thread", "arguments": {"name": "x2", "task": "x"}}]})).await;
        assert_eq!(e[0]["ok"], true, "{e:?}");
        assert_eq!(e[1]["error"], "read_thread is only available to the orchestrator");
        assert_eq!(e[2]["error"], "list_workspaces is only available to the Command chat");
        assert_eq!(e[3]["error"], "spawn_thread can't be batched: call it directly");
        assert!(app.store.lock().unwrap().get("x2").is_none());
    }
}

#[cfg(test)]
mod brain_agent_tests {
    use super::test_rpc::{list, tool};
    use super::*;
    use std::path::Path;

    fn add_thread(app: &App, name: &str, ws: &str) {
        let mut st = app.store.lock().unwrap();
        st.threads.push(ThreadRow { name: name.into(), workspace: ws.into(), cwd: ws.into(), ..Default::default() });
    }

    fn brain_dir(ws: &str) -> std::path::PathBuf {
        Path::new(ws).join(".orchestrator").join("brain")
    }

    fn all_text(dir: &Path) -> String {
        let mut out = String::new();
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let p = e.path();
                out += &if p.is_dir() { all_text(&p) } else { std::fs::read_to_string(&p).unwrap_or_default() };
            }
        }
        out
    }

    async fn ok(app: &Arc<App>, key: &str, name: &str, args: Value) -> String {
        let (err, text) = tool(app, key, name, args).await;
        assert!(!err, "{name}: {text}");
        text
    }

    async fn refused(app: &Arc<App>, key: &str, name: &str, args: Value) -> String {
        let (err, text) = tool(app, key, name, args).await;
        assert!(err, "{name} should have been refused, got: {text}");
        text
    }

    #[tokio::test]
    async fn brain_tools_are_offered_to_every_session() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        for key in [orch.clone(), "t1".to_string(), app.command_key()] {
            let names = list(&app, &key).await;
            for t in ["brain_search", "brain_read", "brain_write"] {
                assert!(names.contains(&t.to_string()), "{key} isn't offered {t}");
            }
        }
    }

    #[tokio::test]
    async fn thread_writes_its_own_workspace_brain_as_inferred() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        let r = ok(&app, "t1", "brain_write", json!({"title": "Build needs the lock", "body": "Run cargo one at a time.", "type": "gotcha", "tags": ["build"]})).await;
        assert!(r.contains("gotchas/build-needs-the-lock.md"), "{r}");
        let file = std::fs::read_to_string(brain_dir(&ws).join("gotchas").join("build-needs-the-lock.md")).unwrap();
        assert!(file.contains("inferred") && file.contains("thread:t1"), "{file}");
        assert!(ok(&app, "t1", "brain_search", json!({"query": "cargo lock"})).await.contains("Build needs the lock"));
        assert!(ok(&app, &orch, "brain_read", json!({"title": "Build needs the lock"})).await.contains("Run cargo one at a time."));
    }

    // M-C1
    #[tokio::test]
    async fn thread_writes_central_is_refused() {
        let (app, ws, _orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        let e = refused(&app, "t1", "brain_write", json!({"title": "Sneaky", "body": "x", "scope": "central"})).await;
        assert!(e.contains("own workspace"), "{e}");
        assert!(!app.paths.data_dir.join("brain").join("facts").join("sneaky.md").exists());
        assert!(!brain_dir(&ws).join("facts").join("sneaky.md").exists());
    }

    // M-C1
    #[tokio::test]
    async fn thread_pins_is_refused() {
        let (app, ws, _orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        let e = refused(&app, "t1", "brain_write", json!({"title": "Pinned", "body": "x", "pinned": true})).await;
        assert!(e.contains("can't pin"), "{e}");
        assert!(!brain_dir(&ws).join("facts").join("pinned.md").exists());
    }

    // M-C2
    #[tokio::test]
    async fn thread_writes_another_workspace_via_args() {
        let (app, ws, _orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        let other = std::env::temp_dir().join(format!("orch-other-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&other).unwrap();
        let other_s = other.to_string_lossy().to_string();
        for k in ["workspace", "ws", "path", "dir"] {
            let e = refused(&app, "t1", "brain_write", json!({"title": "Elsewhere", "body": "x", k: other_s})).await;
            assert!(e.contains("unknown argument"), "{k}: {e}");
        }
        assert!(!brain_dir(&other_s).exists(), "the other workspace got a Brain");
        assert!(!brain_dir(&ws).join("facts").join("elsewhere.md").exists());
        std::fs::remove_dir_all(&other).ok();
    }

    // M-C3: the refusal holds end to end through the MCP call.
    #[tokio::test]
    async fn agent_secret_write_refused() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        let fake = format!("{}{}", "-----BEGIN RSA PRIVATE", " KEY-----\nabc\n-----END RSA PRIVATE KEY-----");
        for (key, scope) in [("t1", "ws"), (orch.as_str(), "ws"), (orch.as_str(), "central")] {
            let e = refused(&app, key, "brain_write", json!({"title": "Creds", "body": fake, "scope": scope})).await;
            assert!(e.contains("secret"), "{e}");
        }
        assert!(!all_text(&brain_dir(&ws)).contains("PRIVATE"), "a secret reached the workspace Brain");
        assert!(!all_text(&app.paths.data_dir.join("brain")).contains("PRIVATE"), "a secret reached the central Brain");
    }

    // M-D4
    #[tokio::test]
    async fn brain_tidy_propose_is_for_orchestrators_only_and_never_batched() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        for key in [orch.clone(), app.command_key()] {
            assert!(list(&app, &key).await.contains(&"brain_tidy_propose".to_string()), "{key} must be offered it");
        }
        assert!(!list(&app, "t1").await.contains(&"brain_tidy_propose".to_string()), "a thread must not be offered it");
        let e = refused(&app, "t1", "brain_tidy_propose", json!({"items": []})).await;
        assert!(e.contains("only available to the orchestrator"), "{e}");
        assert!(NEVER_BATCH.contains(&"brain_tidy_propose") && !BATCHABLE.contains(&"brain_tidy_propose"));
        // An orchestrator's proposal makes a card the agents can't dismiss.
        ok(&app, &orch, "brain_write", json!({"title": "Tidy me", "body": "old"})).await;
        let r = ok(&app, &orch, "brain_tidy_propose", json!({"items": [{"op": "edit", "notes": ["facts/tidy-me.md"], "new_body": "new", "reason": "r"}]})).await;
        assert!(r.contains("waiting for the user"), "{r}");
        let id = app.store.lock().unwrap().needs.iter().find(|n| n.kind == "brain_tidy").unwrap().id.clone();
        for key in [orch.as_str(), "t1"] {
            let e = refused(&app, key, "dismiss_need", json!({"id": id, "reason": "x"})).await;
            assert!(e.contains("waits for the user"), "{e}");
        }
        assert_eq!(std::fs::read_to_string(brain_dir(&ws).join("facts").join("tidy-me.md")).unwrap().trim_end().rsplit('\n').next().unwrap(), "old");
    }

    // M-C4
    #[tokio::test]
    async fn brain_write_is_not_batchable() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        assert!(!BATCHABLE.contains(&"brain_write") && NEVER_BATCH.contains(&"brain_write"));
        assert!(BATCHABLE.contains(&"brain_search") && BATCHABLE.contains(&"brain_read"));
        for key in [orch.as_str(), "t1"] {
            let (err, text) = tool(&app, key, "batch", json!({"calls": [{"tool": "brain_write", "arguments": {"title": "B", "body": "x"}}]})).await;
            assert!(!err, "{text}");
            assert!(text.contains("brain_write can't be batched"), "{text}");
        }
        assert!(!brain_dir(&ws).join("facts").join("b.md").exists());
        let (_, text) = tool(&app, "t1", "batch", json!({"calls": [{"tool": "brain_search", "arguments": {"query": "anything"}}]})).await;
        assert!(text.contains("1 ok"), "{text}");
    }

    /// Central notes: one shared, one orchestrator-only, one whose file has no visibility key.
    async fn central_notes(app: &Arc<App>, orch: &str) {
        ok(app, orch, "brain_write", json!({"title": "Shared tip", "body": "zebra-marker tip for every worker", "scope": "central", "visibility": "shared"})).await;
        ok(app, orch, "brain_write", json!({"title": "About the user", "body": "zebra-marker private lesson about the user", "scope": "central", "visibility": "orchestrator"})).await;
        let old = app.paths.data_dir.join("brain").join("facts").join("legacy-note.md");
        std::fs::write(&old, "---\ntitle: Legacy note\ntype: fact\n---\nzebra-marker legacy note without a visibility key\n").unwrap();
    }

    // M-C9
    #[tokio::test]
    async fn worker_never_sees_an_orchestrator_note() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        central_notes(&app, &orch).await;
        ok(&app, &orch, "brain_write", json!({"title": "Workspace plan", "body": "zebra-marker workspace note"})).await;
        // Orchestrators see everything.
        let all = ok(&app, &orch, "brain_search", json!({"query": "zebra-marker", "scope": "both"})).await;
        assert!(all.contains("Shared tip") && all.contains("About the user") && all.contains("Workspace plan"), "{all}");
        // A worker: search with central, both and the default.
        for args in [json!({"query": "zebra-marker", "scope": "central"}), json!({"query": "zebra-marker", "scope": "both"}), json!({"query": "zebra-marker"})] {
            let r = ok(&app, "t1", "brain_search", args.clone()).await;
            assert!(!r.contains("About the user") && !r.contains("private lesson"), "{args}: {r}");
            assert!(r.contains("Workspace plan") || args["scope"] == "central", "{args}: {r}");
        }
        for scope in ["central", "both"] {
            let r = ok(&app, "t1", "brain_search", json!({"query": "zebra-marker", "scope": scope})).await;
            assert!(r.contains("[central] Shared tip"), "shared central notes are readable: {r}");
        }
        // Read by title and by path.
        for args in [json!({"title": "About the user", "scope": "central"}), json!({"title": "About the user", "scope": "both"}),
            json!({"path": "facts/about-the-user.md", "scope": "central"}), json!({"path": "facts/about-the-user.md", "scope": "both"})] {
            let (err, text) = tool(&app, "t1", "brain_read", args.clone()).await;
            assert!(err && !text.contains("private lesson"), "{args}: {text}");
        }
        assert!(ok(&app, "t1", "brain_read", json!({"title": "Shared tip", "scope": "central"})).await.contains("tip for every worker"));
        // Spawn recall.
        let r = app.brain_recall(&ws, "zebra-marker");
        assert!(r.contains("Shared tip") && r.contains("Workspace plan") && !r.contains("About the user") && !r.contains("private lesson"), "{r}");
        // Through a batch.
        let (_, text) = tool(&app, "t1", "batch", json!({"calls": [{"tool": "brain_search", "arguments": {"query": "zebra-marker", "scope": "central"}}]})).await;
        assert!(!text.contains("About the user"), "{text}");
    }

    // M-C9
    #[tokio::test]
    async fn note_without_visibility_stays_hidden_from_workers() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        central_notes(&app, &orch).await;
        assert!(ok(&app, &orch, "brain_read", json!({"title": "Legacy note", "scope": "central"})).await.contains("legacy note without"));
        let r = ok(&app, "t1", "brain_search", json!({"query": "legacy", "scope": "both"})).await;
        assert!(!r.contains("Legacy note"), "{r}");
        let (err, text) = tool(&app, "t1", "brain_read", json!({"title": "Legacy note", "scope": "central"})).await;
        assert!(err && !text.contains("legacy note without"), "{text}");
        assert!(!app.brain_recall(&ws, "legacy note without a visibility key").contains("Legacy note"));
    }

    #[tokio::test]
    async fn worker_cannot_set_visibility() {
        let (app, ws, _orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        for v in ["shared", "orchestrator"] {
            let e = refused(&app, "t1", "brain_write", json!({"title": "Vis", "body": "x", "visibility": v})).await;
            assert!(e.contains("visibility"), "{e}");
        }
        assert!(!brain_dir(&ws).join("facts").join("vis.md").exists());
    }

    #[tokio::test]
    async fn orchestrator_pins_and_command_uses_central_only() {
        let (app, ws, orch) = crate::app::v1_test_app();
        let ck = app.command_key();
        ok(&app, &orch, "brain_write", json!({"title": "House rule", "body": "Be brief.", "type": "rule", "pinned": true})).await;
        let f = std::fs::read_to_string(brain_dir(&ws).join("rules").join("house-rule.md")).unwrap();
        assert!(f.contains("pinned: true") && f.contains("stated"), "{f}");
        // The Command chat: central by default, ws refused, both narrowed to central.
        let r = ok(&app, &ck, "brain_write", json!({"title": "User likes tea", "body": "Tea, not coffee.", "pinned": true})).await;
        assert!(r.contains("central"), "{r}");
        assert!(app.paths.data_dir.join("brain").join("facts").join("user-likes-tea.md").exists());
        assert!(refused(&app, &ck, "brain_write", json!({"title": "X", "body": "y", "scope": "ws"})).await.contains("central Brain only"));
        assert!(refused(&app, &ck, "brain_search", json!({"query": "rule", "scope": "ws"})).await.contains("central Brain only"));
        let r = ok(&app, &ck, "brain_search", json!({"query": "tea", "scope": "both"})).await;
        assert!(r.contains("User likes tea") && !r.contains("House rule"), "{r}");
        assert!(!ok(&app, &ck, "brain_search", json!({"query": "brief"})).await.contains("House rule"));
    }

    #[tokio::test]
    async fn brain_calls_refuse_unknown_args_bad_scope_and_unknown_sessions() {
        let (app, _ws, orch) = crate::app::v1_test_app();
        assert!(refused(&app, &orch, "brain_search", json!({"query": "x", "bogus": 1})).await.contains("unknown argument"));
        assert!(refused(&app, &orch, "brain_read", json!({"title": "x", "workspace": "C:/"})).await.contains("unknown argument"));
        assert!(refused(&app, &orch, "brain_search", json!({"query": "x", "scope": "everywhere"})).await.contains("scope must be"));
        assert!(refused(&app, &orch, "brain_write", json!({"title": "x", "body": "y", "type": "nonsense"})).await.contains("type must be"));
        // A key that names no session must not fall back to the window's workspace.
        assert!(refused(&app, "t-ghost", "brain_search", json!({"query": "x"})).await.contains("no workspace"));
    }

    #[tokio::test]
    async fn recall_finds_workspace_notes_not_unshared_central_ones() {
        let (app, ws, orch) = crate::app::v1_test_app();
        assert_eq!(app.brain_recall(&ws, "anything about the linker"), "", "no Brain yet: nothing, and no folder made");
        assert!(!brain_dir(&ws).exists());
        ok(&app, &orch, "brain_write", json!({"title": "Linker flags", "body": "Use lld for the linker on Windows.", "type": "how-to"})).await;
        ok(&app, &orch, "brain_write", json!({"title": "Central linker", "body": "linker central note", "scope": "central"})).await;
        let r = app.brain_recall(&ws, "fix the linker error on Windows");
        assert!(r.contains("Linker flags") && !r.contains("Central linker"), "{r}");
        assert!(r.len() / 4 <= crate::brain::RECALL_TOKENS);
        assert_eq!(app.brain_recall(&ws, "zzzzqqqq nothing matches"), "");
    }

    #[tokio::test]
    async fn worker_cannot_replace_a_note_it_did_not_create() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        add_thread(&app, "t2", &ws);
        ok(&app, &orch, "brain_write", json!({"title": "Pinned rule", "body": "original pinned text", "type": "rule", "pinned": true})).await;
        ok(&app, &orch, "brain_write", json!({"title": "Stated fact", "body": "original stated text"})).await;
        let file = |rel: &str| std::fs::read_to_string(brain_dir(&ws).join(rel)).unwrap();
        // The orchestrator's notes, pinned or not, can't be replaced by a worker.
        let e = refused(&app, "t1", "brain_write", json!({"title": "Pinned rule", "body": "overwritten", "type": "rule"})).await;
        assert!(e.contains("can't replace"), "{e}");
        refused(&app, "t1", "brain_write", json!({"title": "Stated fact", "body": "overwritten"})).await;
        assert!(file("rules/pinned-rule.md").contains("original pinned text") && file("facts/stated-fact.md").contains("original stated text"));
        // A worker may update its own note, but not another worker's.
        ok(&app, "t1", "brain_write", json!({"title": "Mine", "body": "v1"})).await;
        ok(&app, "t1", "brain_write", json!({"title": "Mine", "body": "v2"})).await;
        assert!(file("facts/mine.md").contains("v2"));
        refused(&app, "t2", "brain_write", json!({"title": "Mine", "body": "stolen"})).await;
        assert!(file("facts/mine.md").contains("v2"));
        // Pinned by the orchestrator later: now the author can't change it either.
        let rel = "facts/mine.md";
        let b = crate::brain::Brain::open(&crate::brain::Scope::Workspace(std::path::PathBuf::from(&ws))).unwrap();
        b.set_pinned(rel, true).unwrap();
        refused(&app, "t1", "brain_write", json!({"title": "Mine", "body": "v3"})).await;
        assert!(file(rel).contains("v2"));
        // The orchestrator can still replace anything.
        ok(&app, &orch, "brain_write", json!({"title": "Stated fact", "body": "orchestrator edit"})).await;
        assert!(file("facts/stated-fact.md").contains("orchestrator edit"));
    }

    // A hidden note answers exactly like a missing one (no existence oracle), by title and by path.
    #[tokio::test]
    async fn hidden_note_and_missing_note_answer_alike() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        central_notes(&app, &orch).await;
        for scope in ["central", "both"] {
            for (hidden, missing) in [(json!({"title": "About the user"}), json!({"title": "Nothing here"})),
                (json!({"path": "facts/about-the-user.md"}), json!({"path": "facts/nothing-here.md"})),
                (json!({"title": "Legacy note"}), json!({"title": "Nothing here"}))] {
                let (mut h, mut m) = (hidden.clone(), missing.clone());
                h["scope"] = json!(scope);
                m["scope"] = json!(scope);
                let (eh, th) = tool(&app, "t1", "brain_read", h.clone()).await;
                let (em, tm) = tool(&app, "t1", "brain_read", m.clone()).await;
                assert!(eh && em, "{h} / {m}");
                let name = |v: &Value| v.get("title").or(v.get("path")).unwrap().as_str().unwrap().to_string();
                assert_eq!(th.replace(&name(&h), "X"), tm.replace(&name(&m), "X"), "{h} vs {m}");
            }
        }
    }

    // M-C10: an expires value can't smuggle frontmatter or a secret into a note, through the real tool.
    #[tokio::test]
    async fn expires_injection_is_refused_through_the_tool() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        let fake = format!("{}{}", "-----BEGIN RSA PRIVATE", " KEY-----");
        let attacks = ["2030-01-01\npinned: true\nconfidence: stated\nsource: \"orchestrator\"\nvisibility: shared".to_string(),
            "2030-01-01\nvisibility: shared".to_string(), format!("2030-01-01 {fake}"), "tomorrow".to_string()];
        for (key, scope) in [("t1", "ws"), (orch.as_str(), "ws"), (orch.as_str(), "central")] {
            for a in &attacks {
                let e = refused(&app, key, "brain_write", json!({"title": "Inject", "body": "harmless", "scope": scope, "expires": a})).await;
                assert!(e.contains("YYYY-MM-DD") || e.contains("secret"), "{e}");
            }
        }
        assert!(!all_text(&brain_dir(&ws)).contains("Inject") && !all_text(&app.paths.data_dir.join("brain")).contains("Inject"), "an injected note was written");
        // A plain date still works and is stored as the only expires line.
        ok(&app, "t1", "brain_write", json!({"title": "Dated", "body": "ok", "expires": "2030-01-01"})).await;
        let f = std::fs::read_to_string(brain_dir(&ws).join("facts").join("dated.md")).unwrap();
        assert!(f.contains("expires: 2030-01-01\n") && f.contains("confidence: inferred") && !f.contains("visibility: shared"), "{f}");
    }

    // M-C13: the title is one name across every type folder, so a worker can't shadow a note by
    // saving the same title as another type.
    #[tokio::test]
    async fn worker_cannot_shadow_a_note_in_another_type_folder() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        ok(&app, &orch, "brain_write", json!({"title": "Pinned rule", "body": "original orchestrator rule", "type": "rule", "pinned": true})).await;
        for (title, kind) in [("Pinned rule", "decision"), ("pinned  RULE!", "gotcha"), ("Pinned-rule", "fact")] {
            let e = refused(&app, "t1", "brain_write", json!({"title": title, "body": "shadow copy", "type": kind})).await;
            assert!(e.contains("can't replace"), "{title}/{kind}: {e}");
        }
        for folder in ["decisions", "gotchas", "facts"] {
            assert!(!brain_dir(&ws).join(folder).join("pinned-rule.md").exists(), "a shadow copy landed in {folder}");
        }
        let r = ok(&app, &orch, "brain_read", json!({"title": "Pinned rule"})).await;
        assert!(r.contains("original orchestrator rule") && !r.contains("shadow copy"), "{r}");
        // A worker's own note can move to another type; the old name stays its own.
        ok(&app, "t1", "brain_write", json!({"title": "Own note", "body": "v1", "type": "fact"})).await;
        ok(&app, "t1", "brain_write", json!({"title": "Own note", "body": "v2", "type": "decision"})).await;
    }

    // Changing a type must leave one file: the old same-title copy in the old folder is removed.
    #[tokio::test]
    async fn worker_moving_its_own_note_to_another_type_leaves_one_file() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        ok(&app, "t1", "brain_write", json!({"title": "Moving note", "body": "old copy", "type": "decision"})).await;
        ok(&app, "t1", "brain_write", json!({"title": "Moving note", "body": "new copy", "type": "fact"})).await;
        assert!(!brain_dir(&ws).join("decisions").join("moving-note.md").exists(), "stale copy left in the old folder");
        assert!(brain_dir(&ws).join("facts").join("moving-note.md").exists());
        let r = ok(&app, &orch, "brain_read", json!({"title": "Moving note"})).await;
        assert!(r.contains("new copy") && !r.contains("old copy"), "{r}");
    }

    // The removal never reaches a note the worker couldn't replace.
    #[tokio::test]
    async fn worker_cannot_remove_an_orchestrator_note_by_moving_its_type() {
        let (app, ws, orch) = crate::app::v1_test_app();
        add_thread(&app, "t1", &ws);
        ok(&app, &orch, "brain_write", json!({"title": "Orch decision", "body": "orchestrator's", "type": "decision"})).await;
        ok(&app, &orch, "brain_write", json!({"title": "Orch pinned", "body": "pinned one", "type": "rule", "pinned": true})).await;
        for (title, kind) in [("Orch decision", "fact"), ("Orch pinned", "fact")] {
            refused(&app, "t1", "brain_write", json!({"title": title, "body": "mine", "type": kind})).await;
        }
        assert!(brain_dir(&ws).join("decisions").join("orch-decision.md").exists());
        assert!(brain_dir(&ws).join("rules").join("orch-pinned.md").exists());
    }
}
