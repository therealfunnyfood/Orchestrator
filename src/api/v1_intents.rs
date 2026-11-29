//! The v1 intent routes (docs/api-design.md §1.6, 0.7.2): decisions, revisions, manual Done,
//! inbox, alert Needs you actions, resolve, "you" chat, signed pauses and resumes, and a
//! phone's self-revoke.
//!
//! The check order is §1.6's: the header, a known live client with a sign_key, the kind
//! this route takes, the ts window and the start rule (before the body is read); then the
//! grant and the decisions switch; the signature over the string rebuilt from the body's
//! typed fields; the nonce unseen; the rate limit; the current hashes (409 `stale_view`); and
//! only then is the nonce used up and the action run with the user's own `By`.

use super::auth::IntentGrant;
use super::clients::Client;
use super::intents::{self, IntentHeader};
use super::routes::{body_cap, Route, Scope};
use super::v1::{err, err_response, need, ok, Err1, Reply, R1};
use super::By;
use crate::app::{App, V1Ws};
use axum::body::Bytes;
use axum::extract::Request;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// Everything an intent route gets. There's no proof yet: `verify` checks the signature
/// over the fields the route rebuilt, and `consume` turns it into the user's `By`.
pub struct ICtx<'a> {
    pub app: &'a Arc<App>,
    pub client: &'a Client,
    h: &'a IntentHeader,
    /// The kind this route takes: the label the server signs under (never the header's).
    kind: &'a str,
    install: &'a str,
    pub params: HashMap<&'static str, String>,
    pub body: &'a [u8],
    what: String,
    now: f64,
    /// The nonce key once used up, where the reply is stored for an idempotent retry.
    used: Mutex<Option<(String, String)>>,
}

