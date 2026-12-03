//! The v1 write routes: stop, act and chat (design §3.3–3.7), and the event stream. Every
//! app call carries `c.by()` (`By::Client`, never the user: S7, B1).

use super::routes::{Route, Scope};
use super::v1::{err, need, ok, Ctx, Err1, R1};
use super::v1_routes::thread_key;
use serde::Deserialize;
use serde_json::{json, Value};

pub async fn dispatch(r: &Route, c: &Ctx<'_>) -> R1 {
    match (r.method, r.path) {
        // stop
        ("POST", "/workspaces/{ws}/threads/{t}/stop") => stop(c),
        ("PUT", "/workspaces/{ws}/pauses/{target}") => pause(c),
        ("PUT", "/kill-switch") => kill_switch(c),
        ("GET", "/kill-switch") => kill_view(c),
        ("PUT", "/workspaces/{ws}/phone") => phone(c),
        // act
        ("POST", "/workspaces/{ws}/needs/{id}/{action}") => need_action(c),
        ("POST", "/workspaces/{ws}/queue/{item}/files") => manual_file(c),
        ("POST", "/workspaces/{ws}/digests/send-now") => digest_now(c),
        ("POST", "/workspaces/{ws}/notifications/test") => notify_test(c),
        ("POST", "/usage/refresh") => usage_refresh(c).await,
        ("POST", "/app/show") => show(c),
        // chat
        ("POST", "/workspaces/{ws}/threads/{t}/messages") => send(c),
        ("POST", "/workspaces/{ws}/threads/{t}/media") => super::v1_media::upload(c),
        ("PATCH", "/workspaces/{ws}/threads/{t}/messages/{mid}") => edit(c),
        ("POST", "/workspaces/{ws}/threads") => thread_create(c),
        ("POST", "/workspaces/{ws}/threads/{t}/handoff") => handoff(c),
        ("GET", "/workspaces/{ws}/threads/{t}/queued") => queued(c),
        ("POST", "/workspaces/{ws}/threads/{t}/queued/{id}/now") => queued_now(c),
        ("DELETE", "/workspaces/{ws}/threads/{t}/queued/{id}") => queued_remove(c),
        ("DELETE", "/workspaces/{ws}/threads/{t}/queued") => queued_clear(c),
        ("GET", "/workspaces/{ws}/questions") => questions(c),
        ("POST", "/workspaces/{ws}/questions/{id}/answer") => answer(c),
        ("POST", "/workspaces/{ws}/needs/{id}/answer") => answer(c),
        // events
        ("GET", "/events") => super::v1_events::events(c),
        _ => Err(err(404, "not_found", format!("{} {} isn't built", r.method, r.path))),
    }
}

/// The workspace `{ws}` and the transcript key of `{t}` in it.
fn ws_thread(c: &Ctx, scope: Scope) -> Result<(crate::app::V1Ws, String), Err1> {
    let w = c.ws(scope)?;
    let key = thread_key(c, &w)?;
    Ok((w, key))
}

