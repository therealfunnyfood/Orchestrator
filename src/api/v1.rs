//! The `/api/v1` router (docs/api-design.md §1.5, §2, §3).
//!
//! It sits outside web.rs's token guard: v1 never accepts `X-Orch-Token`, `?t=` or an MCP
//! secret. Every request is checked here, in one place, before any route runs: the Host
//! header, no `Origin`, then request auth (`Orch-Sig`, api/auth.rs) over the raw request
//! target and body. Each route then checks its grant and calls the app with
//! `By::Client(proof)`.

use super::auth::{Authed, Class};
use super::routes::{body_cap, Auth, Route, Scope, ROUTES};
use super::By;
use crate::app::App;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

type Shared = Arc<App>;

pub fn router() -> Router<Shared> {
    Router::new().route("/api/v1", any(handle)).route("/api/v1/", any(handle)).route("/api/v1/{*rest}", any(handle))
}

/// A v1 error (§2): `{error, message, status, request_id}`.
pub struct Err1 {
    pub status: u16,
    pub code: &'static str,
    pub message: String,
    pub retry_after: Option<u64>,
    /// Not an error: the stored first reply to an intent retried with the same nonce and
    /// body (S12), sent again as it was.
    pub replay: Option<(u16, Vec<u8>)>,
}

pub fn err(status: u16, code: &'static str, message: impl Into<String>) -> Err1 {
    Err1 { status, code, message: message.into(), retry_after: None, replay: None }
}

impl From<crate::phone::Refusal> for Err1 {
    fn from(r: crate::phone::Refusal) -> Self {
        err(r.0, r.1, r.2)
    }
}

pub(super) fn err_response(e: Err1, rid: &str) -> Response {
    if let Some((status, b)) = e.replay {
        return (StatusCode::from_u16(status).unwrap_or(StatusCode::OK), [(header::CONTENT_TYPE, "application/json")], b).into_response();
    }
    let mut r = (StatusCode::from_u16(e.status).unwrap_or(StatusCode::BAD_REQUEST), Json(json!({"error": e.code, "message": e.message, "status": e.status, "request_id": rid}))).into_response();
    if let Some(w) = e.retry_after {
        r.headers_mut().insert(header::RETRY_AFTER, w.into());
    }
    r
}

/// No v1 JSON body is larger than this (0.7.2b "Response size caps", external review C7: the relay
/// keeps 768 KiB per response). The list routes page under it (`max_bytes`); this is the
/// router's own check behind them.
pub const RESPONSE_CAP: usize = 768 * 1024;
/// The smallest `?max_bytes=` a list route takes.
pub const MAX_BYTES_MIN: usize = 16 * 1024;
/// Room a list page keeps for its envelope (`data`, `next_cursor`, counts) under `max_bytes`.
pub const ENVELOPE_RESERVE: usize = 1024;

/// The router's last check on every v1 JSON body: one over `RESPONSE_CAP` becomes
/// `500 response_too_large` naming the route, plus a log line. A body is never sent cut
/// short (the orchestrator's decision, 2026-11-29).
pub fn cap_check(app: &App, route: &str, bytes: &[u8]) -> Result<(), Err1> {
    if bytes.len() <= RESPONSE_CAP {
        return Ok(());
    }
    crate::config::log_line(&app.paths.data_dir, &format!("v1: the reply to {route} was {} bytes, over the {RESPONSE_CAP}-byte cap; sent 500 response_too_large", bytes.len()));
    Err(err(500, "response_too_large", format!("the reply to {route} is over the {RESPONSE_CAP}-byte response cap: ask for less (max_bytes, limit)")))
}

/// What a route answers: JSON (stored for an idempotent retry of a write), or a ready
/// response (304s, files).
pub enum Reply {
    Json(StatusCode, Value),
    Raw(Response),
}

pub type R1 = Result<Reply, Err1>;

pub fn ok(v: Value) -> R1 {
    Ok(Reply::Json(StatusCode::OK, v))
}

