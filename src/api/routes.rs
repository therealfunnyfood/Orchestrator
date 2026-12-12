//! The v1 route table and the coverage table of every window (IPC) op (design §3.8, §6.2).
//!
//! 0.7.0 ships no routes: `ROUTES` is empty. Each later release adds its rows here, and the
//! router and the tests are checked against this table.

/// What a client needs to call a route (design §1.2).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Status,
    Read,
    Stop,
    Act,
    Chat,
    Decide,
    /// 0.7.3: `setting` / `spend` / `setreq` intents (each needs a phone's sign_key).
    Settings,
    Spend,
}

/// How a route is authenticated: `Req` is request auth (§1.5), `Intent` a phone intent
/// only (§1.6), `Both` either (request auth "via client", or the intent kind as the user).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Auth {
    Req,
    Intent(&'static str),
    Both(&'static str),
}

impl Auth {
    /// The intent kind this route takes, if any.
    pub fn intent(self) -> Option<&'static str> {
        match self {
            Auth::Req => None,
            Auth::Intent(k) | Auth::Both(k) => Some(k),
        }
    }
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug)]
pub struct Route {
    pub method: &'static str,
    /// Under /api/v1, with `{ws}`-style parameters.
    pub path: &'static str,
    pub scope: Scope,
    pub auth: Auth,
    pub release: &'static str,
    /// The window op it reaches, if any (checked against IPC_COVERAGE).
    pub ipc: Option<&'static str>,
    /// The GUEST column (docs/plan-shared-workspaces-v2.md §2.3, I4): what a `guest`-kind
    /// client may do on this row. `None` = blocked; every row is `None` until a sharing
    /// slice opens one, so a guest reaches nothing (fail closed). Checked by client kind in
    /// `v1::dispatch`'s guest gate, over any transport.
    pub guest: Option<GuestRule>,
}

/// How a row is opened to a guest. No row is open yet: V2 adds the rules (Orch-Sig only).
/// Uninhabited until then, so `Some(_)` can't be written and every row is `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuestRule {}

const fn r(method: &'static str, path: &'static str, scope: Scope, ipc: Option<&'static str>) -> Route {
    Route { method, path, scope, auth: Auth::Req, release: "0.7.1", ipc, guest: None }
}

/// A 0.7.1 route that also takes an intent from 0.7.2 (the signed form is the user's).
const fn both(method: &'static str, path: &'static str, scope: Scope, kind: &'static str, ipc: Option<&'static str>) -> Route {
    Route { method, path, scope, auth: Auth::Both(kind), release: "0.7.1", ipc, guest: None }
}

/// A 0.7.2 intent-only route.
const fn intent(method: &'static str, path: &'static str, kind: &'static str, ipc: Option<&'static str>) -> Route {
    Route { method, path, scope: Scope::Decide, auth: Auth::Intent(kind), release: "0.7.2", ipc, guest: None }
}

/// A 0.7.2b row: the same, released later.
const fn b2(mut r: Route) -> Route {
    r.release = "0.7.2b";
    r
}

/// A 0.7.3 row (settings, spend and budget from the phone).
const fn s3(method: &'static str, path: &'static str, scope: Scope, auth: Auth, ipc: Option<&'static str>) -> Route {
    Route { method, path, scope, auth, release: "0.7.3", ipc, guest: None }
}

/// A 0.8.0 row (pipeline stages from the phone: the board, and Approve / Redo / Pick).
const fn p8(method: &'static str, path: &'static str, scope: Scope, auth: Auth, ipc: Option<&'static str>) -> Route {
    Route { method, path, scope, auth, release: "0.8.0", ipc, guest: None }
}

/// The second kind a route takes, for the listed exceptions to "one route, one kind"
/// (§1.6): `PUT /kill-switch`, where the body picks the kind (`on:true` control, `on:false`
/// kill_all), `POST …/needs/{id}/answer`, where the stored entry picks it (an alert
/// needs `need`, any other entry `chat_op`), and the two 0.7.3 `PUT …/settings/{op}`
/// routes, where the op picks it (`setting` or `spend`, settings_v1::SETTINGS_V1). The
/// router lets either through its precheck; the route then refuses the kind its body,
/// entry or op doesn't pick (`bad_signature`).
pub fn second_kind(r: &Route) -> Option<&'static str> {
    match (r.method, r.path) {
        ("PUT", "/kill-switch") => Some("kill_all"),
        ("POST", "/workspaces/{ws}/needs/{id}/answer") => Some("chat_op"),
        ("PUT", "/settings/{op}" | "/workspaces/{ws}/settings/{op}") => Some("spend"),
        _ => None,
    }
}