impl ICtx<'_> {
    pub fn p(&self, k: &str) -> &str {
        self.params.get(k).map(String::as_str).unwrap_or("")
    }

    pub fn body_as<T: serde::de::DeserializeOwned>(&self) -> Result<T, Err1> {
        serde_json::from_slice(self.body).map_err(|e| err(400, "bad_request", format!("bad body: {e}")))
    }

    /// Steps 4 and 5: `{ws}` is in the grants with `scope`, and (when `switch`) the
    /// workspace's "Allow approve / reject from paired phones" switch is on.
    pub fn ws(&self, scope: Scope, switch: bool) -> Result<V1Ws, Err1> {
        let id = self.p("ws");
        let w = self.app.v1_ws(id).filter(|_| self.client.sees(id)).ok_or_else(|| err(404, "no_workspace", "no workspace with that id in this client's grants"))?;
        need(self.client, id, scope)?;
        if switch && !self.app.phone_decide_on(&w.path) {
            return Err(err(403, "decisions_off", "phone decisions are off for this workspace (turn them on in the window: Settings → Phone)"));
        }
        Ok(w)
    }

    /// Steps 8–10 over the string rebuilt from `parts` (`ws` None only for revoke).
    pub fn verify(&self, ws: Option<&str>, parts: Vec<String>) -> Result<IntentGrant, Err1> {
        let msg = intents::intent_string(self.kind, self.install, &self.client.id, ws, &parts, &self.h.ts, &self.h.nonce);
        match self.app.v1.guard.intent_verify(self.client, self.h, &msg, &self.what, self.now) {
            Ok(g) if g.replay.is_some() => {
                let mut e = err(200, "replay", "");
                e.replay = g.replay;
                Err(e)
            }
            Ok(g) => Ok(g),
            Err(r) => {
                if let Some(id) = &r.now_suspect {
                    self.app.client_suspect(id);
                }
                let mut e: Err1 = r.refusal.into();
                e.retry_after = r.retry_after;
                Err(e)
            }
        }
    }

    /// The current hashes matched (step 11): use up the nonce, then act as the user.
    pub fn consume(&self, g: &IntentGrant) -> Result<By, Err1> {
        let proof = self.app.v1.guard.intent_consume(g, self.now).map_err(|r| Err1::from(r.refusal))?;
        *self.used.lock().unwrap() = Some(g.key.clone());
        Ok(By::Client(proof))
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn handle(app: &Arc<App>, rid: &str, route: &'static Route, params: HashMap<&'static str, String>, kind: &str, clients: &[Client], install: &str, values: &[&[u8]], method: &str, target: &str, _query: HashMap<String, String>, _headers: &HeaderMap, req: Request, now: f64) -> Response {
    let (c, h) = match app.v1.guard.intent_precheck(clients, app.v1.started_s, values, kind, now) {
        Ok(x) => x,
        Err(r) => {
            let mut e: Err1 = r.refusal.into();
            e.retry_after = r.retry_after;
            return err_response(e, rid);
        }
    };
    let cap = body_cap(route);
    let body = match axum::body::to_bytes(req.into_body(), cap).await {
        Ok(b) => b,
        Err(_) => return err_response(err(400, "bad_request", if cap == 0 { "this route takes no body".to_string() } else { format!("the body is larger than {cap} bytes") }), rid),
    };
    let what = format!("{method} {target} {}", crate::phone::sha256_hex_bytes(&body));
    let ctx = ICtx { app, client: c, h: &h, kind, install, params, body: &body, what, now, used: Mutex::new(None) };
    let res = dispatch(route, &ctx);
    if ctx.used.lock().unwrap().is_some() || res.is_ok() {
        app.client_used(&c.id);
    }
    match res {
        Ok(Reply::Json(status, v)) => {
            let bytes = app.v1_scrub(&v.to_string()).into_bytes();
            if let Some(k) = ctx.used.lock().unwrap().as_ref() {
                app.v1.guard.store_reply(k, status.as_u16(), bytes.clone());
            }
            (status, [(header::CONTENT_TYPE, "application/json")], Bytes::from(bytes)).into_response()
        }
        Ok(Reply::Raw(r)) => r,
        Err(e) => err_response(e, rid),
    }
}

fn dispatch(r: &Route, c: &ICtx) -> R1 {
    match (r.method, r.path) {
        ("POST", "/workspaces/{ws}/queue/{item}/decision") => decide(c),
        ("POST", "/workspaces/{ws}/queue/decisions") => batch(c),
        ("POST", "/workspaces/{ws}/queue/{item}/revisions") => revise(c),
        ("POST", "/workspaces/{ws}/queue/{item}/done") => done(c),
        ("POST", "/workspaces/{ws}/inbox") => inbox(c),
        ("POST", "/workspaces/{ws}/needs/{id}/answer") => need_action(c, "answer"),
        ("POST", "/workspaces/{ws}/needs/{id}/{action}") => need_action(c, c.p("action")),
        ("POST", "/workspaces/{ws}/threads/{t}/resolve") => resolve(c),
        ("POST", "/workspaces/{ws}/threads/{t}/messages") => chat(c),
        ("PUT", "/workspaces/{ws}/pauses/{target}") => control(c),
        ("PUT", "/kill-switch") => kill_on(c),
        ("DELETE", "/clients/me") => revoke(c),
        _ => Err(err(404, "not_found", format!("{} {} takes no intent", r.method, r.path))),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecideBody {
    decision: String,
    #[serde(default)]
    reason: String,
    #[serde(default)]
    revision: String,
    payload_hash: String,
    /// Approving despite a failed capacity check: window only, always.
    #[serde(default)]
    force: bool,
}

fn decision_ok(d: &str, reason: &str) -> Result<(), Err1> {
    if d != "approve" && d != "reject" {
        return Err(err(400, "bad_request", "decision is approve or reject"));
    }
    if d == "reject" && reason.trim().is_empty() {
        return Err(err(400, "reason_required", "a rejection needs a reason"));
    }
    Ok(())
}

fn decide(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let b: DecideBody = c.body_as()?;
    if b.force {
        return Err(err(403, "window_only", "approving despite a failed capacity check is done in the window only"));
    }
    decision_ok(&b.decision, &b.reason)?;
    let item = c.p("item");
    let g = c.verify(Some(&w.id), intents::decide_parts(item, &b.decision, &b.revision, &b.payload_hash, &b.reason))?;
    let plan = c.app.v1_decide_check(&w, c.client, item, &b.decision, &b.revision, &b.payload_hash)?;
    let by = c.consume(&g)?;
    ok(c.app.v1_decide_run(&by, item, &b.decision, &b.reason, plan)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchItem {
    item_id: String,
    decision: String,
    payload_hash: String,
    #[serde(default)]
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BatchBody {
    items: Vec<BatchItem>,
}

/// The most items one batch decides.
pub const BATCH_MAX: usize = 50;

/// All-or-nothing validation: every item is checked before any is decided.
fn batch(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let b: BatchBody = c.body_as()?;
    if b.items.is_empty() || b.items.len() > BATCH_MAX {
        return Err(err(400, "bad_request", format!("a batch has 1 to {BATCH_MAX} items")));
    }
    let mut seen = std::collections::HashSet::new();
    for i in &b.items {
        decision_ok(&i.decision, &i.reason)?;
        if !seen.insert(i.item_id.as_str()) {
            return Err(err(400, "bad_request", format!("{} is in the batch twice", i.item_id)));
        }
    }
    let rows: Vec<(&str, &str, &str, &str)> = b.items.iter().map(|i| (i.item_id.as_str(), i.decision.as_str(), i.payload_hash.as_str(), i.reason.as_str())).collect();
    let g = c.verify(Some(&w.id), intents::batch_parts(&rows))?;
    let mut plans = vec![];
    for i in &b.items {
        let p = c.app.v1_decide_check(&w, c.client, &i.item_id, &i.decision, "", &i.payload_hash).map_err(|mut e| {
            e.message = format!("{}: {}", i.item_id, e.message);
            e
        })?;
        plans.push(p);
    }
    let by = c.consume(&g)?;
    let mut out = vec![];
    for (i, p) in b.items.iter().zip(plans) {
        out.push(match c.app.v1_decide_run(&by, &i.item_id, &i.decision, &i.reason, p) {
            Ok(v) => v,
            Err(e) => json!({"ok": false, "item_id": i.item_id, "error": e.code, "message": e.message}),
        });
    }
    ok(json!({"ok": out.iter().all(|v| v["ok"] == true), "items": out, "via": by.via()}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviseBody {
    base_hash: String,
    payload: String,
}

fn revise(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let b: ReviseBody = c.body_as()?;
    let item = c.p("item");
    let g = c.verify(Some(&w.id), intents::revise_parts(item, &b.base_hash, &b.payload))?;
    c.app.v1_revise_check(&w, item, &b.base_hash, &b.payload)?;
    let by = c.consume(&g)?;
    ok(c.app.v1_revise_run(&by, c.client, &w, item, &b.payload)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DoneBody {
    files_hash: String,
}

fn done(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let b: DoneBody = c.body_as()?;
    let item = c.p("item");
    let g = c.verify(Some(&w.id), intents::done_parts(item, &b.files_hash))?;
    let files = c.app.v1_done_check(&w, item, &b.files_hash)?;
    let by = c.consume(&g)?;
    c.app.queue_user_done(item, &by).map_err(|e| err(409, "not_pending", e))?;
    ok(json!({"ok": true, "item_id": item, "files": files, "via": by.via()}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InboxBody {
    name: String,
    data: String,
}

/// A file from the phone into the workspace's inbox (≤ 25 MB; 100 MB per client a day).
fn inbox(c: &ICtx) -> R1 {
    use base64::Engine;
    let w = c.ws(Scope::Decide, true)?;
    let b: InboxBody = c.body_as()?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b.data.trim()).map_err(|e| err(400, "bad_request", format!("data isn't standard base64: {e}")))?;
    if bytes.len() > crate::app::V1_INBOX_FILE_MAX {
        return Err(err(400, "bad_request", "files over 25 MB aren't taken"));
    }
    if b.name.trim().is_empty() {
        return Err(err(400, "bad_request", "name is empty"));
    }
    let g = c.verify(Some(&w.id), intents::inbox_parts(&b.name, &bytes))?;
    c.app.v1_inbox_room(&c.client.id, bytes.len())?;
    let by = c.consume(&g)?;
    ok(c.app.v1_inbox_run(&by, &c.client.id, &w, &b.name, &bytes)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NeedBody {
    entry_kind: String,
    /// SHA-256 hex of `title\ntldr\nwhy` as the phone shows them (S1).
    entry_hash: String,
    #[serde(default)]
    until: Option<u64>,
    #[serde(default)]
    step: Option<u64>,
    #[serde(default)]
    text: String,
    #[serde(default)]
    answers: Option<Box<serde_json::value::RawValue>>,
}

const NEED_ACTIONS: [&str; 9] = ["pin", "unpin", "step", "stuck", "snooze", "unsnooze", "done", "dismiss", "answer"];

/// Any Needs you action, alert entries included (S4, S6), as the user.
fn need_action(c: &ICtx, action: &str) -> R1 {
    if !NEED_ACTIONS.contains(&action) {
        return Err(err(404, "not_found", "no such Needs you action"));
    }
    let w = c.ws(Scope::Decide, true)?;
    let b: NeedBody = c.body_as()?;
    let raw = b.answers.as_ref().map(|r| r.get()).unwrap_or("");
    if action == "answer" && raw.is_empty() {
        return Err(err(400, "bad_request", "answer needs answers"));
    }
    let params = intents::need_params(action, b.until, b.step, &b.text, raw);
    let id = c.p("id");
    let g = c.verify(Some(&w.id), intents::need_parts(id, &b.entry_kind, &b.entry_hash, action, &params))?;
    c.app.v1_need_intent_check(&w, id, &b.entry_kind, &b.entry_hash, action, b.until, b.step)?;
    let by = c.consume(&g)?;
    let answers: Value = if raw.is_empty() { Value::Null } else { serde_json::from_str(raw).unwrap_or(Value::Null) };
    ok(c.app.v1_need_intent_run(&by, &w, id, action, b.until, b.step, &b.text, answers)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ResolveBody {
    resolved: bool,
    #[serde(default)]
    note: String,
}

fn resolve(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let b: ResolveBody = c.body_as()?;
    let t = c.p("t");
    let key = super::v1_routes::thread_key_in(c.app, &w, t)?;
    if key == w.id {
        return Err(err(409, "bad_request", "the orchestrator can't be resolved"));
    }
    let g = c.verify(Some(&w.id), intents::resolve_parts(t, b.resolved, &b.note))?;
    let _by = c.consume(&g)?;
    c.app.set_resolved(&key, b.resolved, &b.note, "you").map_err(|e| err(409, "bad_request", e))?;
    ok(json!({"ok": true, "thread": t, "resolved": b.resolved}))
}

/// A "you" message: exactly the window's behaviour, so it runs in a paused workspace.
fn chat(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let b: super::v1_writes::SendBody = c.body_as()?;
    let t = c.p("t");
    let key = super::v1_routes::thread_key_in(c.app, &w, t)?;
    let attach = super::v1_writes::checked_attachments(c.app, &w, &b.attachments)?;
    // Each file is read and hashed once for the signed string, then checked again just
    // before the nonce is used (step 11): a file swapped after signing gives stale_view.
    let hashes = attachment_hashes(&attach)?;
    let g = c.verify(Some(&w.id), intents::chat_parts(t, &b.turn_id, &b.text, &hashes, b.queue))?;
    if attachment_hashes(&attach)? != hashes {
        return Err(err(409, "stale_view", "an attached file changed after it was signed: sign again"));
    }
    let _by = c.consume(&g)?;
    ok(c.app.v1_send_you(c.client, &w, &key, &b.text, &b.turn_id, attach, b.queue)?)
}

/// The SHA-256 of each attached file's bytes, as the phone signs them.
fn attachment_hashes(paths: &[String]) -> Result<Vec<String>, Err1> {
    paths.iter().map(|p| std::fs::read(p).map(|x| crate::phone::sha256_hex_bytes(&x)).map_err(|_| err(404, "no_attachment", format!("{p} can't be read")))).collect()
}

/// A signed pause (`by: "user"`; stop is enough, and it's never refused for the switch:
/// stopping is always allowed) or a signed resume (decide, and the switch).
fn control(c: &ICtx) -> R1 {
    let b: super::v1_writes::PauseBody = c.body_as()?;
    let target = c.p("target");
    if !["outbound", "workspace"].contains(&target) {
        return Err(err(404, "not_found", "target must be outbound or workspace"));
    }
    let action = if b.paused { "pause" } else { "unpause" };
    let w = if b.paused { c.ws(Scope::Stop, false)? } else { c.ws(Scope::Decide, true)? };
    let g = c.verify(Some(&w.id), intents::control_parts(action, target))?;
    let by = c.consume(&g)?;
    ok(c.app.v1_control(&by, &w, action, target)?)
}

/// A signed kill switch: `ws` in the string is `*` for `scope: "all"`, else empty (the
/// client's granted business workspaces).
fn kill_on(c: &ICtx) -> R1 {
    let all = c.body_as::<super::v1_writes::KillBody>()?.all()?;
    let g = c.verify(Some(if all { "*" } else { "" }), intents::control_parts("kill_on", "outbound"))?;
    let by = c.consume(&g)?;
    ok(c.app.v1_kill_switch(&by, c.client, all)?)
}

/// A phone's client revoking itself (N5): no workspace, no scope, no switch.
fn revoke(c: &ICtx) -> R1 {
    if !c.body.is_empty() {
        return Err(err(400, "bad_request", "this route takes no body"));
    }
    let g = c.verify(None, vec![])?;
    let by = c.consume(&g)?;
    c.app.client_revoke(&c.client.id, &by).map_err(|e| err(409, "bad_request", e))?;
    Ok(Reply::Json(StatusCode::OK, json!({"ok": true, "revoked": c.client.id})))
}