/// Everything a route handler gets.
pub struct Ctx<'a> {
    pub app: &'a Shared,
    pub route: &'static Route,
    pub authed: &'a Authed,
    pub params: HashMap<&'static str, String>,
    pub query: HashMap<String, String>,
    pub body: &'a [u8],
    pub headers: &'a HeaderMap,
}

impl Ctx<'_> {
    /// Who the request is. A `guest`-kind client is its peer proof, never `By::Client` (I15):
    /// auth gives a guest an `Authed` only with one.
    pub fn by(&self) -> By {
        // V1 removes this cfg(test).
        #[cfg(test)]
        if let Some(p) = &self.authed.peer {
            return By::Peer(p.clone());
        }
        By::Client(self.authed.proof.clone())
    }

    pub fn p(&self, k: &str) -> &str {
        self.params.get(k).map(String::as_str).unwrap_or("")
    }

    /// The `{ws}` of the route, which must be in the client's grants and hold `scope`.
    /// A workspace the client can't see answers 404 like one that doesn't exist (§2).
    pub fn ws(&self, scope: Scope) -> Result<crate::app::V1Ws, Err1> {
        let id = self.p("ws");
        let c = &self.authed.client;
        let w = self.app.v1_ws(id).filter(|_| c.sees(id)).ok_or_else(|| err(404, "no_workspace", "no workspace with that id in this client's grants"))?;
        need_in(c, &w, scope)?;
        Ok(w)
    }

    /// `?max_bytes=` on a list route: absent is `RESPONSE_CAP`; outside
    /// `MAX_BYTES_MIN..=RESPONSE_CAP` (or not a number) is 400.
    pub fn max_bytes(&self) -> Result<usize, Err1> {
        match self.query.get("max_bytes") {
            None => Ok(RESPONSE_CAP),
            Some(v) => v.parse::<usize>().ok().filter(|n| (MAX_BYTES_MIN..=RESPONSE_CAP).contains(n))
                .ok_or_else(|| err(400, "bad_request", format!("max_bytes must be a number from {MAX_BYTES_MIN} to {RESPONSE_CAP}"))),
        }
    }

    /// `?cursor=` on a list route that pages by index: the offset of the first entry.
    pub fn cursor(&self) -> Result<usize, Err1> {
        match self.query.get("cursor") {
            None => Ok(0),
            Some(v) => v.parse().map_err(|_| err(400, "bad_cursor", "bad cursor")),
        }
    }

    /// Of `items`, the entries the page holds: each measured as served (after
    /// `taint::mark_with`, which marks it in place the same way the router will, and `v1_scrub`), whole entries while they fit
    /// in `max_bytes` less `ENVELOPE_RESERVE`, and always at least the first one (the
    /// orchestrator's decision 1; each entry is bounded on its own). Taken from the front,
    /// or from the back when `from_back` (a page of the newest messages).
    pub fn fit(&self, items: Vec<Value>, from_back: bool) -> Result<Vec<Value>, Err1> {
        let budget = self.max_bytes()?.saturating_sub(ENVELOPE_RESERVE);
        let mut items = items;
        if from_back {
            items.reverse();
        }
        let mut out = vec![];
        let mut used = 0;
        for mut v in items {
            super::taint::mark_with(&mut v, super::taint::entry_slots(self.route.path));
            let n = self.app.v1_scrub(&v.to_string()).len() + 1;
            if !out.is_empty() && used + n > budget {
                break;
            }
            used += n;
            out.push(v);
        }
        if from_back {
            out.reverse();
        }
        Ok(out)
    }

    /// One page of an index-paged list: from `?cursor=`, at most `limit` entries that `fit`;
    /// `next_cursor` is the offset after it, or null at the end.
    pub fn page(&self, items: Vec<Value>, limit: usize) -> Result<(Vec<Value>, Value), Err1> {
        let from = self.cursor()?;
        let total = items.len();
        let page = self.fit(items.into_iter().skip(from).take(limit).collect(), false)?;
        let end = from + page.len();
        Ok((page, if end < total { json!(end.to_string()) } else { Value::Null }))
    }

    /// A JSON body of type T (`deny_unknown_fields` on every v1 body type, R8).
    pub fn body_as<T: serde::de::DeserializeOwned>(&self) -> Result<T, Err1> {
        serde_json::from_slice(self.body).map_err(|e| err(400, "bad_request", format!("bad body: {e}")))
    }
}