/// Request-auth `chat` writes a `chat_intent_only` client may still make (C1.5): an upload
/// says nothing until a signed send attaches it, and deleting its own queued messages is a
/// stop. Every other chat-scope write (send, edit, answer, Needs you answer, new thread,
/// handoff, send-now) answers `401 intent_required` for such a client.
pub const CHAT_REQ_STILL_OK: &[(&str, &str)] = &[
    ("POST", "/workspaces/{ws}/threads/{t}/media"),
    ("DELETE", "/workspaces/{ws}/threads/{t}/queued/{id}"),
    ("DELETE", "/workspaces/{ws}/threads/{t}/queued"),
];

/// Does a `chat_intent_only` client's request-auth call to `r` need an intent instead?
pub fn chat_needs_intent(r: &Route) -> bool {
    r.scope == Scope::Chat && r.method != "GET" && !CHAT_REQ_STILL_OK.contains(&(r.method, r.path))
}

/// Every intent kind a route takes (empty for request auth only).
pub fn kinds(r: &Route) -> Vec<&'static str> {
    r.auth.intent().into_iter().chain(second_kind(r)).collect()
}

use Scope::*;

/// Every /api/v1 route (design §3). The router matches against this table only.
/// `scope` is what the route needs in its workspace (meta routes: any grant).
pub const ROUTES: &[Route] = &[
    // §3.1 meta and clients
    r("GET", "/", Status, None),
    r("GET", "/me", Status, None),
    both("DELETE", "/clients/me", Status, "revoke", None),
    // §3.2 workspaces, status, snapshots
    r("GET", "/workspaces", Status, None),
    r("GET", "/workspaces/{ws}/status", Status, None),
    r("GET", "/workspaces/{ws}/snapshot", Read, None),
    r("GET", "/workspaces/{ws}/state", Read, None),
    r("GET", "/search", Read, None),
    // §3.3 threads (reads)
    r("GET", "/workspaces/{ws}/threads", Read, None),
    r("GET", "/workspaces/{ws}/threads/{t}", Read, None),
    r("GET", "/workspaces/{ws}/threads/{t}/messages", Read, None),
    // the rest of a clipped message's text (0.7.2b "Response size caps")
    b2(r("GET", "/workspaces/{ws}/threads/{t}/messages/{mid}/text", Read, None)),
    // media an agent showed or a message attached, and uploads (0.7.2b "Media")
    b2(r("GET", "/workspaces/{ws}/threads/{t}/media/{id}", Read, None)),
    b2(r("POST", "/workspaces/{ws}/threads/{t}/media", Chat, None)),
    // §3.3 chat (writes): "via client", never "you" (B1)
    both("POST", "/workspaces/{ws}/threads/{t}/messages", Chat, "chat", Some("send")),
    // "you" for the other chat writes: intent:chat_op (0.7.2b)
    both("PATCH", "/workspaces/{ws}/threads/{t}/messages/{mid}", Chat, "chat_op", Some("edit")),
    both("POST", "/workspaces/{ws}/threads", Chat, "chat_op", Some("thread_create")),
    // The window calls handoff over its own /api/handoff, not an IPC op.
    b2(both("POST", "/workspaces/{ws}/threads/{t}/handoff", Chat, "chat_op", None)),
    r("POST", "/workspaces/{ws}/threads/{t}/stop", Stop, None),
    intent("POST", "/workspaces/{ws}/threads/{t}/resolve", "resolve", Some("resolve")),
    r("GET", "/workspaces/{ws}/threads/{t}/queued", Read, Some("queue_msg")),
    r("POST", "/workspaces/{ws}/threads/{t}/queued/{id}/now", Chat, Some("queue_msg")),
    r("DELETE", "/workspaces/{ws}/threads/{t}/queued/{id}", Chat, Some("queue_msg")),
    r("DELETE", "/workspaces/{ws}/threads/{t}/queued", Chat, Some("queue_msg")),
    r("GET", "/workspaces/{ws}/questions", Read, None),
    both("POST", "/workspaces/{ws}/questions/{id}/answer", Chat, "chat_op", Some("answer")),
    b2(intent("POST", "/workspaces/{ws}/questions/{id}/permission", "permission", Some("answer"))),
    // §3.4 Needs you (reads)
    r("GET", "/needs", Read, None),
    r("GET", "/workspaces/{ws}/needs", Read, Some("need")),
    // Before the {action} row: the router takes the first match.
    both("POST", "/workspaces/{ws}/needs/{id}/answer", Chat, "need", Some("need")),
    both("POST", "/workspaces/{ws}/needs/{id}/{action}", Act, "need", Some("need")),
    // §3.5 queue (reads)
    r("GET", "/workspaces/{ws}/queue", Read, None),
    r("GET", "/workspaces/{ws}/queue/{item}", Read, None),
    r("GET", "/workspaces/{ws}/queue/{item}/attachments/{name}", Read, None),
    r("POST", "/workspaces/{ws}/queue/{item}/files", Act, None),
    // 0.8.0 pipelines (docs/pipeline-wave5-plan.md): the board read-only; a user-gated
    // stage's Approve / Redo / Pick by signed intent only.
    p8("GET", "/workspaces/{ws}/pipelines", Read, Auth::Req, None),
    p8("GET", "/workspaces/{ws}/pipelines/{pid}", Read, Auth::Req, None),
    p8("GET", "/workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/files/{slot}", Read, Auth::Req, None),
    p8("POST", "/workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/decision", Decide, Auth::Intent("pipeline_decide"), Some("pipeline_decide")),
    p8("POST", "/workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/pick", Decide, Auth::Intent("pipeline_pick"), Some("pipeline_pick")),
    // §3.5 decisions (0.7.2): phone intents only
    intent("POST", "/workspaces/{ws}/queue/{item}/decision", "decide", Some("queue_decide")),
    intent("POST", "/workspaces/{ws}/queue/decisions", "batch", Some("queue_approve_low_risk")),
    intent("POST", "/workspaces/{ws}/queue/{item}/revisions", "revise", None),
    intent("POST", "/workspaces/{ws}/queue/{item}/done", "done", Some("queue_done")),
    intent("POST", "/workspaces/{ws}/inbox", "inbox", None),
    // §3.6 pauses (read)
    r("GET", "/workspaces/{ws}/pauses", Status, None),
    both("PUT", "/workspaces/{ws}/pauses/{target}", Stop, "control", Some("set_outbound_paused")),
    b2(r("GET", "/kill-switch", Status, None)),
    // on: stop (request auth) or intent:control; off: intent:kill_all (0.7.2b, decide on "*")
    both("PUT", "/kill-switch", Stop, "control", Some("set_outbound_paused")),
    r("PUT", "/workspaces/{ws}/phone", Stop, Some("set_phone_feed")),
    // §3.7 read-only views
    r("GET", "/usage", Status, None),
    r("GET", "/workspaces/{ws}/money", Read, None),
    r("GET", "/workspaces/{ws}/lines", Read, None),
    r("GET", "/workspaces/{ws}/budget", Read, None),
    r("GET", "/workspaces/{ws}/schedules", Read, None),
    r("GET", "/workspaces/{ws}/notes", Read, None),
    r("GET", "/lessons", Read, None),
    r("GET", "/settings", Read, None),
    r("GET", "/busy", Status, None),
    r("GET", "/workspaces/{ws}/digests", Status, None),
    r("POST", "/usage/refresh", Act, None),
    r("POST", "/workspaces/{ws}/digests/send-now", Act, Some("digest_now")),
    r("POST", "/workspaces/{ws}/notifications/test", Act, Some("notify_test")),
    r("POST", "/app/show", Act, None),
    // §3.9 events (SSE; signed like any GET)
    r("GET", "/events", Status, None),
    // 0.7.3 settings, spend and budget from the phone (api/v1_settings.rs). The PUT rows
    // take `setting` or `spend` (the op picks); their scope is the op's own.
    s3("GET", "/settings/v1", Read, Auth::Req, None),
    s3("GET", "/workspaces/{ws}/settings/v1", Read, Auth::Req, None),
    s3("PUT", "/settings/{op}", Settings, Auth::Intent("setting"), None),
    s3("PUT", "/workspaces/{ws}/settings/{op}", Settings, Auth::Intent("setting"), None),
    s3("GET", "/workspaces/{ws}/setting-requests", Read, Auth::Req, Some("setting_req")),
    s3("POST", "/workspaces/{ws}/setting-requests/{id}/answer", Settings, Auth::Intent("setreq"), Some("setting_req")),
    s3("PUT", "/phone", Stop, Auth::Req, Some("set_phone_settings")),
];

