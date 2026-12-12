//! Local HTTP server behind the window: UI, JSON API, live websocket, and the
//! orchestrator's MCP endpoint.
//!
//! Threads can run with permissions bypassed, so this server is effectively remote
//! code execution for anyone who can call it. It listens on 127.0.0.1 only,
//! checks the Host header (DNS rebinding) and requires a random per-launch
//! token on every call (other websites can't read it, so they can't forge
//! requests).

use crate::app::{App, ORCHESTRATOR};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Query, Request, State};
use axum::http::{header, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;

const INDEX: &str = include_str!("../ui/index.html");
const CSS: &str = include_str!("../ui/app.css");
const JS: &str = include_str!("../ui/app.js");
const PIPE_DECIDE_JS: &str = include_str!("../ui/pipe_decide.js");
const PIPE_ITEMS_JS: &str = include_str!("../ui/pipe_items.js");
const PIPE_CAST_JS: &str = include_str!("../ui/pipe_cast.js");
const PIPE_REVIEW_JS: &str = include_str!("../ui/pipe_review.js");
const PIPE_COMPARE_JS: &str = include_str!("../ui/pipe_compare.js");
const PIPE_BOARD_JS: &str = include_str!("../ui/pipe_board.js");
const PIPE_STATUS_JS: &str = include_str!("../ui/pipe_status.js");
const PIPE_SHEET_JS: &str = include_str!("../ui/pipe_sheet.js");
const PIPE_CHECK_JS: &str = include_str!("../ui/pipe_check.js");
const BRAIN_JS: &str = include_str!("../ui/brain.js");
const PIPE_WATCH_JS: &str = include_str!("../ui/pipe_watch.js");
const PIPE_EXPORT_JS: &str = include_str!("../ui/pipe_export.js");
const PIPE_START_JS: &str = include_str!("../ui/pipe_start.js");
const PIPE_TRAIL_JS: &str = include_str!("../ui/pipe_trail.js");
const PIPE_PHONE_JS: &str = include_str!("../ui/pipe_phone.js");

type Shared = Arc<App>;

struct ApiError(String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Json(json!({"error": self.0}))).into_response()
    }
}

impl From<String> for ApiError {
    fn from(s: String) -> Self {
        ApiError(s)
    }
}

type ApiResult = Result<Json<Value>, ApiError>;

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

async fn guard(State(app): State<Shared>, req: Request, next: Next) -> Response {
    let port = app.port.load(Ordering::Relaxed);
    let host = req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).unwrap_or("");
    if host != format!("127.0.0.1:{port}") && host != format!("localhost:{port}") {
        return (StatusCode::FORBIDDEN, "bad host").into_response();
    }
    if !req.uri().path().starts_with("/static/") {
        let from_header = req.headers().get("x-orch-token").and_then(|h| h.to_str().ok()).map(str::to_string);
        let from_query = req.uri().query().and_then(|q| {
            q.split('&').find_map(|kv| kv.strip_prefix("t=").map(str::to_string))
        });
        let given = from_header.or(from_query).unwrap_or_default();
        if given.len() != app.token.len() || !constant_eq(given.as_bytes(), app.token.as_bytes()) {
            return (StatusCode::FORBIDDEN, "bad token").into_response();
        }
    }
    next.run(req).await
}

/// No other site may frame the app's pages or API answers (clickjacking). Same origin stays
/// allowed: the side panel frames `/?view=`, and PDFs show `/file` in an iframe. Not a full
/// page CSP (a separate task); a route's own CSP header is kept and both apply.
async fn frame_headers(mut res: Response) -> Response {
    let h = res.headers_mut();
    h.insert(header::X_FRAME_OPTIONS, header::HeaderValue::from_static("SAMEORIGIN"));
    h.append(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static("frame-ancestors 'self'"));
    res
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    crate::api::auth::ct_eq(a, b)
}