pub fn scope_name(s: Scope) -> &'static str {
    match s {
        Scope::Status => "status",
        Scope::Read => "read",
        Scope::Stop => "stop",
        Scope::Act => "act",
        Scope::Chat => "chat",
        Scope::Decide => "decide",
        Scope::Settings => "settings",
        Scope::Spend => "spend",
    }
}

/// The client holds `scope` in workspace `id` (or for `"*"`), or 403 `missing_scope`.
pub fn need(c: &super::clients::Client, id: &str, scope: Scope) -> Result<(), Err1> {
    if c.has(id, scope_name(scope)) {
        Ok(())
    } else {
        Err(err(403, "missing_scope", format!("this client doesn't hold {} in {id}", scope_name(scope))))
    }
}

/// What a phone needs to chat as the user in a workspace, and where the user sets each
/// (the decisions_off and missing chat refusals say it, so the phone can show it).
fn chat_fixes(name: &str) -> String {
    format!("To use \"{name}\" from your phone, on the PC: Settings → Clients → Edit access, tick chat and decide on the \"{name}\" row (the All workspaces row has no chat); and in \"{name}\", turn on Settings → Phone → Phone decisions.")
}

/// `need` in a workspace the client sees: a missing `chat` names the workspace and both
/// fixes (the code stays `missing_scope`).
pub fn need_in(c: &super::clients::Client, w: &crate::app::V1Ws, scope: Scope) -> Result<(), Err1> {
    need(c, &w.id, scope).map_err(|e| match scope {
        Scope::Chat => err(403, "missing_scope", format!("this client doesn't hold chat in \"{}\". {}", w.name, chat_fixes(&w.name))),
        _ => e,
    })
}

/// 403 `decisions_off` for workspace `name`, with both fixes.
pub fn decisions_off(name: &str) -> Err1 {
    err(403, "decisions_off", format!("phone decisions are off in \"{name}\". {}", chat_fixes(name)))
}

/// Percent-decode a path segment (the signature covers the raw bytes; this is only for
/// looking the thing up).
fn pct_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let Some(v) = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub(super) fn parse_query(q: &str) -> HashMap<String, String> {
    q.split('&').filter(|kv| !kv.is_empty()).map(|kv| {
        let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
        (pct_decode(k), pct_decode(&v.replace('+', " ")))
    }).collect()
}

/// Match a path (under /api/v1) against the table: the route and its parameters.
pub fn match_route(method: &str, path: &str) -> Option<(&'static Route, HashMap<&'static str, String>)> {
    let segs: Vec<&str> = path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    'routes: for r in ROUTES {
        if r.method != method {
            continue;
        }
        let pat: Vec<&'static str> = r.path.trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        if pat.len() != segs.len() {
            continue;
        }
        let mut params = HashMap::new();
        for (p, s) in pat.iter().zip(&segs) {
            if let Some(name) = p.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
                params.insert(name, pct_decode(s));
            } else if *p != pct_decode(s) {
                // Fixed words are compared decoded, so `%61nswer` is `answer` and reaches
                // the `answer` row, never a `{param}` row below it (review-072b2 MED 1).
                continue 'routes;
            }
        }
        return Some((r, params));
    }
    None
}

pub(crate) fn request_id() -> String {
    format!("r_{}", super::clients::random_crockford(16))
}

/// The HTTP listener's entry: `gate_http`, then `dispatch` on the loopback transport.
async fn handle(State(app): State<Shared>, req: Request) -> Response {
    let rid = request_id();
    if let Err(r) = gate_http(&app, &rid, &req) {
        return r;
    }
    dispatch(DispatchCtx { app, rid, transport: super::Transport::Loopback }, req).await
}