/// The largest body a route takes (checked before it's read): none for GET and DELETE,
/// a manual task's file for the files route, a small JSON body otherwise.
pub fn body_cap(r: &Route) -> usize {
    match (r.method, r.path) {
        ("GET" | "DELETE", _) => 0,
        (_, "/workspaces/{ws}/queue/{item}/files") => 32 * 1024 * 1024,
        // 25 MB of file as base64, plus the JSON around it.
        (_, "/workspaces/{ws}/inbox" | "/workspaces/{ws}/threads/{t}/media") => 35 * 1024 * 1024,
        _ => 64 * 1024,
    }
}

/// Where a window op is reachable from outside the window (read by tests).
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Coverage {
    /// Planned (or shipped) on v1: the release and what it needs.
    V1(&'static str),
    /// Spend, settings or admin: window only until someone needs it (§8 Later-B).
    WindowForNow,
    /// Never over the API (enrolment, clipboard, window plumbing, approving setting changes).
    WindowAlways,
}

use Coverage::*;

/// Every op in main.rs's `USER_OPS` and `handle_ipc`, classified (design §3.8). A new op
/// fails `ipc_coverage_is_complete` until it's added here. `queue_msg`'s sub-ops (`now`,
/// `remove`, `clear`) are covered by its row.
#[allow(dead_code)]
pub const IPC_COVERAGE: &[(&str, Coverage)] = &[
    ("send", V1("chat 0.7.1; \"you\" via intent:chat 0.7.2")),
    ("edit", V1("chat 0.7.1; \"you\" via intent:chat_op 0.7.2b")),
    ("answer", V1("chat 0.7.1; \"you\" via intent:chat_op 0.7.2b; permission prompts via intent:permission 0.7.2b (allow and deny, never Always allow)")),
    ("queue_msg", V1("read / chat 0.7.1, own queued messages only")),
    ("thread_create", V1("chat 0.7.1, default model and backend only; \"you\" via intent:chat_op 0.7.2b")),
    ("resolve", V1("intent:resolve 0.7.2")),
    ("queue_decide", V1("intent:decide 0.7.2")),
    ("queue_approve_low_risk", V1("intent:batch 0.7.2")),
    ("queue_done", V1("intent:done 0.7.2")),
    ("need", V1("act 0.7.1 / intent:need 0.7.2")),
    ("set_outbound_paused", V1("on: stop 0.7.1; off: intent:control 0.7.2; app-wide off: intent:kill_all 0.7.2b")),
    ("set_workspace_paused", V1("on: stop 0.7.1; off: intent:control 0.7.2")),
    ("set_phone_feed", V1("off: stop 0.7.1; on: window only")),
    ("set_phone_decide", V1("off: stop 0.7.1, every workspace kind from 0.7.2b; on: window only")),
    ("set_phone_settings", V1("off: stop 0.7.3 (PUT /phone, PUT /workspaces/{ws}/phone); on: window only")),
    ("notify_test", V1("act 0.7.1")),
    ("digest_now", V1("act 0.7.1")),
    ("permission", WindowForNow),
    ("settings_user", V1("intent:setting ops user.<key> 0.7.3, phone-safe keys only (settings_v1::SETTINGS_USER_KEYS)")),
    ("local_test", WindowForNow),
    ("mix", V1("intent:spend op mix 0.7.3")),
    ("configure", V1("intent:setting op thread_model 0.7.3")),
    ("line", V1("intent:spend op line 0.7.3")),
    ("set_notify", V1("intent:setting op notify 0.7.3")),
    ("busy_set", V1("intent:setting op busy 0.7.3 (app-wide)")),
    ("set_digests", V1("intent:setting op digests 0.7.3")),
    ("set_lesson_scope", V1("intent:setting op lesson_scope 0.7.3")),
    ("set_workspace_kind", WindowForNow),
    ("set_capacity", V1("intent:spend op capacity 0.7.3")),
    ("set_budget", V1("intent:spend op budget 0.7.3")),
    ("schedule", V1("intent:setting op schedule 0.7.3, also needs chat")),
    // Allowing messages between sessions (once, always, the rules, the allow-all switch) is
    // the user's: never over the API.
    ("xws", WindowAlways),
    // Sending a Command draft speaks to a workspace as the user: never over the API.
    ("cmd_draft", WindowAlways),
    ("brief_note_user", WindowForNow),
    // The Brief tab's read of the Brain notes (lesson text): the window's, never over the API.
    ("brief_view", WindowAlways),
    ("lessons_user", WindowForNow),
    ("vault_set", WindowForNow),
    ("vault_remove", WindowForNow),
    ("orch_reset", WindowForNow),
    ("thread_delete", WindowForNow),
    ("import", WindowForNow),
    ("workspace_close", WindowForNow),
    // The Brain tab's pin, commit-to-git and Obsidian opener: the user's clicks, never over the API.
    ("brain_list", WindowAlways),
    ("brain_note", WindowAlways),
    ("brain_tidy_apply", WindowAlways),
    // Brain v2 S5: Undo of an applied Compress lessons card, and the Claude Code memory card's answer.
    ("brain_tidy_undo", WindowAlways),
    // Brain v2 S6: "Compress lessons" starts a thread on the user's plan: the window's click only.
    ("lessons_compress", WindowAlways),
    ("memory_card", WindowAlways),
    ("brain_tidy_diff", WindowAlways),
    ("brain_pin", WindowAlways),
    ("brain_commit", WindowAlways),
    ("brain_open", WindowAlways),
    ("update_install", WindowForNow),
    ("phone_enroll_begin", WindowAlways),
    ("phone_enroll_confirm", WindowAlways),
    ("phone_enroll_cancel", WindowAlways),
    ("phone_revoke", WindowAlways),
    ("client_enroll_begin", WindowAlways),
    ("client_enroll_bundle", WindowAlways),
    ("client_enroll_confirm", WindowAlways),
    ("client_enroll_cancel", WindowAlways),
    // Revoking from the window; a client revokes itself with DELETE /clients/me.
    ("client_revoke", WindowAlways),
    ("client_clear_suspect", WindowAlways),
    // "Chat by intent only" (0.7.2b, C1.5): changed only in the window.
    ("client_set_chat_intent_only", WindowAlways),
    // Edit access (a paired client's grants): changed only in the window.
    ("client_set_grants", WindowAlways),
    ("copy", WindowAlways),
    ("inbox_clipboard", WindowAlways),
    ("pop_out_pane", WindowAlways),
    // Added in 0.6.8, after the design's table: approving an agent's setting change was the
    // user's alone in the window; 0.7.3 lets a phone-signed `setreq` answer the allowlisted
    // ops (the design's "0.7.3: settings, spend and budget from the phone"). Cancelling a
    // timed revert stays the window's.
    ("setting_req", V1("intent:setreq 0.7.3, ops in settings_v1::SETTINGS_V1 only; others window only")),
    ("local_setup_start", WindowAlways),
    ("local_ai_req", WindowAlways),
    ("setting_revert_cancel", WindowAlways),
    // Approve / Redo on a pipeline stage: the phone's signed intent (0.8.0, a user-gated
    // stage only), never the shared token (docs/content-pipeline-design.md §4).
    ("pipeline_decide", V1("intent:pipeline_decide 0.8.0")),
    // Device preview (docs/device-preview-design.md §7): the panel's view state; agents get
    // `preview_open` (MCP, S2). The user's own choices (which URL may load, the agent
    // opt-ins) are never over the API.
    ("preview_set", WindowForNow),
    ("preview_prefs_user", WindowAlways),
    ("preview_secret_set", WindowAlways),
    ("preview_secret_clear", WindowAlways),
    ("preview_cloud", WindowAlways),
    // S7: writing the workflow file and approving an agent's build (spends the user's minutes).
    ("preview_add_workflow", WindowAlways),
    ("preview_build_decide", WindowAlways),
    ("preview_mac", WindowAlways),
    // A pick among a stage's choices (P16): the phone's signed intent (0.8.0, P6).
    ("pipeline_pick", V1("intent:pipeline_pick 0.8.0")),
    // The user's own gate per pipeline stage (P18): window only, never the phone (wave-2
    // plan, P6).
    ("pipeline_gate", WindowAlways),
    // Archive / Unarchive finished pipeline items (P30, wave 3): the window's for now.
    ("pipeline_archive", WindowForNow),
    // Wave 4: opening a folder on the desktop is the window's alone, never the phone (P28);
    // a report export (P29) and starting from a template (P4) are the window's for now.
    ("pipeline_open_folder", WindowAlways),
    ("pipeline_report", WindowForNow),
    ("pipeline_template", WindowForNow),
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// The ops main.rs handles: the match arms of `user_op` and `handle_ipc`, USER_OPS, and the
    /// share ops (handle_ipc sends them all through one `share_*` arm).
    fn main_ops() -> BTreeSet<String> {
        let share: Vec<&str> = crate::share::ops::SHARE_OPS.iter().map(|o| o.name).collect();
        ops_from(include_str!("../main.rs"), &share)
    }

    /// `main_ops()` over the given main.rs source and share op names.
    fn ops_from(main: &str, share_ops: &[&str]) -> BTreeSet<String> {
        let main = main.replace("\r\n", "\n");
        // Up to its test module (a #[cfg(test)] helper inside window_entry stays).
        let main = &main[..main.find("#[cfg(test)]\nmod tests").unwrap_or(main.len())];
        let mut ops = BTreeSet::new();
        for f in ["async fn user_op(", "fn handle_ipc("] {
            let start = main.find(f).unwrap_or_else(|| panic!("{f} not found in main.rs"));
            // The function's own indent (it may sit inside a module), then its end: the
            // first line that is exactly that indent and "}".
            let line_start = main[..start].rfind('\n').map_or(0, |i| i + 1);
            let indent = &main[line_start..start];
            let indent = &indent[..indent.len() - indent.trim_start().len()];
            let end = start + main[start..].find(&format!("\n{indent}}}\n")).unwrap();
            let arm = format!("{indent}        \"");
            for line in main[start..end].lines() {
                let l = line.trim_start();
                // A match arm on an op: `"name" => ...` at the match's own indent.
                if line.starts_with(&arm) {
                    if let Some(rest) = l.strip_prefix('"') {
                        if let Some((name, tail)) = rest.split_once('"') {
                            if tail.trim_start().starts_with("=>") {
                                // Share ops come only from SHARE_OPS: a literal arm would dodge the table.
                                assert!(!name.starts_with("share_"), "handle_ipc has a literal arm for {name}: share ops go through the share_* arm and SHARE_OPS");
                                ops.insert(name.to_string());
                            }
                        }
                    }
                }
            }
        }
        let uo = main.find("const USER_OPS").unwrap();
        let list = &main[uo..uo + main[uo..].find(";\n").unwrap()];
        let list = &list[list.find('=').unwrap()..];
        for part in list.split('"').skip(1).step_by(2) {
            ops.insert(part.to_string());
        }
        ops.extend(share_ops.iter().map(|o| o.to_string()));
        ops
    }

    /// Every window op is classified, and nothing is classified that doesn't exist (§3.8).
    #[test]
    fn ipc_coverage_is_complete() {
        let ops = main_ops();
        assert!(ops.len() >= 40, "found only {} ops: the parser broke", ops.len());
        let covered: BTreeSet<String> = IPC_COVERAGE.iter().map(|(o, _)| o.to_string()).collect();
        assert_eq!(covered.len(), IPC_COVERAGE.len(), "an op is listed twice in IPC_COVERAGE");
        let (missing, stale) = coverage_gaps(&ops);
        assert!(missing.is_empty(), "classify these window ops in api::routes::IPC_COVERAGE: {missing:?}");
        assert!(stale.is_empty(), "IPC_COVERAGE lists ops main.rs doesn't have: {stale:?}");
    }

    /// The ops missing from IPC_COVERAGE, and the IPC_COVERAGE rows naming no op.
    fn coverage_gaps(ops: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
        let covered: BTreeSet<String> = IPC_COVERAGE.iter().map(|(o, _)| o.to_string()).collect();
        (ops.difference(&covered).cloned().collect(), covered.difference(ops).cloned().collect())
    }

    /// Share ops reach the window through one `share_*` arm, so `main_ops()` takes their names
    /// from share::ops::SHARE_OPS: a share op without an IPC_COVERAGE row fails the coverage
    /// check (a planted, test-only name here).
    #[test]
    fn share_ops_in_ipc_coverage() {
        let main = include_str!("../main.rs");
        let planted = ops_from(main, &["share_planted_probe"]);
        assert!(planted.contains("share_planted_probe"), "main_ops() must include every SHARE_OPS name");
        assert_eq!(coverage_gaps(&planted).0, vec!["share_planted_probe".to_string()], "a share op without a row is caught");
        let real = main_ops();
        for o in crate::share::ops::SHARE_OPS {
            assert!(real.contains(o.name), "{} is in SHARE_OPS but not in main_ops()", o.name);
        }
        // A literal share_ arm (it could never run) is refused.
        let dead = main.replace("            \"queue_decide\" => {", "            \"share_x\" => {}\n            \"queue_decide\" => {");
        assert!(dead != main && std::panic::catch_unwind(|| ops_from(&dead, &[])).is_err(), "a literal share_ arm must be rejected");
        assert!(main.contains("op if op.starts_with(\"share_\") => pipeline_ipc(app, msg, share::ops::dispatch)"), "handle_ipc's share_* arm");
    }

    /// A literal `"share_…" =>` arm in handle_ipc is refused (it would bypass SHARE_OPS).
    #[test]
    #[should_panic(expected = "literal arm for share_x")]
    fn literal_share_arm_is_refused() {
        let fake = "async fn user_op(x: u8) {\n    match x {\n        \"a\" => 1,\n    }\n}\nfn handle_ipc(x: u8) {\n    match x {\n        \"share_x\" => 1,\n    }\n}\nconst USER_OPS: &[&str] = &[\"a\"];\n";
        ops_from(fake, &[]);
    }

    /// D18: "Compress lessons" starts a thread on the user's plan, so it is the window's click
    /// alone: WindowAlways, no v1 route (phone or web client) reaches it, it is a sealed
    /// USER_OPS op, and nothing in the HTTP API, web.rs or the MCP server calls it. The
    /// window's own path does start a run (control).
    #[tokio::test]
    async fn lessons_compress_is_window_only() {
        let c = IPC_COVERAGE.iter().find(|(o, _)| *o == "lessons_compress").expect("lessons_compress is classified").1;
        assert_eq!(c, WindowAlways, "lessons_compress must stay window only");
        assert!(ROUTES.iter().all(|r| r.ipc != Some("lessons_compress")), "no v1 route may reach lessons_compress");
        assert!(crate::USER_OPS.contains(&"lessons_compress"), "a sealed window op");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        // Each file's code without its test module (the tests name the op).
        let code = |p: &std::path::Path| {
            let t = std::fs::read_to_string(p).unwrap_or_default().replace("\r\n", "\n");
            t[..t.find("#[cfg(test)]\nmod tests").unwrap_or(t.len())].to_string()
        };
        let mut srcs: Vec<(String, String)> = std::fs::read_dir(dir.join("api")).unwrap().flatten().map(|e| e.path())
            .filter(|p| !p.to_string_lossy().ends_with("_tests.rs")).map(|p| (p.display().to_string(), code(&p))).collect();
        assert!(srcs.len() > 5, "src/api not found");
        for f in ["web.rs", "mcp.rs", "mcp_tools.rs"] {
            srcs.push((f.to_string(), code(&dir.join(f))));
        }
        assert!(srcs.iter().any(|(_, c)| c.contains("WindowAlways")) && srcs.iter().any(|(n, c)| n == "mcp.rs" && c.contains("fn tool_brain_compress_propose")), "the scan reads real code");
        for (name, src) in &srcs {
            assert!(!src.contains(".lessons_compress("), "{name} must not call lessons_compress");
        }
        let (app, _, _) = crate::app::compress_test_app();
        let r = crate::user_op(&crate::test_seal(), &app, &serde_json::json!({"op": "lessons_compress", "scope": "ws"})).await.unwrap();
        assert_eq!(r["thread"], "compress-ws", "the window's path starts a run: {r}");
    }

    /// No v1 route reaches an op that's window only (design §6.3).
    #[test]
    fn v1_has_no_window_only_route() {
        for r in ROUTES {
            if let Some(op) = r.ipc {
                let c = IPC_COVERAGE.iter().find(|(o, _)| *o == op).unwrap_or_else(|| panic!("{} {} reaches unknown op {op}", r.method, r.path)).1;
                assert!(matches!(c, V1(_)), "{} {} reaches window-only op {op}", r.method, r.path);
            }
        }
        // Enrolment, cancelling a setting revert, message permissions (xws), Command drafts and the
        // device preview's own choices and tokens, pipeline stage gates (pipeline_gate) and opening a stage folder (pipeline_open_folder) are never routes (0.7.3 answers agents' setting
        // requests by setreq: setting_req).
        for (op, c) in IPC_COVERAGE {
            if op.starts_with("phone_enroll") || op.starts_with("client_enroll") || *op == "client_set_grants" || (op.starts_with("setting_") && *op != "setting_req") || *op == "xws" || *op == "cmd_draft" || *op == "preview_prefs_user" || op.starts_with("preview_secret") || *op == "preview_cloud" || *op == "preview_add_workflow" || *op == "preview_build_decide" || *op == "preview_mac" || *op == "pipeline_gate" || *op == "pipeline_open_folder" || op.starts_with("brain_") || *op == "memory_card" {
                assert_eq!(*c, WindowAlways, "{op} must stay window only");
            }
        }
    }

    /// Routes are unique; the intent-only rows are 0.7.2 or later and need `decide` (0.7.3:
    /// `settings` or `spend`); every intent kind has a route; a route takes one kind, except
    /// the ones listed in `second_kind`. Mounted only through the v1 router (web.rs merges it; it names no v1
    /// path itself).
    #[test]
    fn routes_are_unique_and_intents_are_0_7_2() {
        let mut seen = BTreeSet::new();
        for r in ROUTES {
            assert!(seen.insert((r.method, r.path)), "{} {} listed twice", r.method, r.path);
            assert!(["0.7.1", "0.7.2", "0.7.2b", "0.7.3", "0.8.0"].contains(&r.release), "{}", r.path);
            match r.auth {
                Auth::Intent(k) => {
                    // 0.8.0: pipeline stage decisions need `decide` (Redo's `chat` is checked too).
                    let scope_ok = if r.release == "0.7.3" { matches!(r.scope, Scope::Settings | Scope::Spend) } else { r.scope == Scope::Decide };
                    assert!(r.release != "0.7.1" && scope_ok, "{}", r.path);
                    assert!(super::super::intents::label_of(k).is_some());
                }
                Auth::Both(k) => {
                    assert!(super::super::intents::label_of(k).is_some());
                }
                Auth::Req => {
                    assert!(!matches!(r.scope, Scope::Decide | Scope::Settings | Scope::Spend), "{}", r.path);
                }
            }
        }
        for (k, _) in super::super::intents::KINDS {
            assert!(ROUTES.iter().any(|r| kinds(r).contains(k)), "no route takes {k} intents");
        }
        // Exactly the listed exceptions take a second kind.
        let two: Vec<_> = ROUTES.iter().filter(|r| kinds(r).len() > 1).map(|r| (r.method, r.path)).collect();
        assert_eq!(two, [("POST", "/workspaces/{ws}/needs/{id}/answer"), ("PUT", "/kill-switch"), ("PUT", "/settings/{op}"), ("PUT", "/workspaces/{ws}/settings/{op}")]);
        assert_eq!(kinds(ROUTES.iter().find(|r| r.path == "/kill-switch" && r.method == "PUT").unwrap()), ["control", "kill_all"]);
        let web = include_str!("../web.rs");
        assert!(!web.contains("\"/api/v1"), "v1 routes live in api/v1.rs, not web.rs");
    }
}
