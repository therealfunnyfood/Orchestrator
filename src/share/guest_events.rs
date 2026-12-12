//! The guest event allowlist (docs/plan-shared-workspaces-v2.md §2.6, H2, I6, I10): what of a
//! workspace's hub events a guest's event stream may carry. Fail closed: an event whose kind
//! (or, for the `v1` and `business` families, `kind:event`) isn't in `GUEST_EVENTS` is
//! dropped, and a listed one keeps only its listed fields. A Needs event passes only with
//! `audience == "workspace"`.
//!
//! The stream reads `Hub::subscribe_ws` (only events stamped with the guest's workspace),
//! then `filter`, then the Guest scrub profile (`scrub::guest`). `HOST_ONLY` names every
//! other kind the source emits, so a new kind has to be classified (`every_event_kind_classified`).

use serde_json::{Map, Value};

/// One kind a guest may receive, and the fields it keeps.
pub struct GuestRule {
    /// The event's `kind`, or `kind:event` for the `v1` and `business` families.
    pub key: &'static str,
    pub fields: &'static [&'static str],
    /// Passes only with `audience == "workspace"` (Needs entries, I10).
    pub needs_audience: bool,
}

/// The kinds a guest may receive (a shared workspace's chats as they happen, and its
/// workspace-audience Needs entries). Everything else is host-only.
pub const GUEST_EVENTS: &[GuestRule] = &[
    // A chat's messages and its streamed reply.
    GuestRule { key: "user", fields: &["kind", "thread", "ts", "text", "turn_id", "origin"], needs_audience: false },
    GuestRule { key: "text", fields: &["kind", "thread", "ts", "text", "turn_id"], needs_audience: false },
    GuestRule { key: "delta", fields: &["kind", "thread", "turn_id", "n", "part", "text", "flush"], needs_audience: false },
    GuestRule { key: "draft_reset", fields: &["kind", "thread"], needs_audience: false },
    // v1's message and turn signals (a guest reads the message itself through a GUEST row).
    GuestRule { key: "v1:message_created", fields: &["kind", "event", "thread", "mid", "thread_epoch", "turn_id", "origin", "tainted", "message_kind"], needs_audience: false },
    GuestRule { key: "v1:turn_ended", fields: &["kind", "event", "thread", "turn_id"], needs_audience: false },
    // A Needs entry, only when its audience is the workspace.
    GuestRule { key: "business:needs_you", fields: &["kind", "event", "ts", "text", "ref", "entry_kind", "priority", "level_hint", "audience"], needs_audience: true },
];

/// Every other kind the source emits: never sent to a guest. Listed (not implied) so the
/// source scan proves each one was looked at. Among them: `v1:client_enrolled` and
/// `v1:client_revoked` (the host's devices), `v1:settings_changed`, `v1:plan_changed`,
/// `business:needs_you_changed` (counts over host-only entries too), usage and money events,
/// tool calls and results (host paths and commands), notices (they quote host-only cards).
pub const HOST_ONLY: &[&str] = &[
    "answer", "brain_tidy", "business", "cmd_draft", "cmd_draft_result", "cmd_log", "fork", "gradle", "handoff", "ipc_reply",
    "lessons_sorted", "local_ai_request", "media", "notice", "permission", "pipeline", "plan", "preview", "question", "result",
    "preview_workflow", "resync", "setting_request", "setting_result", "state", "thinking", "toast", "tool_result", "tool_use", "unparsed", "v1", "xcode", "xws_request", "xws_result",
    "v1:client_enrolled", "v1:client_revoked", "v1:plan_changed", "v1:settings_changed",
    "business:budget", "business:busy_changed", "business:deadline_risk", "business:digest", "business:item_completed",
    "business:item_created", "business:item_decided", "business:kill_switch", "business:line_changed", "business:manual_file",
    "business:needs_you_changed", "business:needs_you_daily", "business:pause_changed", "business:payment", "business:urgent_buyer", "business:usage_gate",
];

/// The allowlist key of an event: `kind`, or `kind:event` for the `v1` and `business`
/// families (None: no kind).
pub fn key_of(ev: &Value) -> Option<String> {
    let kind = ev.get("kind")?.as_str()?;
    match (kind, ev.get("event").and_then(Value::as_str)) {
        ("v1" | "business", Some(e)) => Some(format!("{kind}:{e}")),
        _ => Some(kind.to_string()),
    }
}

/// What a guest may see of one (already workspace-scoped) hub event: the listed fields of a
/// listed kind, or None. An orchestrator's key becomes the alias `orchestrator` (its key is
/// a hash of the host's folder path).
pub fn filter(ev: &Value) -> Option<Value> {
    let key = key_of(ev)?;
    let rule = GUEST_EVENTS.iter().find(|r| r.key == key)?;
    if rule.needs_audience && ev.get("audience").and_then(Value::as_str) != Some("workspace") {
        return None;
    }
    let mut out = Map::new();
    for f in rule.fields {
        if let Some(v) = ev.get(*f) {
            out.insert((*f).to_string(), v.clone());
        }
    }
    if let Some(o) = out.get_mut("origin") {
        *o = Value::from(guest_origin(o));
    }
    if let Some(Value::String(t)) = out.get_mut("thread") {
        if t.starts_with(crate::app::ORCHESTRATOR) {
            *t = crate::app::ORCHESTRATOR.to_string();
        }
    }
    Some(Value::Object(out))
}

/// An event's `origin` in the guest's vocabulary: `host` (the user, in the window or on a
/// paired device: `client:<id>` names the host's device), `agent` (any agent, another
/// workspace's too: `xws:<name>` names that workspace), `guest`, `system`. Anything else is
/// `system` (fail closed: no raw origin reaches a guest).
fn guest_origin(o: &Value) -> &'static str {
    match o.as_str().unwrap_or("") {
        "you" => "host",
        c if c.starts_with("client:") => "host",
        "agent" => "agent",
        x if x.starts_with("xws:") => "agent",
        "guest" => "guest",
        g if g.starts_with("guest:") => "guest",
        _ => "system",
    }
}

#[cfg(test)]
#[path = "guest_events_tests.rs"]
mod tests;