/// The loopback listener's own checks (docs/plan-shared-workspaces-v2.md §2.3): the Host
/// header names this port on 127.0.0.1 or localhost, and there is no `Origin`. A carrier
/// (`src/remote/`) has no Host or Origin and never passes through here.
fn gate_http(app: &App, rid: &str, req: &Request) -> Result<(), Response> {
    let port = app.port.load(Ordering::Relaxed);
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return Err((StatusCode::FORBIDDEN, "bad host").into_response());
    }
    // No browser clients (N3): any Origin is refused, before anything else is read.
    if req.headers().contains_key(header::ORIGIN) {
        return Err(err_response(err(403, "origin_refused", "v1 takes no browser requests"), rid));
    }
    Ok(())
}

/// What `dispatch` knows about a request besides the request itself.
pub(crate) struct DispatchCtx {
    pub app: Shared,
    pub rid: String,
    pub transport: super::Transport,
}

/// Everything after the transport's own gate: the special routes, the route lookup, the
/// Orch-Intent branch, request auth and the per-route handler. The one entry for both the
/// loopback listener and a peer carrier (`src/remote/`).
pub(crate) async fn dispatch(ctx: DispatchCtx, req: Request) -> Response {
    if let Err(e) = guest_gate(&ctx.app, &ctx.transport, &req) {
        return err_response(e, &ctx.rid);
    }
    let DispatchCtx { app, rid, transport } = ctx;
    let method = req.method().as_str().to_string();
    let pairing = (method == "GET" || method == "POST") && req.uri().path() == "/api/v1/pairing";
    let preview = if method == "GET" { super::v1_preview::frame_ws(req.uri().path()) } else { None };
    // A peer link never reaches the pairing or preview special routes, whatever the
    // client's kind (§2.3 peer rule); every other row keeps today's v1 rules.
    if (pairing || preview.is_some()) && transport.is_peer() {
        return err_response(err(404, "not_found", "no such v1 route"), &rid);
    }
    // QR pairing's two routes are the only v1 routes without request auth: reached by an
    // exact match of method and raw path (no trailing slash, case as written, nothing
    // decoded), after Host and Origin; any other method or spelling goes through auth
    // below (§1.3.1, review-qr LOW 4).
    if pairing {
        return super::v1_routes::pairing(&app, &rid, req).await;
    }
    // The Mac preview's frames (S8): the window's own frame key, never signed auth or the
    // shared token. Exact path only; any other spelling goes through auth below.
    if let Some(ws) = preview {
        return super::v1_preview::frame(&rid, ws, req.headers());
    }
    // The raw request target exactly as received: path, then ? and the query (S13).
    let target = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| req.uri().path().to_string());
    let path = req.uri().path().strip_prefix("/api/v1").unwrap_or("").to_string();
    let query = parse_query(req.uri().query().unwrap_or(""));
    let headers = req.headers().clone();
    let found = match_route(&method, &path);
    let class = class_of(&method, found.as_ref().map(|(r, _)| *r));
    let auths: Vec<&[u8]> = headers.get_all(header::AUTHORIZATION).iter().map(|v| v.as_bytes()).collect();
    let intents: Vec<&[u8]> = headers.get_all("orch-intent").iter().map(|v| v.as_bytes()).collect();
    let (clients, install) = {
        let st = app.store.lock().unwrap();
        (st.clients.clone(), st.install_id.clone())
    };
    let now = crate::store::now();
    // Phone intents (§1.6): the intent is the request's authentication, so there's no
    // Authorization header with it. An intent-only route never takes request auth.
    if !intents.is_empty() {
        if !auths.is_empty() {
            return err_response(err(401, "bad_auth_header", "send Authorization or Orch-Intent, not both"), &rid);
        }
        let Some((route, params)) = found else {
            return err_response(err(404, "not_found", "no such v1 route"), &rid);
        };
        let kinds = super::routes::kinds(route);
        if kinds.is_empty() {
            return err_response(err(401, "bad_auth_header", "this route takes no intent: sign it with Orch-Sig"), &rid);
        }
        return super::v1_intents::handle(&app, &rid, route, params, &kinds, &clients, &install, &intents, &method, &target, query, &headers, req, now).await;
    }
    if found.as_ref().is_some_and(|(r, _)| matches!(r.auth, Auth::Intent(_))) {
        return err_response(err(401, "intent_required", "this needs a phone-signed intent (Orch-Intent), not request auth"), &rid);
    }
    // Everything that needs no body comes first: an id that can't sign costs no upload.
    // Then the body, capped per route; revoked and stale are told after the signature.
    if let Err(r) = app.v1.guard.precheck(&clients, &auths, class, now) {
        let mut e: Err1 = r.refusal.into();
        e.retry_after = r.retry_after;
        return err_response(e, &rid);
    }
    let cap = found.as_ref().map_or(0, |(r, _)| body_cap(r));
    let body = match axum::body::to_bytes(req.into_body(), cap).await {
        Ok(b) => b,
        Err(_) => return err_response(err(400, "bad_request", if cap == 0 { "this route takes no body".to_string() } else { format!("the body is larger than {cap} bytes") }), &rid),
    };
    let authed = match app.v1.guard.authenticate(&clients, &install, app.v1.started_s, &auths, &method, &target, &body, class, now, &transport) {
        Ok(a) => a,
        Err(r) => {
            if let Some(id) = &r.now_suspect {
                app.client_suspect(id);
            }
            let mut e: Err1 = r.refusal.into();
            e.retry_after = r.retry_after;
            return err_response(e, &rid);
        }
    };
    app.client_used(&authed.client.id);
    if let Some((status, b)) = &authed.replay {
        return (StatusCode::from_u16(*status).unwrap_or(StatusCode::OK), [(header::CONTENT_TYPE, "application/json")], b.clone()).into_response();
    }
    let Some((route, params)) = found else {
        let allowed = ROUTES.iter().any(|r| match_route(r.method, &path).is_some());
        return err_response(if allowed { err(405, "bad_request", "method not allowed on this route") } else { err(404, "not_found", "no such v1 route") }, &rid);
    };
    // "Chat by intent only" (C1.5): neither an agent holding the client's read_key nor a
    // compromised relay can chat as it.
    if authed.client.chat_intent_only && super::routes::chat_needs_intent(route) {
        return err_response(err(401, "intent_required", "this client chats by phone-signed intent only (turn that off in the window: Settings → Clients)"), &rid);
    }
    let ctx = Ctx { app: &app, route, authed: &authed, params, query, body: &body, headers: &headers };
    let res = dispatch_route(route, &ctx).await;
    match res {
        Ok(Reply::Json(status, mut v)) => {
            super::taint::mark_with(&mut v, super::taint::message_slots(route.path));
            // Redaction on read (§3.9): a secret added after the text was stored is hidden.
            let bytes = app.v1_scrub(&v.to_string()).into_bytes();
            // Checked before it's stored: an oversized reply is never kept as a nonce reply.
            if let Err(e) = cap_check(&app, &format!("{} {}", route.method, route.path), &bytes) {
                return err_response(e, &rid);
            }
            if let Some(k) = &authed.nonce_key {
                app.v1.guard.store_reply(k, status.as_u16(), bytes.clone());
            }
            (status, [(header::CONTENT_TYPE, "application/json")], Bytes::from(bytes)).into_response()
        }
        Ok(Reply::Raw(r)) => r,
        Err(e) => {
            let r = err_response(e, &rid);
            r
        }
    }
}