pub fn router(app: Shared, desktop: bool) -> Router {
    let index = INDEX.replace("__TOKEN__", &app.token).replace("__DESKTOP__", if desktop { "true" } else { "false" });
    Router::new()
        .route("/", get(move || async move { Html(index) }))
        .route("/static/app.css", get(|| async { ([(header::CONTENT_TYPE, "text/css; charset=utf-8")], CSS) }))
        .route("/static/app.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], JS) }))
        .route("/static/pipe_decide.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_DECIDE_JS) }))
        .route("/static/pipe_items.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_ITEMS_JS) }))
        .route("/static/pipe_cast.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_CAST_JS) }))
        .route("/static/pipe_review.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_REVIEW_JS) }))
        .route("/static/pipe_compare.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_COMPARE_JS) }))
        .route("/static/pipe_board.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_BOARD_JS) }))
        .route("/static/pipe_status.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_STATUS_JS) }))
        .route("/static/pipe_sheet.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_SHEET_JS) }))
        .route("/static/pipe_check.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_CHECK_JS) }))
        .route("/static/brain.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], BRAIN_JS) }))
        .route("/static/pipe_watch.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_WATCH_JS) }))
        .route("/static/pipe_export.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_EXPORT_JS) }))
        .route("/static/pipe_start.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_START_JS) }))
        .route("/static/pipe_trail.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_TRAIL_JS) }))
        .route("/static/pipe_phone.js", get(|| async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], PIPE_PHONE_JS) }))
        .route("/ws", get(ws))
        .route("/mcp/{key}", post(mcp).get(|| async { StatusCode::METHOD_NOT_ALLOWED }).delete(|| async { StatusCode::METHOD_NOT_ALLOWED }))
        .route("/file", get(file))
        .route("/api/upload", post(upload))
        .route("/api/open", post(open_path))
        .route("/api/doc", post(read_doc))
        .route("/api/handoff", post(handoff))
        .route("/api/popout", post(popout))
        .route("/api/claude-projects", get(claude_projects))
        .route("/api/past-sessions", get(past_sessions))
        .route("/api/open-url", post(open_url))
        .route("/api/check-update", post(check_update))
        .route("/api/setup/status", get(setup_status))
        .route("/api/setup/install-cli", post(|| async { crate::setup::install_cli().map(|_| Json(json!({"ok": true}))).map_err(ApiError) }))
        .route("/api/setup/login", post(setup_login))
        .route("/api/setup/finish", post(setup_finish))
        .route("/api/efficiency", get(|State(a): State<Shared>| async move { Json(a.efficiency_json(&a.workspace(), 7.0)) }))
        .route("/api/timing", get(|State(a): State<Shared>| async move { Json(a.timing_json(&a.workspace(), 30.0)) }))
        // Content pipelines of the window's workspace (read-only; agents write through the
        // pipeline_update MCP tool). The list has a summary each, errors included.
        .route("/api/pipelines", get(|State(a): State<Shared>| async move {
            let ws = a.workspace();
            let mut v = crate::pipeline::list_json(std::path::Path::new(&ws));
            v["workspace"] = json!(ws);
            Json(v)
        }))
        // The batch review queue (P17): read-only, the window's workspace only. Not under
        // /api/pipelines/ so it can't shadow a pipeline id.
        .route("/api/pipeline-queue", get(pipeline_queue_list))
        .route("/api/pipelines/{id}", get(pipeline_one))
        .route("/api/pipelines/{id}/file", get(pipeline_file))
        .route("/api/pipelines/{id}/take", get(pipeline_take_file))
        .route("/api/tuning", post(tuning))
        .route("/api/show", post(|| async { Json(json!({"shown": crate::show_main()})) }))
        .route("/api/plan-usage/refresh", post(refresh_plan_usage))
        .route("/api/inbox", post(inbox_drop))
        .route("/api/queue/drop", post(queue_drop))
        // Read-only business feed for a paired phone (off unless turned on per workspace).
        .route("/api/money", get(|State(a): State<Shared>| async move { let ws = a.workspace(); Json(a.money_json(&ws)) }))
        .route("/api/business", get(|State(a): State<Shared>| async move { Json(json!({"v": 1, "workspaces": a.feed_list()})) }))
        .route("/api/business/{ws}/snapshot", get(feed_snapshot))
        .route("/api/business/{ws}/events", get(feed_events))
        .route("/api/business/{ws}/attachment/{item}/{name}", get(feed_attachment))
        // The one route that decides: only with a signature from an enrolled phone.
        .route("/api/business/{ws}/decide", post(phone_decide))
        // Drafts change nothing; pausing is safe; unpausing and Done are signed.
        .route("/api/business/{ws}/revise", post(phone_revise))
        .route("/api/business/{ws}/pause", post(phone_pause))
        .route("/api/business/{ws}/unpause", post(phone_unpause))
        .route("/api/business/{ws}/manual/{item}/file", post(phone_manual_file))
        .route("/api/business/{ws}/manual/{item}/done", post(phone_manual_done))
        .route("/api/needs", get(|State(a): State<Shared>| async move { let ws = a.workspace(); Json(json!({"needs": a.needs_json(&ws), "needs_all": a.needs_all_json()})) }))
        .route("/api/xws/rules", get(|State(a): State<Shared>| async move { Json(json!({"rules": a.xws_rules_json()})) }))
        .route("/api/state", get(|State(a): State<Shared>| async move { Json(a.state_json()) }))
        .route("/api/brain/list", get(brain_list))
        .route("/api/brain/note", get(brain_note))
        .route("/api/all-threads", get(|State(a): State<Shared>| async move { Json(a.all_threads_json()) }))
        .route("/api/events/{key}", get(events))
        .route("/api/search", get(search))
        .route("/api/stop", post(stop))
        .route("/api/workspace", post(workspace))
        .route("/api/pick-folder", post(pick_folder))
        .route("/api/settings", get(|State(a): State<Shared>| async move { Json(a.settings_json()) }).post(save_settings))
        // Read-only: turning image generation on is window-only (settings_user over IPC).
        .route("/api/image-gen", get(|State(a): State<Shared>| async move {
            // The codex.exe lookup walks folders: off the async workers.
            match tokio::task::spawn_blocking(move || a.image_gen_status()).await {
                Ok(v) => Json(v).into_response(),
                Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({"error": e.to_string()}))).into_response(),
            }
        }))
        .route("/api/auth-check", post(|State(a): State<Shared>| async move { Json(a.auth_check().await) }))
        .layer(middleware::from_fn_with_state(app.clone(), guard))
        // The public API: outside the token guard (it never takes the token), with its
        // own Host check and request auth (api/v1.rs).
        .merge(crate::api::v1::router())
        // After the merge, so every response (the guard's and /api/v1's refusals too) has them.
        .layer(middleware::map_response(frame_headers))
        .with_state(app)
}

async fn ws(State(app): State<Shared>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| pump(app, socket))
}

/// One hub line in, the lines this /ws connection sends (in order). Streamed deltas go
/// through the connection's `TurnScrub`, so a vault secret split across deltas is still
/// redacted; a `turn_ended` first sends the turn's held text. Other lines pass as they are.
fn ws_lines(app: &App, scrub: &mut crate::events::TurnScrub, line: String) -> Vec<String> {
    // Cheap test first: most lines are none of these.
    let kinds = ["\"delta\"", "\"draft_reset\"", "\"turn_ended\"", "\"kind\":\"text\""];
    if !kinds.iter().any(|k| line.contains(k)) {
        return vec![line];
    }
    // Hub lines are JSON; one that isn't can't be scrubbed, so it isn't sent.
    let Ok(mut v) = serde_json::from_str::<Value>(&line) else { return vec![] };
    let thread = s(&v, "thread").unwrap_or("").to_string();
    let out = match (s(&v, "kind"), s(&v, "event")) {
        (Some("delta"), _) => {
            // Every turn's deltas carry turn_id and n (§4); one without can't be tracked.
            let (Some(turn), Some(n)) = (s(&v, "turn_id").map(str::to_string), v.get("n").and_then(Value::as_u64)) else { return vec![] };
            let hold = crate::vault::max_len().saturating_sub(1);
            match scrub.push("", &thread, &turn, n, s(&v, "text").unwrap_or(""), hold, crate::vault::redact) {
                Some(text) => {
                    v["text"] = json!(text);
                    vec![v.to_string()]
                }
                None => vec![],
            }
        }
        // The window drops its draft at a new message and at the saved text (which has the
        // message whole): the held text is never shown, so it isn't sent at the turn's end.
        (Some("draft_reset" | "text"), _) => {
            scrub.draft_reset("", &thread);
            vec![line]
        }
        (Some("v1"), Some("turn_ended")) => {
            let turn = s(&v, "turn_id").unwrap_or("");
            let mut out: Vec<String> = scrub.end("", &thread, turn, crate::vault::redact)
                .map(|(_, n, text)| json!({"kind": "delta", "thread": thread, "turn_id": turn, "n": n, "text": text}).to_string())
                .into_iter().collect();
            out.push(line);
            out
        }
        _ => vec![line],
    };
    log_notes(app, scrub);
    out
}

fn log_notes(app: &App, scrub: &mut crate::events::TurnScrub) {
    for note in scrub.take_notes() {
        crate::config::log_line(&app.paths.data_dir, &format!("ws feed: {note}"));
    }
}

async fn pump(app: Shared, mut socket: WebSocket) {
    let mut rx = app.hub.tx.subscribe();
    let mut scrub = crate::events::TurnScrub::default();
    'feed: loop {
        tokio::select! {
            msg = rx.recv() => match msg {
                Ok(line) => {
                    for text in ws_lines(&app, &mut scrub, line) {
                        if socket.send(Message::Text(text.into())).await.is_err() { break 'feed }
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    // Lines were lost, deltas among them perhaps: open turns send no more
                    // (fail closed). Ask the page to reload its view.
                    scrub.lagged();
                    log_notes(&app, &mut scrub);
                    if socket.send(Message::Text(json!({"kind": "resync"}).to_string().into())).await.is_err() { break }
                }
                Err(_) => break,
            },
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
}

async fn mcp(State(app): State<Shared>, Path(key): Path<String>, headers: axum::http::HeaderMap, Json(body): Json<Value>) -> Response {
    // The shared token isn't enough: every agent holds it. Only the session's own secret
    // (in its MCP config) lets a caller use that session's tools.
    let secret = headers.get(crate::app::MCP_SECRET_HEADER).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !app.mcp_secret_ok(&key, secret) {
        return (StatusCode::FORBIDDEN, "bad session secret").into_response();
    }
    if body.get("method").and_then(Value::as_str) == Some("initialize") {
        // The CLI has read its config: the file holding the secret goes now.
        crate::runner::mcp_config_consumed(&key);
    }
    let streams = headers.get(header::ACCEPT).and_then(|v| v.to_str().ok()).is_some_and(|a| a.contains("text/event-stream"));
    let token = body.pointer("/params/_meta/progressToken").cloned();
    if body.get("method").and_then(Value::as_str) == Some("tools/call") && streams && token.is_some() {
        return mcp_streamed(app, key, body, token.unwrap());
    }
    match crate::mcp::handle(&app, &key, &body).await {
        Some(reply) => Json(reply).into_response(),
        None => StatusCode::ACCEPTED.into_response(),
    }
}

async fn events(State(app): State<Shared>, Path(key): Path<String>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let limit = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(3000);
    Json(Value::Array(app.hub.history(&key, limit)))
}

/// Read-only search of the shown workspace's chats: `?q=...&limit=...` (default 50, max 200).
async fn search(State(app): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let text = q.get("q").cloned().unwrap_or_default();
    let limit = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(50);
    let ws = app.workspace();
    let out = tokio::task::spawn_blocking(move || crate::app::search_chats(&app, &ws, &text, limit)).await;
    Json(out.unwrap_or_else(|_| json!({"hits": [], "truncated": false})))
}

/// Brain notes for the window's workspace and the central Brain: read only, a scope name and
/// never a path from the caller (`brain::guard` checks the note path).
async fn brain_list(State(app): State<Shared>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let scope = q.get("scope").cloned().unwrap_or_default();
    let r = tokio::task::spawn_blocking(move || app.brain_list_json(&scope)).await.map_err(|e| e.to_string())?;
    Ok(Json(r?))
}

async fn brain_note(State(app): State<Shared>, Query(q): Query<HashMap<String, String>>) -> ApiResult {
    let (scope, rel) = (q.get("scope").cloned().unwrap_or_default(), q.get("rel").cloned().unwrap_or_default());
    let r = tokio::task::spawn_blocking(move || app.brain_note_json(&scope, &rel)).await.map_err(|e| e.to_string())?;
    Ok(Json(r?))
}

async fn stop(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    Ok(Json(json!({"stopped": app.stop(s(&b, "thread").unwrap_or(""))})))
}

/// Hand a chat (orchestrator or thread) off to a new session.
async fn handoff(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    let key = s(&b, "key").unwrap_or("").to_string();
    let delivery = app.handoff(&key)?;
    Ok(Json(json!({"ok": true, "delivery": delivery})))
}

async fn workspace(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    let ws = app.set_workspace(s(&b, "path").unwrap_or(""), b.get("create").and_then(Value::as_bool).unwrap_or(false))?;
    Ok(Json(json!({"workspace": ws})))
}

async fn pick_folder(Json(b): Json<Value>) -> ApiResult {
    let start = s(&b, "start").unwrap_or("").to_string();
    let title = s(&b, "title").unwrap_or("Choose a folder").to_string();
    let picked = tokio::task::spawn_blocking(move || {
        let mut dialog = rfd::FileDialog::new().set_title(&title);
        if !start.is_empty() && std::path::Path::new(&start).is_dir() {
            dialog = dialog.set_directory(&start);
        }
        dialog.pick_folder()
    })
    .await
    .map_err(|e| ApiError(e.to_string()))?;
    Ok(Json(json!({"path": picked.map(|p| p.to_string_lossy().into_owned())})))
}

async fn save_settings(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    // Gates and secrets (the effort cap, permission default, API key) change only from the
    // window (IPC op settings_user): agents can reach this route.
    if let Some(k) = crate::app::USER_ONLY_SETTINGS.iter().find(|k| b.get(**k).is_some()) {
        return Err(ApiError(format!("{k} can only be changed in the app's window")));
    }
    app.update_settings(&b)?;
    Ok(Json(app.settings_json()))
}


/// Save a pasted or dropped file so it can be attached to a message.
async fn upload(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    use base64::Engine;
    let name = s(&b, "name").unwrap_or("file");
    let safe: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || ".-_".contains(c) { c } else { '_' }).collect();
    let data = base64::engine::general_purpose::STANDARD
        .decode(s(&b, "data").unwrap_or(""))
        .map_err(|e| ApiError(format!("bad upload: {e}")))?;
    if data.len() > 50_000_000 {
        return Err(ApiError("file too large (50 MB max)".into()));
    }
    let dir = app.paths.data_dir.join("uploads");
    std::fs::create_dir_all(&dir).map_err(|e| ApiError(e.to_string()))?;
    let path = dir.join(format!("{}-{safe}", (crate::store::now() * 1000.0) as u64));
    std::fs::write(&path, data).map_err(|e| ApiError(e.to_string()))?;
    Ok(Json(json!({"path": path.to_string_lossy()})))
}

pub(crate) fn mime_for(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        "mov" => "video/quicktime",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// Serve a local media file for display in the chat (media types only).
async fn file(Query(q): Query<HashMap<String, String>>) -> Response {
    let Some(path) = q.get("path").map(std::path::PathBuf::from) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !crate::mcp::MEDIA_EXTS.contains(&ext.as_str()) {
        return (StatusCode::FORBIDDEN, "not a media file").into_response();
    }
    match tokio::fs::read(&path).await {
        Ok(bytes) => (
            [
                (header::CONTENT_TYPE, mime_for(&ext)),
                // Never let a served file (e.g. an SVG) run script in the app's origin.
                (header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'; img-src 'self' data:; style-src 'unsafe-inline'; media-src 'self'"),
                (header::CACHE_CONTROL, "private, max-age=60"),
            ],
            bytes,
        )
            .into_response(),
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Turn a path from a message into an absolute Windows path: strips `file:///`, expands
/// `~`, and takes a relative path from `base` (the chat's folder), then the workspace.
fn resolve_path(app: &App, raw: &str, base: Option<&str>) -> std::path::PathBuf {
    let raw = raw.trim().trim_start_matches("file:///").trim_start_matches("file://");
    let p = raw.replace('/', "\\");
    let p = match p.strip_prefix("~\\") {
        Some(rest) => std::env::var("USERPROFILE").map(|h| format!("{h}\\{rest}")).unwrap_or(p.clone()),
        None => p,
    };
    let path = std::path::PathBuf::from(&p);
    if path.is_absolute() {
        return path;
    }
    let ws = app.workspace();
    let bases = base.into_iter().map(str::to_string).chain(std::iter::once(ws));
    let tries: Vec<_> = bases.map(|b| normalize(&std::path::Path::new(&b).join(&path))).collect();
    tries.iter().find(|t| t.exists()).cloned().unwrap_or_else(|| tries[0].clone())
}

/// Drop `.` and resolve `..` without touching the disk.
fn normalize(p: &std::path::Path) -> std::path::PathBuf {
    use std::path::Component;
    let mut out = std::path::PathBuf::new();
    for c in p.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => { out.pop(); }
            c => out.push(c.as_os_str()),
        }
    }
    out
}

/// Read a markdown or text file for the in-app viewer.
async fn read_doc(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    let path = resolve_path(&app, s(&b, "path").unwrap_or(""), s(&b, "base"));
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !["md", "markdown", "mdx", "txt"].contains(&ext.as_str()) {
        return Err(ApiError("only markdown and text files open in the viewer".into()));
    }
    let meta = tokio::fs::metadata(&path).await.map_err(|_| ApiError(format!("not found: {}", path.display())))?;
    if meta.len() > 4 * 1024 * 1024 {
        return Err(ApiError("file is too large to view (over 4 MB)".into()));
    }
    let bytes = tokio::fs::read(&path).await.map_err(|e| ApiError(e.to_string()))?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok(Json(json!({
        "path": path.to_string_lossy(),
        "dir": path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(),
        "name": name,
        "text": String::from_utf8_lossy(&bytes),
    })))
}

/// Open a path: in VS Code when available ("editor"), or in Explorer ("reveal").
async fn open_path(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    let resolved = resolve_path(&app, s(&b, "path").unwrap_or(""), s(&b, "base"));
    let path = resolved.to_string_lossy().to_string();
    if path.is_empty() || !resolved.exists() {
        return Err(ApiError(format!("not found: {path}")));
    }
    let how = s(&b, "how").unwrap_or("editor").to_string();
    let line = b.get("line").and_then(Value::as_u64);
    tokio::task::spawn_blocking(move || {
        let mut cmd = open_command(&resolved, &how, line, find_code(std::env::var_os("PATH")).as_deref())?;
        cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| ApiError(e.to_string()))?
    .map_err(ApiError)?;
    Ok(Json(json!({"ok": true})))
}

/// VS Code's launcher (`code.cmd`, else `code.exe`) in the absolute folders of `path` (the
/// `PATH` value; a relative folder is skipped, so the current folder never supplies it).
pub(crate) fn find_code(path: Option<std::ffi::OsString>) -> Option<std::path::PathBuf> {
    let path = path?;
    std::env::split_paths(&path)
        .filter(|d| d.is_absolute())
        .flat_map(|d| [d.join("code.cmd"), d.join("code.exe")])
        .find(|f| f.is_file())
}

/// What cmd.exe (which runs a `.cmd` launcher) treats specially: refused for the editor
/// before Rust's own batch-argument escaping ever sees the path.
const CMD_META: &[char] = &['&', '|', '<', '>', '^', '%', '!', '"'];

/// The command `/api/open` runs for `resolved` (built here, spawned by the caller): `code`
/// (the launcher's absolute path) `-g <path>[:line]` for "editor", else Explorer on the path
/// (`/select,` for "reveal" on a file). Never through `cmd /c`; the path first passes
/// `shell_safe` (a drive-letter path, no `,` `;` `"`, control character or `/` part).
pub(crate) fn open_command(resolved: &std::path::Path, how: &str, line: Option<u64>, code: Option<&std::path::Path>) -> Result<std::process::Command, String> {
    const REFUSED: &str = "can't open that path";
    let path = crate::app::shell_safe(resolved).map_err(|_| REFUSED.to_string())?;
    let mut cmd = match code {
        Some(code) if how == "editor" => {
            if path.chars().any(|c| CMD_META.contains(&c) || c.is_control()) {
                return Err(REFUSED.into());
            }
            let target = match line { Some(l) => format!("{path}:{l}"), None => path };
            let mut c = std::process::Command::new(code);
            c.args(["-g", &target]);
            c
        }
        _ if how == "reveal" && resolved.is_file() => {
            let mut c = std::process::Command::new(crate::app::explorer_exe()?);
            c.arg(format!("/select,{path}"));
            c
        }
        _ => {
            let mut c = std::process::Command::new(crate::app::explorer_exe()?);
            c.arg(&path);
            c
        }
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    Ok(cmd)
}

/// Open a conversation in its own native window (desktop app only).
async fn popout(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    let key = s(&b, "thread").unwrap_or("").to_string();
    if !key.starts_with(ORCHESTRATOR) && app.store.lock().unwrap().get(&key).is_none() {
        return Err(ApiError(format!("no thread named '{key}'")));
    }
    let title = if key.starts_with(ORCHESTRATOR) { "orchestrator".to_string() } else { key.clone() };
    Ok(Json(json!({"native": crate::pop_out(&key, &title)})))
}

/// Claude Code projects that can be imported.
async fn claude_projects(State(app): State<Shared>) -> ApiResult {
    let mut list = tokio::task::spawn_blocking(crate::claude_projects::list_projects).await.map_err(|e| ApiError(e.to_string()))?;
    let st = app.store.lock().unwrap();
    for p in &mut list {
        let path = p["path"].as_str().unwrap_or("").to_string();
        p["imported"] = json!(st.notes(&path).and_then(|n| n.imported_at).is_some());
    }
    Ok(Json(json!({"projects": list})))
}

/// Switch to a Claude Code project and start the orchestrator's setup run.
async fn past_sessions(State(app): State<Shared>) -> ApiResult {
    let a = app.clone();
    let ws = app.workspace();
    let list = tokio::task::spawn_blocking(move || a.past_sessions(&ws)).await.map_err(|e| ApiError(e.to_string()))?;
    Ok(Json(json!({"sessions": list.iter().map(|s| s.to_json()).collect::<Vec<_>>()})))
}

async fn refresh_plan_usage(State(app): State<Shared>) -> ApiResult {
    Ok(Json(json!({"plan_usage": app.refresh_plan_usage().await?})))
}

/// The Inbox drop zone (text or one file as base64). Clipboard capture isn't here: it only
/// runs from the window's IPC channel or the hotkey, so agents can't read the clipboard.
async fn inbox_drop(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    let text = s(&b, "text");
    let file = match (s(&b, "name"), s(&b, "data")) {
        (Some(n), Some(d)) => Some((n, d)),
        _ => None,
    };
    let path = app.inbox_drop(text, file).map_err(ApiError)?;
    Ok(Json(json!({"ok": true, "path": path})))
}

/// The workspace behind a feed id, or 404 when there's none with the phone feed on.
fn feed_ws(app: &App, id: &str) -> Result<String, Response> {
    app.feed_ws(id).ok_or_else(|| (StatusCode::NOT_FOUND, Json(json!({"error": "no_feed", "message": "no business workspace with that id has the phone feed on"}))).into_response())
}

/// One pipeline of the window's workspace, validated: `{v, id, pipeline, ok, errors, ignored,
/// app, extras}`. `app` is the app-owned state over it (effective gates, each gated cell's
/// review state and fingerprint), `extras` the display-only `{eta, cast, takes, status}`; both null when the
/// file has errors. Read-only here: decisions are made only in the window, over IPC. Outputs
/// are hashed, so it runs on a blocking thread.
async fn pipeline_one(State(app): State<Shared>, Path(id): Path<String>) -> Result<Json<Value>, ApiError> {
    tokio::task::spawn_blocking(move || {
        let ws = app.workspace();
        let p = crate::pipeline::load(std::path::Path::new(&ws), &id).map_err(ApiError)?;
        let mut v = p.to_json();
        v["v"] = json!(1);
        v["app"] = app.pipeline_board(&ws, &id, &p);
        v["extras"] = p.manifest.as_ref().filter(|_| p.errors.is_empty()).map_or(Value::Null, |m| app.pipeline_extras(&ws, &id, m));
        v["id"] = json!(id);
        Ok(Json(v))
    }).await.map_err(|e| ApiError(e.to_string()))?
}

/// A file one of the window's pipelines lists, for the board's preview: every check is in
/// `pipeline_preview` (fail-closed; any refusal is the same 404).
async fn pipeline_file(State(app): State<Shared>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>, headers: axum::http::HeaderMap) -> Response {
    let arg = |k: &str| q.get(k).cloned().unwrap_or_default();
    let (item, stage, path) = (arg("item"), arg("stage"), arg("path"));
    let thumb = arg("size") == "thumb";
    let range = headers.get(header::RANGE).map(|v| v.to_str().map(str::to_string).unwrap_or_else(|_| "?".into()));
    let ws = app.workspace();
    let (dirs, own) = crate::api::v1_media::served_dirs(&app);
    tokio::task::spawn_blocking(move || {
        crate::pipeline_preview::serve(&app.v1.media, std::path::Path::new(&ws), &id, &item, &stage, &path, &dirs, &own, range.as_deref(), thumb)
    }).await.unwrap_or_else(|_| StatusCode::NOT_FOUND.into_response())
}

/// The stages of the window's workspace waiting for the user's review (`App::pipeline_queue`).
/// Read-only; outputs are hashed, so it runs on a blocking thread.
async fn pipeline_queue_list(State(app): State<Shared>) -> Result<Json<Value>, ApiError> {
    tokio::task::spawn_blocking(move || {
        let ws = app.workspace();
        Json(app.pipeline_queue(&ws))
    }).await.map_err(|e| ApiError(e.to_string()))
}

/// One file of a stage's previous take (`App::serve_take`, every refusal the same 404).
async fn pipeline_take_file(State(app): State<Shared>, Path(id): Path<String>, Query(q): Query<HashMap<String, String>>) -> Response {
    let arg = |k: &str| q.get(k).cloned().unwrap_or_default();
    let (item, stage, path) = (arg("item"), arg("stage"), arg("path"));
    let ws = app.workspace();
    tokio::task::spawn_blocking(move || app.serve_take(&ws, &id, &item, &stage, &path))
        .await.unwrap_or_else(|_| StatusCode::NOT_FOUND.into_response())
}

async fn feed_snapshot(State(app): State<Shared>, Path(id): Path<String>, headers: axum::http::HeaderMap) -> Response {
    match feed_ws(&app, &id) {
        Ok(ws) => {
            let snap = app.feed_snapshot(&ws);
            let etag = format!("\"{}\"", snap["rev"].as_str().unwrap_or(""));
            let seen = headers.get(axum::http::header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
            let tag = [(axum::http::header::ETAG, etag)];
            if seen {
                (StatusCode::NOT_MODIFIED, tag).into_response()
            } else {
                (tag, Json(snap)).into_response()
            }
        }
        Err(r) => r,
    }
}

/// Server-sent events: the workspace's business changes, as they happen.
async fn feed_events(State(app): State<Shared>, Path(id): Path<String>) -> Response {
    use axum::response::sse::{Event, KeepAlive, Sse};
    if let Err(r) = feed_ws(&app, &id) {
        return r;
    }
    let rx = app.hub.tx.subscribe();
    let stream = futures_util::stream::unfold((rx, id, app), |(mut rx, id, app)| async move {
        loop {
            match rx.recv().await {
                Ok(line) => {
                    let Ok(mut v) = serde_json::from_str::<Value>(&line) else { continue };
                    if v.get("kind").and_then(Value::as_str) == Some("business") && v.get("ws").and_then(Value::as_str) == Some(id.as_str()) {
                        // Events go to every workspace kind (the v1 stream filters by scope);
                        // this feed is business-only, so recheck: a workspace that left
                        // business mode, or turned its feed off, ends the stream.
                        feed_ws(&app, &id).ok()?;
                        // v1's size bound (0.7.3): clipped fields, and resync for an event
                        // still over the cap, never one cut short.
                        let name = v.get("event").and_then(Value::as_str).unwrap_or("change").to_string();
                        crate::api::v1_events::bound(&app, &name, &mut v);
                        let data = v.to_string();
                        let ev = if crate::api::v1_events::over_cap(&app, "legacy feed", &name, &data) {
                            Event::default().event("resync").data(r#"{"event":"resync"}"#)
                        } else {
                            Event::default().event(name).data(data)
                        };
                        return Some((Ok::<Event, std::convert::Infallible>(ev), (rx, id, app)));
                    }
                }
                // Missed events: tell the phone to reload the snapshot.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    let ev = Event::default().event("resync").data(r#"{"event":"resync"}"#);
                    return Some((Ok(ev), (rx, id, app)));
                }
                Err(_) => return None,
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default()).into_response()
}

/// A pending item's attachment: `?size=thumb` (default; JPEG, at most 512 px) or `full`.
async fn feed_attachment(State(app): State<Shared>, Path((id, item, name)): Path<(String, String, String)>, Query(q): Query<HashMap<String, String>>) -> Response {
    let ws = match feed_ws(&app, &id) {
        Ok(ws) => ws,
        Err(r) => return r,
    };
    let Some(path) = app.feed_attachment(&ws, &item, &name) else {
        return (StatusCode::NOT_FOUND, Json(json!({"error": "no_attachment"}))).into_response();
    };
    let full = q.get("size").is_some_and(|s| s == "full");
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let headers = |ct: &'static str| [
        (header::CONTENT_TYPE, ct),
        (header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'"),
        (header::CACHE_CONTROL, "private, max-age=300"),
    ];
    if !full {
        let p = path.clone();
        match tokio::task::spawn_blocking(move || crate::business::thumbnail(&p, 512)).await {
            Ok(Ok(jpg)) => return (headers("image/jpeg"), jpg).into_response(),
            _ => return (StatusCode::UNSUPPORTED_MEDIA_TYPE, Json(json!({"error": "no_thumbnail", "message": "not an image; ask for size=full"}))).into_response(),
        }
    }
    match tokio::fs::read(&path).await {
        Ok(bytes) => (headers(mime_for(&ext)), bytes).into_response(),
        Err(_) => (StatusCode::NOT_FOUND, Json(json!({"error": "no_attachment"}))).into_response(),
    }
}

/// A phone's signed approve or reject. The token gets the request here; only the signature
/// (checked in phone::check_decide) can make it count.
async fn phone_decide(State(app): State<Shared>, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    let Ok(req) = serde_json::from_slice::<crate::phone::DecideRequest>(&body) else {
        return (StatusCode::BAD_REQUEST, Json(json!({"error": "bad_request", "message": "expected JSON {item_id, decision, reason, device, ts, nonce, sig}"}))).into_response();
    };
    phone_result(app.phone_decide(&id, &req))
}

/// A refusal as JSON; a full nonce cache (429) also carries `Retry-After`.
fn refusal_response(r: crate::phone::Refusal) -> Response {
    let wait = crate::api::auth::retry_after(&r);
    let (status, code, message) = r;
    let mut resp = (StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST), Json(json!({"error": code, "message": message}))).into_response();
    if let Some(w) = wait {
        resp.headers_mut().insert(header::RETRY_AFTER, w.into());
    }
    resp
}

fn phone_result(r: Result<Value, crate::phone::Refusal>) -> Response {
    match r {
        Ok(v) => Json(v).into_response(),
        Err(e) => refusal_response(e),
    }
}

/// A phone body of type T. Not JSON, or a field the route doesn't know: 400 (R8).
fn body_as<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Response> {
    serde_json::from_slice::<Value>(body).map_err(|_| refusal_response((400, "bad_request", "expected a JSON body".into())))?;
    serde_json::from_slice(body).map_err(|e| refusal_response((400, "bad_request", format!("bad body: {e}"))))
}

async fn phone_revise(State(app): State<Shared>, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    let b: crate::phone::ReviseBody = match body_as(&body) { Ok(b) => b, Err(r) => return r };
    phone_result(app.phone_revise(&id, &b.item_id, &b.payload))
}

/// Pause is never blocked (stopping is always safe): a body that fails the strict parse but
/// names a valid target still pauses, unsigned (`by: "agent"`).
async fn phone_pause(State(app): State<Shared>, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    match body_as::<crate::phone::ControlBody>(&body) {
        Ok(b) => phone_result(app.phone_pause(&id, &b.target, Some(&b.signed()))),
        Err(r) => match serde_json::from_slice::<Value>(&body).ok().as_ref().and_then(|v| s(v, "target").map(str::to_string)) {
            Some(t) if t == "outbound" || t == "workspace" => phone_result(app.phone_pause(&id, &t, None)),
            _ => r,
        },
    }
}

async fn phone_unpause(State(app): State<Shared>, Path(id): Path<String>, body: axum::body::Bytes) -> Response {
    let b: crate::phone::ControlBody = match body_as(&body) { Ok(b) => b, Err(r) => return r };
    phone_result(app.phone_unpause(&id, &b.target, &b.signed()))
}

async fn phone_manual_file(State(app): State<Shared>, Path((id, item)): Path<(String, String)>, body: axum::body::Bytes) -> Response {
    let b: crate::phone::FileBody = match body_as(&body) { Ok(b) => b, Err(r) => return r };
    phone_result(app.phone_manual_file(&id, &item, b.name.as_deref().unwrap_or("file"), &b.data))
}

async fn phone_manual_done(State(app): State<Shared>, Path((id, item)): Path<(String, String)>, body: axum::body::Bytes) -> Response {
    let signed: crate::phone::Signed = match body_as(&body) { Ok(b) => b, Err(r) => return r };
    phone_result(app.phone_manual_done(&id, &item, &signed))
}

/// A file dropped on a manual task's card (saved to inbox/images/<id>/).
async fn queue_drop(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    let (id, name, data) = (s(&b, "id").unwrap_or(""), s(&b, "name").unwrap_or("file"), s(&b, "data").unwrap_or(""));
    let path = app.queue_drop_file(id, name, data).map_err(ApiError)?;
    Ok(Json(json!({"ok": true, "path": path})))
}

async fn tuning(State(app): State<Shared>, Json(b): Json<Value>) -> ApiResult {
    app.save_tuning(&app.workspace(), s(&b, "notes").unwrap_or(""));
    Ok(Json(json!({"ok": true})))
}

async fn setup_status(State(app): State<Shared>) -> ApiResult {
    let s = app.settings();
    Ok(Json(tokio::task::spawn_blocking(move || crate::setup::status(&s)).await.map_err(|e| ApiError(e.to_string()))?))
}

async fn setup_login(State(app): State<Shared>) -> ApiResult {
    crate::setup::login(&app.settings())?;
    Ok(Json(json!({"ok": true})))
}

/// Finish the wizard (the window sets the mix and permission level over IPC).
async fn setup_finish(State(app): State<Shared>, Json(_b): Json<Value>) -> ApiResult {
    app.update_settings(&json!({"setup_done": true}))?;
    // The plan/API mix and the permission level are set by the window over IPC, not here.
    Ok(Json(json!({"ok": true})))
}

/// Open a web link in the default browser (http/https only).
async fn open_url(Json(b): Json<Value>) -> ApiResult {
    let url = s(&b, "url").unwrap_or("").to_string();
    let ok = (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || "\"^&|<>".contains(c));
    if !ok {
        return Err(ApiError("only plain http(s) links can be opened".into()));
    }
    let mut cmd = std::process::Command::new("rundll32.exe");
    cmd.args(["url.dll,FileProtocolHandler", &url]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().map_err(|e| ApiError(e.to_string()))?;
    Ok(Json(json!({"ok": true})))
}

async fn check_update(State(app): State<Shared>) -> ApiResult {
    let found = tokio::task::spawn_blocking(crate::updates::check).await.map_err(|e| ApiError(e.to_string()))?;
    *app.update.lock().unwrap() = found.clone();
    app.touch();
    Ok(Json(json!({"update": found, "version": crate::updates::VERSION})))
}

/// A tool call answered as a server-sent event stream: progress pings every 20s
/// while it waits (on the user, or on threads), then the result. Claude Code
/// gives up on a tool that's silent for 5 minutes.
fn mcp_streamed(app: Shared, key: String, body: Value, token: Value) -> Response {
    use axum::response::sse::{Event, Sse};
    let (tx, rx) = tokio::sync::mpsc::channel::<Event>(8);
    tokio::spawn(async move {
        let call = crate::mcp::handle(&app, &key, &body);
        tokio::pin!(call);
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(20));
        tick.tick().await;
        let mut n = 0u64;
        loop {
            tokio::select! {
                reply = &mut call => {
                    if let Some(reply) = reply {
                        let _ = tx.send(Event::default().event("message").data(reply.to_string())).await;
                    }
                    break;
                }
                _ = tick.tick() => {
                    n += 1;
                    let progress = json!({"jsonrpc": "2.0", "method": "notifications/progress",
                        "params": {"progressToken": token, "progress": n, "message": "still waiting"}});
                    // The client hung up (turn stopped): drop the call, which cleans up its question.
                    if tx.send(Event::default().event("message").data(progress.to_string())).await.is_err() {
                        break;
                    }
                }
            }
        }
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move {
        rx.recv().await.map(|ev| (Ok::<_, std::convert::Infallible>(ev), rx))
    });
    Sse::new(stream).into_response()
}

/// The /ws feed's redaction across deltas, end to end through the real route.
#[cfg(test)]
mod ws_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Paths;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub(super) async fn serve(name: &str) -> (Arc<App>, u16, String) {
        serve_with(name, None).await
    }

    /// `serve`, with `project` as the workspace's notes in state.json (e.g. a paused
    /// business workspace, where no turn but the user's own starts).
    pub(super) async fn serve_with(name: &str, project: Option<Value>) -> (Arc<App>, u16, String) {
        let root = std::env::temp_dir().join(format!("orch-web-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ws = root.join("dev");
        std::fs::create_dir_all(&ws).unwrap();
        let ws = ws.to_string_lossy().to_string();
        let mut state = json!({"workspace": ws, "open_workspaces": [ws]});
        if let Some(p) = project {
            state["projects"] = json!({ws.clone(): p});
        }
        std::fs::write(root.join("state.json"), state.to_string()).unwrap();
        let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        app.port.store(port, Ordering::Relaxed);
        let r = router(app.clone(), false);
        tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
        (app, port, crate::app::orch_key(&ws))
    }

    pub(super) async fn post(port: u16, path: &str, extra: &str, body: &str) -> (u16, String) {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!(
            "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Orch-Token: {}\r\nContent-Type: application/json\r\nAccept: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            "t".repeat(40), body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
        (code, out)
    }

    /// No other site may frame the app (clickjacking): its own pages, files and API answers,
    /// refusals included, carry X-Frame-Options and CSP frame-ancestors. Same-origin stays
    /// allowed: the side panel frames `/?view=` and PDFs show `/file` in an iframe.
    #[tokio::test]
    async fn app_responses_refuse_framing_by_other_sites() {
        let (_app, port, _) = serve("frames").await;
        let get = |path: &'static str, token: bool| async move {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let t = if token { format!("X-Orch-Token: {}\r\n", "t".repeat(40)) } else { String::new() };
            s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{t}Connection: close\r\n\r\n").as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out.split("\r\n\r\n").next().unwrap_or("").to_ascii_lowercase()
        };
        // The signed-client API has its own case in api/v1_tests.rs.
        for (path, token, status) in [("/", true, "200"), ("/static/app.js", false, "200"), ("/api/state", true, "200"), ("/api/state", false, "403")] {
            let head = get(path, token).await;
            assert!(head.starts_with(&format!("http/1.1 {status}")), "{path}: {head}");
            assert!(head.contains("\r\nx-frame-options: sameorigin"), "{path}: {head}");
            assert!(head.contains("\r\ncontent-security-policy: frame-ancestors 'self'"), "{path}: {head}");
        }
    }

    /// The Settings, Local keys are window-only: /api/settings with the shared token refuses
    /// each one and changes nothing.
    #[tokio::test]
    async fn local_settings_are_refused_over_the_shared_token() {
        let (app, port, _) = serve("localset").await;
        for body in [r#"{"local_enabled":true}"#, r#"{"local_model_mode":"own"}"#, r#"{"local_model_path":"C:/m/x.gguf"}"#,
            r#"{"local_engine":"build"}"#, r#"{"local_token":"k"}"#, r#"{"local_models":["m"]}"#, r#"{"local_url":"http://127.0.0.1:9"}"#,
            r#"{"local_slots":3}"#, r#"{"theme":"light","local_enabled":true}"#] {
            let (code, out) = post(port, "/api/settings", "", body).await;
            assert_ne!(code, 200, "{body}: {out}");
            assert!(out.contains("can only be changed in the app's window"), "{body}: {out}");
        }
        let s = app.settings();
        assert_eq!((s.local_enabled, s.local_model_mode.as_str(), s.local_model_path.as_str(), s.local_engine.as_str(), s.local_token.as_str(), s.local_models.len(), s.local_slots),
            (false, "auto", "", "standard", "", 0, 2));
        assert_ne!(s.theme, "light", "a mixed patch is refused whole");
        assert_eq!(post(port, "/api/settings", "", r#"{"theme":"light"}"#).await.0, 200, "control: ordinary settings still save");
    }

    /// Settings, Image generation: image_gen and its cap spend the user's ChatGPT plan, so
    /// /api/settings with the shared token refuses them and changes nothing; the status route
    /// only reads.
    #[tokio::test]
    async fn image_gen_is_refused_over_the_shared_token() {
        let (app, port, _) = serve("imagegen").await;
        for body in [r#"{"image_gen":"chatgpt"}"#, r#"{"image_gen":"google"}"#, r#"{"image_gen_daily_cap":200}"#, r#"{"image_gen_any_provider":true}"#, r#"{"theme":"light","image_gen":"chatgpt"}"#] {
            let (code, out) = post(port, "/api/settings", "", body).await;
            assert_ne!(code, 200, "{body}: {out}");
            assert!(out.contains("can only be changed in the app's window"), "{body}: {out}");
        }
        let (code, out) = post(port, "/api/image-gen", "", r#"{"image_gen":"chatgpt"}"#).await;
        assert_ne!(code, 200, "the status route takes no changes: {out}");
        let s = app.settings();
        assert_eq!((s.image_gen.as_str(), s.image_gen_daily_cap, s.image_gen_any_provider), ("off", crate::imagegen::CAP_DEFAULT, false));
        assert_ne!(s.theme, "light", "a mixed patch is refused whole");
        // Control: the window's path (IPC settings_user) does turn it on.
        app.update_settings(&json!({"image_gen": "chatgpt"})).unwrap();
        assert_eq!(app.settings().image_gen, "chatgpt");
    }

    /// GET /api/image-gen: the Settings status line. Needs the token, reads today's count
    /// without taking a slot, and says whether codex.exe was found.
    #[tokio::test]
    async fn image_gen_status_reads_the_count() {
        let (app, port, _) = serve("imagegen-status").await;
        let file = crate::imagegen::usage_file(&app.paths.data_dir);
        std::fs::write(&file, json!({"day": crate::imagegen::today(), "count": 3}).to_string()).unwrap();
        let get = |token: bool| async move {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let t = if token { format!("X-Orch-Token: {}\r\n", "t".repeat(40)) } else { String::new() };
            s.write_all(format!("GET /api/image-gen HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{t}Connection: close\r\n\r\n").as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            let code: u16 = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
            (code, out.split("\r\n\r\n").nth(1).unwrap_or("").to_string())
        };
        assert_eq!(get(false).await.0, 403);
        for _ in 0..2 {
            let (code, body) = get(true).await;
            assert_eq!(code, 200, "{body}");
            let v: Value = serde_json::from_str(&body).unwrap();
            assert_eq!((v["on"].as_bool(), v["cap"].as_u64(), v["used_today"].as_u64()), (Some(false), Some(crate::imagegen::CAP_DEFAULT as u64), Some(3)), "{v}");
            assert!(v["codex"].is_string() != v["codex_problem"].is_string(), "a path or a problem: {v}");
        }
        std::fs::write(&file, "{not json").unwrap();
        let v: Value = serde_json::from_str(&get(true).await.1).unwrap();
        assert!(v["used_today"].is_null() && v["counter_problem"].as_str().unwrap_or("").contains("unreadable"), "{v}");
    }

    /// The shared token is not enough for /mcp/{key}: only that session's own secret works.
    #[tokio::test]
    async fn mcp_needs_the_sessions_own_secret() {
        let (app, port, key) = serve("secret").await;
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        let path = format!("/mcp/{key}");
        let h = crate::app::MCP_SECRET_HEADER;
        // Nothing issued yet: refused even with the token.
        assert_eq!(post(port, &path, "", body).await.0, 403);
        let other = app.mcp_secret("worker-b");
        let good = app.mcp_secret(&key);
        assert_ne!(good, other);
        assert_eq!(post(port, &path, "", body).await.0, 403, "missing secret");
        assert_eq!(post(port, &path, &format!("{h}: {}\r\n", "x".repeat(40)), body).await.0, 403, "wrong secret");
        assert_eq!(post(port, &path, &format!("{h}: {other}\r\n"), body).await.0, 403, "another session's secret");
        let (code, out) = post(port, &path, &format!("{h}: {good}\r\n"), body).await;
        assert_eq!(code, 200, "{out}");
        assert!(out.contains("update_plan"), "{out}");
    }

    /// A turn's config file is deleted on the session's first initialize, and each turn has
    /// its own secret: an old turn's secret, or one after the turn ended, is refused.
    #[tokio::test]
    async fn the_config_file_goes_at_initialize_and_old_secrets_die() {
        let (app, port, key) = serve("initdel").await;
        let h = crate::app::MCP_SECRET_HEADER;
        let path = format!("/mcp/{key}");
        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let list = r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#;
        let cfg = app.mcp_config_for_test(&key);
        let secret = serde_json::from_str::<Value>(&cfg).unwrap()["mcpServers"]["app"]["headers"][h].as_str().unwrap().to_string();
        let file = crate::runner::write_mcp_config(&cfg).unwrap();
        assert!(file.is_file());
        let sec = |s: &str| format!("{h}: {s}\r\n");
        // A wrong secret doesn't delete it (nor does anything else but the session).
        assert_eq!(post(port, &path, &sec(&"x".repeat(40)), init).await.0, 403);
        assert!(file.is_file());
        assert_eq!(post(port, &path, &sec(&secret), init).await.0, 200);
        assert!(!file.exists(), "deleted at initialize");
        assert_eq!(post(port, &path, &sec(&secret), list).await.0, 200, "the turn goes on");
        // Next turn: a new secret; the old one is refused.
        let next = serde_json::from_str::<Value>(&app.mcp_config_for_test(&key)).unwrap()["mcpServers"]["app"]["headers"][h].as_str().unwrap().to_string();
        assert_ne!(next, secret);
        assert_eq!(post(port, &path, &sec(&secret), list).await.0, 403, "old turn's secret");
        assert_eq!(post(port, &path, &sec(&next), list).await.0, 200);
        // Turn over: refused too, and an unread file is cleaned up.
        let left = crate::runner::write_mcp_config(&app.mcp_config_for_test(&key)).unwrap();
        app.mcp_turn_end(&key);
        assert_eq!(post(port, &path, &sec(&next), list).await.0, 403, "after the turn");
        assert!(!left.exists());
    }
}