fn stop(c: &Ctx) -> R1 {
    let (_, key) = ws_thread(c, Scope::Stop)?;
    ok(json!({"stopped": c.app.stop(&key), "thread": c.p("t")}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PauseBody {
    pub paused: bool,
}

/// Pausing only: `paused: false` is a phone intent (0.7.2), or the window.
fn pause(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Stop)?;
    let b: PauseBody = c.body_as()?;
    if !b.paused {
        return Err(err(403, "window_only", "resuming is done in the window (or, from 0.7.2, with a phone-signed intent)"));
    }
    ok(c.app.v1_pause(&c.by(), &w, c.p("target"))?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KillBody {
    pub on: bool,
    #[serde(default)]
    pub scope: Option<String>,
    /// `on: false` only (intent:kill_all, 0.7.2b): the hash of the resuming set the phone
    /// showed.
    #[serde(default)]
    pub resumes_hash: Option<String>,
}

impl KillBody {
    /// The kill switch on, for every workspace (`scope: "all"`) or the client's granted
    /// ones (`"workspaces"`, the default). Shared by the request-auth and the signed route.
    pub(super) fn all(&self) -> Result<bool, Err1> {
        if !self.on {
            // The kill switch off is a phone-signed kill_all (0.7.2b), never request auth.
            return Err(err(401, "intent_required", "the kill switch off needs a phone-signed kill_all intent (or the window)"));
        }
        if self.resumes_hash.is_some() {
            return Err(err(400, "bad_request", "resumes_hash goes with on: false only"));
        }
        match self.scope.as_deref() {
            None | Some("workspaces") => Ok(false),
            Some("all") => Ok(true),
            Some(_) => Err(err(400, "bad_request", "scope is all or workspaces")),
        }
    }
}

/// `GET /kill-switch` (status on `"*"`): `{on, by, via, resumes: [{ws, name}]}`.
fn kill_view(c: &Ctx) -> R1 {
    need(&c.authed.client, "*", Scope::Status)?;
    ok(c.app.v1_kill_view())
}

fn kill_switch(c: &Ctx) -> R1 {
    let all = c.body_as::<KillBody>()?.all()?;
    ok(c.app.v1_kill_switch(&c.by(), &c.authed.client, all)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PhoneBody {
    #[serde(default)]
    feed: Option<bool>,
    #[serde(default)]
    decide: Option<bool>,
    /// 0.7.3: the workspace's settings and spending switches.
    #[serde(default)]
    settings: Option<bool>,
    #[serde(default)]
    spend: Option<bool>,
}

/// The phone feed, phone decisions and (0.7.3) settings and spending changes from phones:
/// off only (turning any on is the window's).
fn phone(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Stop)?;
    let b: PhoneBody = c.body_as()?;
    if b.feed == Some(true) || b.decide == Some(true) {
        return Err(err(403, "window_only", "the phone feed and phone decisions are turned on in the window only"));
    }
    if b.feed.is_none() && b.decide.is_none() && b.settings.is_none() && b.spend.is_none() {
        return Err(err(400, "bad_request", "send feed, decide, settings or spend: false"));
    }
    super::v1_settings::phone_switches_off(c, Some(&w), b.settings, b.spend)?;
    let by = c.by();
    if b.decide == Some(false) {
        c.app.set_phone_decide(&by, &w.path, false).map_err(|e| err(409, "bad_request", e))?;
    }
    if b.feed == Some(false) {
        c.app.set_phone_feed(&by, &w.path, false).map_err(|e| err(409, "bad_request", e))?;
    }
    ok(json!({"ok": true, "feed": b.feed, "decide": b.decide, "settings": b.settings, "spend": b.spend}))
}

fn need_action(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Act)?;
    let body: Value = if c.body.is_empty() { json!({}) } else { serde_json::from_slice(c.body).map_err(|e| err(400, "bad_request", format!("bad body: {e}")))? };
    if !body.is_object() {
        return Err(err(400, "bad_request", "the body is a JSON object"));
    }
    ok(c.app.v1_need(&c.by(), &w, c.p("id"), c.p("action"), &body)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileBody {
    name: String,
    data: String,
}

/// A file for a manual task (adds only; finishing it is a phone intent).
fn manual_file(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Act)?;
    let b: FileBody = c.body_as()?;
    let id = c.p("item");
    let manual = {
        let st = c.app.store.lock().unwrap();
        st.queue.iter().any(|i| i.id == id && crate::store::same_path(&i.workspace, &w.path) && i.status == "approved" && crate::queue::is_manual(i))
    };
    if !manual {
        return Err(err(404, "no_item", "no approved manual task with that id in this workspace"));
    }
    let path = c.app.queue_drop_file(id, &b.name, &b.data).map_err(|e| err(400, "bad_request", e))?;
    let name = std::path::Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    ok(json!({"ok": true, "name": name}))
}

/// At most once a minute per workspace (or app-wide for `/app/show`): these push or pop
/// up on the user's devices, so a client can't spam them (S5).
const ONCE_S: f64 = 60.0;

fn once(c: &Ctx, what: &str, ws: &str) -> Result<(), Err1> {
    c.app.v1.once_per(&format!("{what}:{ws}"), ONCE_S).map_err(|wait| {
        let mut e = err(429, "rate_limited", format!("{what} runs at most once a minute: retry after {wait} s"));
        e.retry_after = Some(wait);
        e
    })
}

/// The digest of the route's workspace (never the window's: S3).
fn digest_now(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Act)?;
    once(c, "digest", &w.id)?;
    ok(json!({"ok": true, "sent": c.app.send_digest(&w.path, false)}))
}

/// Fixed text only (R11): a client can't push words of its own.
fn notify_test(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Act)?;
    once(c, "notify_test", &w.id)?;
    c.app.notify_at(&w.path, "test", crate::digest::Level::Critical, "Test notification", "If you see this, notifications work (sent by an API client).");
    ok(json!({"ok": true}))
}

/// Refreshing usage runs a tiny plan turn for the whole app: act for every workspace.
async fn usage_refresh(c: &Ctx<'_>) -> R1 {
    need(&c.authed.client, "*", Scope::Act)?;
    let v = c.app.refresh_plan_usage().await.map_err(|e| err(409, "bad_request", e))?;
    ok(json!({"plan_usage": v}))
}

fn show(c: &Ctx) -> R1 {
    let cl = &c.authed.client;
    if !cl.grants.iter().any(|(_, s)| s.iter().any(|x| x == "act")) {
        return Err(err(403, "missing_scope", "this needs act in some workspace"));
    }
    once(c, "show", "app")?;
    ok(json!({"shown": crate::show_main()}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct SendBody {
    pub text: String,
    pub turn_id: String,
    #[serde(default)]
    pub attachments: Vec<String>,
    #[serde(default)]
    pub queue: bool,
}

/// A client's message: "via <name>", never "you" (B1).
fn send(c: &Ctx) -> R1 {
    let (w, key) = ws_thread(c, Scope::Chat)?;
    let b: SendBody = c.body_as()?;
    let attach = checked_attachments(c.app, &c.authed.client.id, &w, &b.attachments)?;
    ok(c.app.v1_send(&c.authed.client, &w, &key, &b.text, &b.turn_id, attach, b.queue)?)
}

/// The most files one message may attach.
pub const MAX_ATTACHMENTS: usize = 10;

/// Attachments are files the app saved (its media and uploads folders) **and** recorded
/// for a transcript of this workspace (the media index: media an agent sent there, files
/// attached to a message there). Never any other path on the PC, nor another workspace's
/// file, even if its name was typed into this chat. The plain canonical path is sent on.
/// From 0.7.2b an attachment may also be an upload id (`u_…`, `POST …/media`): only the
/// client that uploaded it, in the workspace it uploaded to, may attach it (else 404).
pub(super) fn checked_attachments(app: &crate::app::App, client: &str, w: &crate::app::V1Ws, a: &[String]) -> Result<Vec<String>, Err1> {
    if a.len() > MAX_ATTACHMENTS {
        return Err(err(400, "bad_request", format!("at most {MAX_ATTACHMENTS} attachments per message")));
    }
    let media = &app.hub.media_dir;
    let roots: Vec<std::path::PathBuf> = [Some(media.clone()), media.parent().map(|d| d.join("uploads"))]
        .into_iter().flatten().filter_map(|r| r.canonicalize().ok()).collect();
    a.iter().map(|p| {
        let bad = || err(404, "no_attachment", format!("{p} isn't a file the app saved in this workspace"));
        if super::v1_media::is_upload_id(p) {
            return super::v1_media::upload_path(app, client, &w.path, p).ok_or_else(bad);
        }
        let f = std::path::Path::new(p).canonicalize().map_err(|_| bad())?;
        if !f.is_file() || !roots.iter().any(|r| f.parent() == Some(r.as_path())) {
            return Err(bad());
        }
        let mine = app.hub.media_keys_of(&f).iter().any(|k| app.ws_of_known(k).is_some_and(|x| crate::store::same_path(&x, &w.path)));
        if !mine {
            return Err(bad());
        }
        // Windows' canonical form is `\\?\C:\…`: send the plain drive path on.
        let full = f.to_string_lossy().to_string();
        Ok(full.strip_prefix(r"\\?\").filter(|r| r.as_bytes().get(1) == Some(&b':')).map(str::to_string).unwrap_or(full))
    }).collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditBody {
    text: String,
}

fn edit(c: &Ctx) -> R1 {
    let (_, key) = ws_thread(c, Scope::Chat)?;
    let b: EditBody = c.body_as()?;
    let mid: u64 = c.p("mid").parse().map_err(|_| err(404, "no_item", "mid is a number"))?;
    ok(c.app.v1_edit(&c.authed.client, &key, mid, &b.text)?)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThreadBody {
    name: String,
    #[serde(default)]
    task: Option<String>,
    #[serde(default)]
    turn_id: Option<String>,
}

/// A new thread with the default model and backend; its task goes "via" the client.
fn thread_create(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Chat)?;
    let b: ThreadBody = c.body_as()?;
    let name = b.name.trim().to_string();
    let row = c.app.create_thread(&w.path, &name, None, None, None, None).map_err(thread_create_err)?;
    let mut out = json!({"thread": super::v1_routes::served_row(json!(row))});
    if let Some(task) = b.task.map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
        let tid = b.turn_id.unwrap_or_else(|| format!("t-{}", super::clients::random_crockford(16)));
        out["send"] = c.app.v1_send(&c.authed.client, &w, &name, &task, &tid, vec![], false)?;
    }
    Ok(super::v1::Reply::Json(axum::http::StatusCode::CREATED, out))
}

/// A generic conflict: the reply never says whether the name is taken in another
/// workspace the client can't see.
pub(super) fn thread_create_err(e: String) -> Err1 {
    if e.contains("exists") || e.contains("taken") || e.contains("already") { err(409, "conflict", "can't create a thread with that name") } else { err(409, "bad_request", e) }
}

/// A body that must be empty or `{}`.
pub(super) fn empty_body(b: &[u8]) -> Result<(), Err1> {
    if b.is_empty() || serde_json::from_slice::<serde_json::Map<String, Value>>(b).is_ok_and(|m| m.is_empty()) {
        Ok(())
    } else {
        Err(err(400, "bad_request", "the body is {}"))
    }
}

/// A handoff "via" the client (0.7.2b): held in a paused business workspace.
fn handoff(c: &Ctx) -> R1 {
    let (w, key) = ws_thread(c, Scope::Chat)?;
    empty_body(c.body)?;
    ok(c.app.v1_handoff(&w, &key, None)?)
}

fn queued(c: &Ctx) -> R1 {
    let (_, key) = ws_thread(c, Scope::Read)?;
    let (data, next) = c.page(c.app.v1_queued(&c.authed.client, &key), usize::MAX)?;
    ok(json!({"data": data, "next_cursor": next}))
}

fn queued_now(c: &Ctx) -> R1 {
    let (w, key) = ws_thread(c, Scope::Chat)?;
    ok(c.app.v1_queued_now(&c.authed.client, &w, &key, c.p("id"))?)
}

fn queued_remove(c: &Ctx) -> R1 {
    let (_, key) = ws_thread(c, Scope::Chat)?;
    ok(c.app.v1_queued_remove(&c.authed.client, &key, c.p("id"))?)
}

fn queued_clear(c: &Ctx) -> R1 {
    let (_, key) = ws_thread(c, Scope::Chat)?;
    ok(c.app.v1_queued_clear(&c.authed.client, &key))
}

fn questions(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let mut qs = c.app.v1_questions(&w);
    qs.iter_mut().for_each(super::v1_routes::unpath);
    let (data, next) = c.page(qs, usize::MAX)?;
    ok(json!({"data": data, "next_cursor": next}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AnswerBody {
    answers: Value,
}

fn answer(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Chat)?;
    let b: AnswerBody = c.body_as()?;
    ok(c.app.v1_answer(&c.by(), &c.authed.client, &w, c.p("id"), b.answers)?)
}