/// A request's rate-limit class: a stop row's, else a read's for GET/HEAD, else a write's.
fn class_of(method: &str, route: Option<&Route>) -> Class {
    match route {
        Some(r) if r.scope == Scope::Stop => Class::Stop,
        _ if method == "GET" || method == "HEAD" => Class::Read,
        _ => Class::Write,
    }
}

/// The guest gate (docs/plan-shared-workspaces-v2.md §2.3, I4, I15): `dispatch`'s first
/// check, before the special routes and the Orch-Intent branch, so every request passes it in
/// either auth form. It reads only the client ids the headers claim (auth proper comes later):
/// - on a peer link, a claimed client that isn't the client of the member pinned to the
///   carrier's node: 401;
/// - a claimed `guest`-kind client: without a peer link, the one `bad_signature` (a guest is
///   valid only over its member's carrier); with an intent, 401 `guest_intent` (a guest never
///   sends intents, §1.6); otherwise the row's GUEST column decides, and a row that isn't
///   open (every row, until a sharing slice opens one) is 404, like no row at all.
///
/// The client's kind decides, never the transport; any other kind keeps today's v1 rules.
fn guest_gate(app: &App, transport: &super::Transport, req: &Request) -> Result<(), Err1> {
    let headers = req.headers();
    let auths: Vec<&[u8]> = headers.get_all(header::AUTHORIZATION).iter().map(|v| v.as_bytes()).collect();
    let intents: Vec<&[u8]> = headers.get_all("orch-intent").iter().map(|v| v.as_bytes()).collect();
    let mut claimed: Vec<String> = Vec::new();
    if let Ok(h) = super::auth::parse_orch_sig(&auths) {
        claimed.push(h.client);
    }
    if let Ok(h) = super::intents::parse_orch_intent(&intents) {
        claimed.push(h.client);
    }
    match transport {
        super::Transport::Loopback => {}
        // V1 removes this cfg(test).
        #[cfg(test)]
        super::Transport::Peer(ctx) => {
            if claimed.iter().any(|c| !super::auth::ct_eq(c.as_bytes(), ctx.client_id.as_bytes())) {
                return Err(err(401, "bad_signature", super::auth::SIG_REFUSED));
            }
        }
    }
    let guest = {
        let st = app.store.lock().unwrap();
        claimed.iter().any(|id| st.clients.iter().any(|c| super::auth::ct_eq(c.id.as_bytes(), id.as_bytes()) && c.kind == super::clients::GUEST_KIND))
    };
    if !guest {
        return Ok(());
    }
    let path = req.uri().path().strip_prefix("/api/v1").unwrap_or("");
    let found = match_route(req.method().as_str(), path);
    if !transport.is_peer() {
        // Charged like any refused id, at this request's own class.
        let class = class_of(req.method().as_str(), found.as_ref().map(|(r, _)| *r));
        let r = app.v1.guard.refuse_sig(class, crate::store::now(), None);
        let mut e: Err1 = r.refusal.into();
        e.retry_after = r.retry_after;
        return Err(e);
    }
    if !intents.is_empty() {
        return Err(err(401, "guest_intent", "a guest can't send intents: sign the request with Orch-Sig"));
    }
    match found.and_then(|(r, _)| r.guest) {
        None => Err(err(404, "not_found", "no such v1 route")),
        Some(rule) => match rule {},
    }
}

