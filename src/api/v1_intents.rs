//! The v1 intent routes (docs/api-design.md §1.6, 0.7.2): decisions, revisions, manual Done,
//! inbox, alert Needs you actions, resolve, "you" chat, signed pauses and resumes, and a
//! phone's self-revoke.
//!
//! The check order is §1.6's: the header, a known live client with a sign_key, the kind
//! this route takes, the ts window and the start rule (before the body is read); then the
//! grant and the decisions switch; the signature over the string rebuilt from the body's
//! typed fields; the nonce unseen; the rate limit; the current hashes (409 `stale_view`); and
//! only then is the nonce used up and the action run with the user's own `By`.

use super::auth::{ct_eq, Chat, ClientProof, IntentGrant};
use crate::app::stale_view as stale;
use super::clients::Client;
use super::intents::{self, IntentHeader};
use super::routes::{body_cap, Route, Scope};
use super::v1::{decisions_off, err, err_response, need, need_in, ok, Err1, Reply, R1};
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
    /// The kinds this route takes (one, or two for the listed exceptions: §1.6).
    kinds: &'a [&'static str],
    /// The kind the route picked from its body or stored entry (the two-kind routes):
    /// the label the server signs under, never the header's choice.
    picked: std::cell::Cell<Option<&'static str>>,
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
        need_in(self.client, &w, scope)?;
        if switch && !self.app.phone_decide_on(&w.path) {
            return Err(decisions_off(&w.name));
        }
        Ok(w)
    }

    /// `ws` with the scopes "you" chat needs: chat and decide, and the decisions switch.
    pub fn ws_chat(&self) -> Result<V1Ws, Err1> {
        let w = self.ws(Scope::Decide, true)?;
        need_in(self.client, &w, Scope::Chat)?;
        Ok(w)
    }

    /// The one refusal told before the signature (`Guard::refuse_sig`): an unknown id gets
    /// the same bytes, so it says nothing about the client or the stored entry.
    fn refused_sig(&self) -> Err1 {
        let r = self.app.v1.guard.refuse_sig(super::auth::Class::Intent, self.now, None);
        let mut e: Err1 = r.refusal.into();
        e.retry_after = r.retry_after;
        e
    }

    /// On a two-kind route: the kind the body or the stored entry requires. The header
    /// must name exactly it, or the reply is `401 bad_signature` and nothing happens.
    pub fn pick(&self, kind: &'static str) -> Result<(), Err1> {
        if self.h.kind != kind {
            return Err(self.refused_sig());
        }
        self.picked.set(Some(kind));
        Ok(())
    }

    /// The label the string is rebuilt under: the route's one kind, or the picked one. A
    /// two-kind route that didn't pick refuses (fail closed).
    fn kind(&self) -> Result<&'static str, Err1> {
        match (self.picked.get(), self.kinds) {
            (Some(k), _) => Ok(k),
            (None, [k]) => Ok(k),
            _ => Err(self.refused_sig()),
        }
    }

    /// Steps 8–10 over the string rebuilt from `parts` (`ws` None for revoke and kill_all).
    pub fn verify(&self, ws: Option<&str>, parts: Vec<String>) -> Result<IntentGrant, Err1> {
        // The grant records the header's kind and picks the proof's type from it: it must be
        // the label the string is rebuilt under (precheck and `pick` make it so).
        if self.kind()? != self.h.kind {
            return Err(self.refused_sig());
        }
        let msg = intents::intent_string(self.kind()?, self.install, &self.client.id, ws, &parts, &self.h.ts, &self.h.nonce);
        match self.app.v1.guard.intent_verify(self.client, self.h, &msg, &self.what, self.app.v1.started_s, self.now) {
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

    /// `consume` for a `chat` or `chat_op` intent: a "you" chat proof, never a `By`.
    pub fn consume_chat(&self, g: &IntentGrant) -> Result<ClientProof<Chat>, Err1> {
        let proof = self.app.v1.guard.intent_consume_chat(g, self.now).map_err(|r| Err1::from(r.refusal))?;
        *self.used.lock().unwrap() = Some(g.key.clone());
        Ok(proof)
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn handle(app: &Arc<App>, rid: &str, route: &'static Route, params: HashMap<&'static str, String>, kinds: &[&'static str], clients: &[Client], install: &str, values: &[&[u8]], method: &str, target: &str, _query: HashMap<String, String>, _headers: &HeaderMap, req: Request, now: f64) -> Response {
    let (c, h) = match app.v1.guard.intent_precheck(clients, values, kinds, now) {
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
    let job = Job { app: app.clone(), client: c.clone(), h, kinds: kinds.to_vec(), install: install.to_string(), params, body, what, now };
    // A route the dispatch table marks blocking (a pipeline decision hashes the stage's
    // files, under its lock) never runs on an async worker: a blocking thread, from owned values.
    let (res, used) = if handler(route).is_some_and(|(_, run)| run == Run::Blocking) {
        match tokio::task::spawn_blocking(move || job.run(route)).await {
            Ok(x) => x,
            Err(_) => (Err(err(500, "internal", "the decision didn't finish: look at the stage again")), None),
        }
    } else {
        job.run(route)
    };
    if used.is_some() || res.is_ok() {
        app.client_used(&c.id);
    }
    match res {
        Ok(Reply::Json(status, mut v)) => {
            super::taint::mark(&mut v);
            let bytes = app.v1_scrub(&v.to_string()).into_bytes();
            if let Err(e) = super::v1::cap_check(app, &format!("{} {}", route.method, route.path), &bytes) {
                return err_response(e, rid);
            }
            if let Some(k) = used.as_ref() {
                app.v1.guard.store_reply(k, status.as_u16(), bytes.clone());
            }
            (status, [(header::CONTENT_TYPE, "application/json")], Bytes::from(bytes)).into_response()
        }
        Ok(Reply::Raw(r)) => r,
        Err(e) => err_response(e, rid),
    }
}

/// One intent's owned inputs, so it can run on a blocking thread (`handle`).
struct Job {
    app: Arc<App>,
    client: Client,
    h: IntentHeader,
    kinds: Vec<&'static str>,
    install: String,
    params: HashMap<&'static str, String>,
    body: Bytes,
    what: String,
    now: f64,
}

impl Job {
    /// Build the route's `ICtx` and run it: the reply, and the nonce key if it was used.
    fn run(self, route: &Route) -> (R1, Option<(String, String)>) {
        let ctx = ICtx { app: &self.app, client: &self.client, h: &self.h, kinds: &self.kinds, picked: std::cell::Cell::new(None), install: &self.install, params: self.params, body: &self.body, what: self.what, now: self.now, used: Mutex::new(None) };
        let res = match handler(route) {
            Some((f, _)) => f(&ctx),
            None => Err(err(404, "not_found", format!("{} {} takes no intent", route.method, route.path))),
        };
        (res, ctx.used.into_inner().unwrap_or_else(|e| e.into_inner()))
    }
}

/// An intent route's handler.
pub(super) type Handler = fn(&ICtx) -> R1;

/// Where a route's handler runs: every row of `handler` says which.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Run {
    /// On the async worker that read the body.
    Inline,
    /// On a blocking thread (it hashes files: the 0.8.0 pipeline decisions).
    Blocking,
}

/// The route's handler and where it runs; None: the route takes no intent.
pub(super) fn handler(r: &Route) -> Option<(Handler, Run)> {
    use Run::{Blocking, Inline};
    let row: (Handler, Run) = match (r.method, r.path) {
        ("POST", "/workspaces/{ws}/queue/{item}/decision") => (decide, Inline),
        ("POST", "/workspaces/{ws}/queue/decisions") => (batch, Inline),
        ("POST", "/workspaces/{ws}/queue/{item}/revisions") => (revise, Inline),
        ("POST", "/workspaces/{ws}/queue/{item}/done") => (done, Inline),
        ("POST", "/workspaces/{ws}/inbox") => (inbox, Inline),
        ("POST", "/workspaces/{ws}/needs/{id}/answer") => (need_answer, Inline),
        ("POST", "/workspaces/{ws}/needs/{id}/{action}") => (need_action_row, Inline),
        ("POST", "/workspaces/{ws}/threads/{t}/resolve") => (resolve, Inline),
        ("POST", "/workspaces/{ws}/threads/{t}/messages") => (chat, Inline),
        ("PUT", "/workspaces/{ws}/pauses/{target}") => (control, Inline),
        ("PUT", "/kill-switch") => (kill_switch, Inline),
        // 0.7.2b
        ("POST", "/workspaces/{ws}/questions/{id}/permission") => (permission, Inline),
        ("POST", "/workspaces/{ws}/questions/{id}/answer") => (op_answer, Inline),
        ("PATCH", "/workspaces/{ws}/threads/{t}/messages/{mid}") => (op_edit, Inline),
        ("POST", "/workspaces/{ws}/threads") => (op_thread_create, Inline),
        ("POST", "/workspaces/{ws}/threads/{t}/handoff") => (op_handoff, Inline),
        ("DELETE", "/clients/me") => (revoke, Inline),
        // 0.7.3
        ("PUT", "/settings/{op}") => (|c: &ICtx| super::v1_settings::change(c, true), Inline),
        ("PUT", "/workspaces/{ws}/settings/{op}") => (|c: &ICtx| super::v1_settings::change(c, false), Inline),
        ("POST", "/workspaces/{ws}/setting-requests/{id}/answer") => (super::v1_settings::answer, Inline),
        // 0.8.0
        ("POST", "/workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/decision") => (super::v1_pipeline_intents::decide, Blocking),
        ("POST", "/workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/pick") => (super::v1_pipeline_intents::pick, Blocking),
        _ => return None,
    };
    Some(row)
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

/// The `{action}` row: every action but `answer`, which only the `answer` row takes (it
/// checks whether the entry is an alert, and the chat scope for any other entry). However
/// the path spells it, an answer never arrives here (review-072b2 MED 1).
fn need_action_row(c: &ICtx) -> R1 {
    let action = c.p("action");
    if action == "answer" {
        return Err(err(404, "not_found", "answers go to POST …/needs/{id}/answer"));
    }
    need_action(c, action)
}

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
    let w = c.ws_chat()?;
    let b: super::v1_writes::SendBody = c.body_as()?;
    let t = c.p("t");
    let key = super::v1_routes::thread_key_in(c.app, &w, t)?;
    let attach = super::v1_writes::checked_attachments(c.app, &c.client.id, &w, &b.attachments)?;
    // The signed string covers each file's bytes as read now. An agent can still change a
    // file after this (it runs as the same user): a documented limit (§1.8).
    let hashes = attachment_hashes(&attach)?;
    let g = c.verify(Some(&w.id), intents::chat_parts(t, &b.turn_id, &b.text, &hashes, b.queue))?;
    let you = c.consume_chat(&g)?;
    ok(c.app.v1_send_you(&you, c.client, &w, &key, &b.text, &b.turn_id, attach, b.queue)?)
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

/// `PUT /kill-switch`: the body picks the kind (0.7.2b). `{on:true}` is `control`
/// (`kill_on`; `ws` in the string is `*` for `scope: "all"`, else empty: the client's
/// granted business workspaces); `{on:false}` is `kill_all`.
fn kill_switch(c: &ICtx) -> R1 {
    let b: super::v1_writes::KillBody = c.body_as()?;
    if !b.on {
        return kill_all(c, b);
    }
    c.pick("control")?;
    if b.resumes_hash.is_some() {
        return Err(err(400, "bad_request", "resumes_hash goes with on: false only"));
    }
    let all = b.all()?;
    let g = c.verify(Some(if all { "*" } else { "" }), intents::control_parts("kill_on", "outbound"))?;
    let by = c.consume(&g)?;
    ok(c.app.v1_kill_switch(&by, c.client, all)?)
}

/// The app-wide kill switch off: decide on `"*"`, signed over the set of workspaces that
/// would resume (no `ws` field). Per-workspace pauses stay.
fn kill_all(c: &ICtx, b: super::v1_writes::KillBody) -> R1 {
    c.pick("kill_all")?;
    if b.scope.is_some() {
        return Err(err(400, "bad_request", "the kill switch off is app-wide: send no scope"));
    }
    need(c.client, "*", Scope::Decide)?;
    let hash = b.resumes_hash.ok_or_else(|| err(400, "bad_request", "on: false needs resumes_hash (the hash of the workspaces that would resume, as GET /kill-switch lists them)"))?;
    let g = c.verify(None, intents::kill_all_hashed(&hash))?;
    c.app.v1_kill_all_check(&hash)?;
    let by = c.consume(&g)?;
    ok(c.app.v1_kill_all_run(&by, &hash)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PermissionBody {
    choice: String,
    #[serde(default)]
    reason: String,
    /// SHA-256 hex of the input preview the phone showed.
    input_hash: String,
}

/// Allow (once) or deny a tool permission prompt. "Always allow" stays the window's.
fn permission(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let b: PermissionBody = c.body_as()?;
    if b.choice != "allow" && b.choice != "deny" {
        return Err(err(400, "bad_request", "choice is allow or deny (Always allow is set in the window only)"));
    }
    let id = c.p("id");
    let v = c.app.v1_permission_view(&w, id)?;
    let g = c.verify(Some(&w.id), intents::permission_parts(id, &v.thread, &v.tool, &b.input_hash, &b.choice, &b.reason))?;
    c.app.v1_permission_check(&v, &b.choice, &b.input_hash)?;
    let by = c.consume(&g)?;
    ok(c.app.v1_permission_run(&by, &w, id, &v, &b.choice, &b.reason)?)
}

/// `POST …/needs/{id}/answer`: the stored entry picks the kind (§1.6 exception). An alert
/// needs `need` (0.7.2); any other entry `chat_op` op `need_answer`.
fn need_answer(c: &ICtx) -> R1 {
    let w = c.ws(Scope::Decide, true)?;
    let id = c.p("id");
    if c.app.v1_need_is_alert(&w, id)? {
        c.pick("need")?;
        return need_action(c, "answer");
    }
    c.pick("chat_op")?;
    let w = c.ws_chat()?;
    let b: OpAnswerBody = c.body_as()?;
    let g = c.verify(Some(&w.id), intents::chat_op_parts("need_answer", "", id, &b.subject, b.answers.get()))?;
    if !ct_eq(c.app.v1_need_answer_subject(&w, id)?.as_bytes(), b.subject.as_bytes()) {
        return Err(stale("the entry"));
    }
    let you = c.consume_chat(&g)?;
    ok(c.app.v1_answer_you(&you, &w, id, answers_value(&b)?)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpAnswerBody {
    /// Signed exactly as sent.
    answers: Box<serde_json::value::RawValue>,
    /// What the user saw: `question_hash` (answer) or the entry text hash (need_answer).
    subject: String,
}

fn answers_value(b: &OpAnswerBody) -> Result<Value, Err1> {
    serde_json::from_str(b.answers.get()).map_err(|e| err(400, "bad_request", format!("bad answers: {e}")))
}

/// An ordinary agent question, answered as "you" (`chat_op` `answer`).
fn op_answer(c: &ICtx) -> R1 {
    let w = c.ws_chat()?;
    let b: OpAnswerBody = c.body_as()?;
    let id = c.p("id");
    let g = c.verify(Some(&w.id), intents::chat_op_parts("answer", "", id, &b.subject, b.answers.get()))?;
    if !ct_eq(c.app.v1_question_subject(&w, id)?.as_bytes(), b.subject.as_bytes()) {
        return Err(stale("the question"));
    }
    let you = c.consume_chat(&g)?;
    ok(c.app.v1_answer_you(&you, &w, id, answers_value(&b)?)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpEditBody {
    text: String,
    /// The thread's `thread_epoch` the phone saw.
    subject: String,
}

/// Edit this client's own last "you" message (`chat_op` `edit`). An epoch that isn't the
/// thread's now gives `epoch_changed`, even when the `mid` exists again.
fn op_edit(c: &ICtx) -> R1 {
    let w = c.ws_chat()?;
    let b: OpEditBody = c.body_as()?;
    let t = c.p("t");
    let key = super::v1_routes::thread_key_in(c.app, &w, t)?;
    let mid = c.p("mid");
    let g = c.verify(Some(&w.id), intents::chat_op_parts("edit", t, mid, &b.subject, &b.text))?;
    let epoch = c.app.v1_epoch(&key);
    if !ct_eq(epoch.as_bytes(), b.subject.as_bytes()) {
        return Err(err(409, "epoch_changed", format!("this thread was reset or recreated (epoch {epoch}): reload it and sign again")));
    }
    let mid: u64 = mid.parse().map_err(|_| err(404, "no_item", "mid is a number"))?;
    let you = c.consume_chat(&g)?;
    let mut out = c.app.v1_edit_you(&you, c.client, &key, mid, &b.text)?;
    out["via"] = json!(you.via());
    ok(out)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpThreadBody {
    name: String,
    #[serde(default)]
    task: String,
    #[serde(default)]
    backend: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    effort: String,
}

/// A new thread, its task sent as "you" (`chat_op` `thread_create`; `thread` is empty).
fn op_thread_create(c: &ICtx) -> R1 {
    let w = c.ws_chat()?;
    let b: OpThreadBody = c.body_as()?;
    let reference = intents::thread_create_ref(&b.name, &b.backend, &b.model, &b.effort);
    let g = c.verify(Some(&w.id), intents::chat_op_parts("thread_create", "", &reference, "", &b.task))?;
    // Model choice (GET …/models) comes later in 0.7.2b; until then only the defaults.
    if !(b.backend.is_empty() && b.model.is_empty() && b.effort.is_empty()) {
        return Err(err(400, "bad_request", "backend, model and effort aren't taken yet: leave them empty for the defaults"));
    }
    let you = c.consume_chat(&g)?;
    let name = b.name.trim().to_string();
    let row = c.app.create_thread(&w.path, &name, None, None, None, None).map_err(super::v1_writes::thread_create_err)?;
    let mut out = json!({"thread": super::v1_routes::served_row(json!(row)), "via": you.via()});
    let task = b.task.trim();
    if !task.is_empty() {
        let tid = format!("t-{}", super::clients::random_crockford(16));
        out["send"] = c.app.v1_send_you(&you, c.client, &w, &name, task, &tid, vec![], false)?;
    }
    Ok(Reply::Json(StatusCode::CREATED, out))
}

/// The window's handoff, as "you" (`chat_op` `handoff`): it runs in a paused workspace.
fn op_handoff(c: &ICtx) -> R1 {
    let w = c.ws_chat()?;
    super::v1_writes::empty_body(c.body)?;
    let t = c.p("t");
    let key = super::v1_routes::thread_key_in(c.app, &w, t)?;
    let g = c.verify(Some(&w.id), intents::chat_op_parts("handoff", t, "", "", ""))?;
    let you = c.consume_chat(&g)?;
    let mut out = c.app.v1_handoff(&w, &key, Some(&you))?;
    out["via"] = json!(you.via());
    ok(out)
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