async fn dispatch_route(r: &Route, c: &Ctx<'_>) -> R1 {
    match (r.method, r.path) {
        ("GET", "/") => meta(c),
        ("GET", "/me") => ok(c.authed.client.public_json()),
        ("DELETE", "/clients/me") => revoke_me(c),
        _ => super::v1_routes::dispatch(r, c).await,
    }
}

/// `GET /api/v1`: `install_id` lets the companion refuse a server other than the one it
/// paired with (0.7.2b, external review C9; a stale or wrong instance, not an attacker).
fn meta(c: &Ctx) -> R1 {
    let install_id = c.app.store.lock().unwrap().install_id.clone();
    ok(json!({
        "v": 1, "version": env!("CARGO_PKG_VERSION"), "server_time": crate::store::now() as i64, "install_id": install_id,
        "client": c.authed.client.id, "grants": c.authed.client.grants,
    }))
}

/// `DELETE /clients/me` (§3.1): a client with no sign_key may revoke itself; one with a
/// phone's sign_key needs an intent (0.7.2) or the window (N5).
fn revoke_me(c: &Ctx) -> R1 {
    if c.authed.client.sign_key.is_some() {
        return Err(err(401, "intent_required", "this client has a phone key: revoke it in the window (or with a signed revoke intent)"));
    }
    c.app.client_revoke(&c.authed.client.id, &c.by()).map_err(|e| err(409, "bad_request", e))?;
    ok(json!({"ok": true, "revoked": c.authed.client.id}))
}
