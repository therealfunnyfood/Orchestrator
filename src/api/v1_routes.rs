//! The v1 route handlers (design §3). Every handler checks its grant through `Ctx::ws` or
//! `need`, and reads with an explicit workspace: v1 never uses or changes the window's
//! current one.

use super::routes::{Route, Scope};
use super::v1::{err, ok, Ctx, Err1, Reply, R1};
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use serde_json::{json, Value};

pub async fn dispatch(r: &Route, c: &Ctx<'_>) -> R1 {
    match (r.method, r.path) {
        ("GET", "/workspaces") => workspaces(c),
        ("GET", "/workspaces/{ws}/status") => status(c),
        ("GET", "/workspaces/{ws}/snapshot") => snapshot(c),
        ("GET", "/workspaces/{ws}/state") => state(c),
        ("GET", "/search") => search(c).await,
        ("GET", "/workspaces/{ws}/threads") => threads(c),
        ("GET", "/workspaces/{ws}/threads/{t}") => thread(c),
        ("GET", "/workspaces/{ws}/threads/{t}/messages") => messages(c),
        ("GET", "/workspaces/{ws}/threads/{t}/messages/{mid}/text") => message_text(c),
        ("GET", "/needs") => needs_all(c),
        ("GET", "/workspaces/{ws}/needs") => needs(c),
        ("GET", "/workspaces/{ws}/queue") => queue(c),
        ("GET", "/workspaces/{ws}/queue/{item}") => queue_item(c),
        ("GET", "/workspaces/{ws}/queue/{item}/attachments/{name}") => attachment(c).await,
        ("GET", "/workspaces/{ws}/threads/{t}/media/{id}") => super::v1_media::fetch(c).await,
        ("GET", "/workspaces/{ws}/pauses") => pauses(c),
        ("GET", "/usage") => usage(c),
        ("GET", "/workspaces/{ws}/money") => money(c),
        ("GET", "/workspaces/{ws}/lines") => lines(c),
        ("GET", "/workspaces/{ws}/budget") => budget(c),
        ("GET", "/workspaces/{ws}/schedules") => schedules(c),
        ("GET", "/workspaces/{ws}/notes") => notes(c),
        ("GET", "/lessons") => lessons(c),
        ("GET", "/settings") => settings(c),
        ("GET", "/busy") => busy(c),
        ("GET", "/workspaces/{ws}/digests") => digests(c),
        // 0.7.3 settings, spend and budget from the phone (request auth; the signed
        // changes are in v1_intents.rs).
        ("GET", "/settings/v1") => super::v1_settings::view_app(c),
        ("GET", "/workspaces/{ws}/settings/v1") => super::v1_settings::view_ws(c),
        ("GET", "/workspaces/{ws}/setting-requests") => super::v1_settings::requests(c),
        ("PUT", "/phone") => super::v1_settings::phone_all(c),
        // 0.8.0 pipeline board (read-only)
        ("GET", "/workspaces/{ws}/pipelines") => super::v1_pipelines::list(c).await,
        ("GET", "/workspaces/{ws}/pipelines/{pid}") => super::v1_pipelines::board(c).await,
        ("GET", "/workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/files/{slot}") => super::v1_pipelines::file(c).await,
        _ => super::v1_writes::dispatch(r, c).await,
    }
}

/// 16 hex of SHA-256 over a body: its `rev`.
pub fn rev_of(v: &Value) -> String {
    rev_text(&v.to_string())
}

/// 16 hex of SHA-256 over a body's text.
fn rev_text(text: &str) -> String {
    crate::phone::sha256_hex(text).chars().take(16).collect()
}

/// The `rev` `tagged` gives `body` with no given rev (over the marked, scrubbed body), for
/// a list that names another route's rev (the pipelines list, each board's).
pub fn body_rev(app: &crate::app::App, body: &Value) -> String {
    let mut b = body.clone();
    super::taint::mark(&mut b);
    rev_text(&app.v1_scrub(&b.to_string()))
}

/// A body with an ETag of `"<rev>"`, or 304 when `If-None-Match` names it (§4). The rev
/// is over the redacted body (so a secret added to the vault changes it), and is put in
/// the body as `rev`. `given` keeps a rev that must match another one (the legacy feed's),
/// with the redacted text's hash added when redaction changed anything.
pub fn tagged(c: &Ctx, given: Option<&str>, mut body: Value) -> R1 {
    super::taint::mark(&mut body);
    let raw = body.to_string();
    let text0 = c.app.v1_scrub(&raw);
    let rev = match given {
        Some(g) if text0 == raw => g.to_string(),
        Some(g) => format!("{g}-{}", &crate::phone::sha256_hex(&text0)[..8]),
        None => rev_text(&text0),
    };
    body["rev"] = json!(rev);
    let etag = format!("\"{rev}\"");
    let seen = c.headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.split(',').any(|t| t.trim() == etag));
    let tag = [(header::ETAG, etag)];
    if seen {
        return Ok(Reply::Raw((StatusCode::NOT_MODIFIED, tag).into_response()));
    }
    // Redaction on read (§3.9): secrets added since the text was stored are hidden too.
    let text = c.app.v1_scrub(&body.to_string());
    super::v1::cap_check(c.app, &format!("{} {}", c.route.method, c.route.path), text.as_bytes())?;
    Ok(Reply::Raw((tag, [(header::CONTENT_TYPE, "application/json")], text).into_response()))
}

fn workspaces(c: &Ctx) -> R1 {
    let cl = &c.authed.client;
    let data: Vec<Value> = c.app.v1_workspaces().into_iter().filter(|w| cl.sees(&w.id))
        .map(|w| json!({"id": w.id, "name": w.name, "kind": w.kind, "scopes": cl.scopes_in(&w.id)})).collect();
    ok(json!({"data": data, "next_cursor": null}))
}

fn status(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Status)?;
    let n = c.app.needs_of(&w.path);
    let (count, urgent, minutes) = (n.open.len(), n.urgent(), n.minutes());
    let (paused, outbound) = {
        let st = c.app.store.lock().unwrap();
        st.notes(&w.path).map(|n| (n.paused, n.outbound_paused)).unwrap_or_default()
    };
    let plan = c.app.store.lock().unwrap().plan_usage.clone();
    ok(json!({
        "id": w.id, "name": w.name, "kind": w.kind,
        "paused": paused, "outbound_paused": outbound || (w.kind == "business" && c.app.outbound_paused_all()),
        "busy": c.app.v1_running_in(&w.path), "busy_mode": c.app.busy_state_json().get("on").cloned().unwrap_or(json!(false)),
        "needs_you": count, "urgent": urgent, "minutes": minutes,
        "usage": usage_pct(plan.as_ref().unwrap_or(&Value::Null)), "version": env!("CARGO_PKG_VERSION"),
    }))
}

/// Only the percentages of the plan usage reading (status scope).
fn usage_pct(plan: &Value) -> Value {
    match plan {
        Value::Object(m) => Value::Object(m.iter().filter(|(k, v)| k.contains("pct") || k.contains("percent") || k.contains("utilization") || v.is_number() && k.ends_with("_used")).map(|(k, v)| (k.clone(), v.clone())).collect()),
        _ => Value::Null,
    }
}

/// The business snapshot: the same body as the legacy feed, with its `rev` as the ETag.
fn snapshot(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    if w.kind != "business" {
        return Err(err(404, "no_workspace", "snapshots are for business workspaces: use /state"));
    }
    let mut snap = c.app.feed_snapshot(&w.path);
    let rev = snap["rev"].as_str().unwrap_or("").to_string();
    // Only v1's copy is capped; the rev stays the legacy feed's (it's over the whole
    // snapshot, and the same snapshot is always capped the same way).
    unpath_lists(&mut snap, &SNAPSHOT_LISTS);
    if let Some(w) = snap.get_mut("ws") {
        unpath(w);
    }
    cap_embedded(c, &mut snap, &SNAPSHOT_LISTS);
    tagged(c, Some(&rev), snap)
}

/// The most entries each list embedded in `/state` and `/snapshot` keeps (0.7.2b caps);
/// the list routes page the rest.
pub const STATE_THREADS_MAX: usize = 200;
pub const STATE_PENDING_MAX: usize = 100;
pub const STATE_NEEDS_MAX: usize = 100;
pub const STATE_LINES_MAX: usize = 50;

/// An embedded list: the object holding it (a JSON pointer, `""` = the body), its key,
/// the most entries it keeps.
type Embedded = (&'static str, &'static str, usize);

const STATE_LISTS: [Embedded; 8] = [
    ("", "threads", STATE_THREADS_MAX),
    ("/queue", "pending", STATE_PENDING_MAX),
    ("/queue", "decided", STATE_PENDING_MAX),
    ("/needs", "open", STATE_NEEDS_MAX),
    ("/needs", "snoozed", STATE_NEEDS_MAX),
    ("/needs", "done_today", STATE_NEEDS_MAX),
    ("", "lines", STATE_LINES_MAX),
    ("", "schedules", usize::MAX),
];

const SNAPSHOT_LISTS: [Embedded; 5] = [
    ("", "pending", STATE_PENDING_MAX),
    ("/needs_you", "open", STATE_NEEDS_MAX),
    ("", "lines", STATE_LINES_MAX),
    ("", "schedules", usize::MAX),
    ("/today", "reservations", usize::MAX),
];

/// Cap the lists embedded in a `/state` or `/snapshot` body (0.7.2b caps). Each list keeps
/// at most its count. Every string over `MAX_FIELD` bytes is clipped (scrubbed first, so no
/// cut splits a secret): in an entry, the entry says `fields_clipped: true` (a clipped
/// queue item or Needs you entry must be fetched from its own route before the phone signs
/// over it); elsewhere, the body says it. Then, while the body as served is over
/// `RESPONSE_CAP` less `ENVELOPE_RESERVE`, the largest list loses its last entry. A cut
/// list says `"<key>_more": true` in the object holding it.
fn cap_embedded(c: &Ctx, body: &mut Value, lists: &[Embedded]) {
    use super::v1::{ENVELOPE_RESERVE, RESPONSE_CAP};
    let scrub = |s: &str| c.app.v1_scrub(s);
    let served = |v: &Value| {
        let mut v = v.clone();
        super::taint::mark(&mut v);
        c.app.v1_scrub(&v.to_string()).len()
    };
    // Take each list out, so the rest of the body is clipped on its own.
    let mut taken: Vec<Option<Vec<Value>>> = lists.iter().map(|(at, key, _)| {
        body.pointer_mut(at).and_then(|p| p.get_mut(*key)).and_then(Value::as_array_mut).map(std::mem::take)
    }).collect();
    if crate::events::clip_fields(body, &scrub) {
        if let Some(o) = body.as_object_mut() {
            o.insert("fields_clipped".into(), json!(true));
        }
    }
    let mut more = vec![false; lists.len()];
    let mut sizes: Vec<Vec<usize>> = vec![];
    for (i, (_, _, max)) in lists.iter().enumerate() {
        let l = taken[i].get_or_insert_with(Vec::new);
        if l.len() > *max {
            l.truncate(*max);
            more[i] = true;
        }
        for e in l.iter_mut() {
            if crate::events::clip_fields(e, &scrub) {
                if let Some(o) = e.as_object_mut() {
                    o.insert("fields_clipped".into(), json!(true));
                }
            }
        }
        sizes.push(l.iter().map(|e| served(e) + 1).collect());
    }
    // Drop from the largest list while the estimate is over. The estimate is an upper
    // bound (each entry as served plus a comma, the rest of the body, room for every
    // `_more` flag); `tagged`'s cap check stays the last guard.
    let limit = RESPONSE_CAP - ENVELOPE_RESERVE;
    let base = served(body) + 24 * lists.len();
    while base + sizes.iter().flatten().sum::<usize>() > limit {
        let Some(i) = (0..lists.len()).filter(|i| !sizes[*i].is_empty()).max_by_key(|i| sizes[*i].iter().sum::<usize>()) else { break };
        sizes[i].pop();
        if let Some(l) = taken[i].as_mut() {
            l.pop();
        }
        more[i] = true;
    }
    for (i, (at, key, _)) in lists.iter().enumerate() {
        let Some(p) = body.pointer_mut(at).and_then(Value::as_object_mut) else { continue };
        if let (Some(l), Some(Value::Array(_))) = (taken[i].take(), p.get(*key)) {
            p.insert((*key).into(), Value::Array(l));
        }
        if more[i] {
            p.insert(format!("{key}_more"), json!(true));
        }
    }
}

/// Threads, queue, Needs you, pauses and schedules in one body, with `rev` (any kind).
fn state(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let s = c.app.state_json_in(&w.path);
    // Needs you of this workspace: the state push's `needs` is the window's current one.
    // Rows as the thread routes serve them (the task list clipped by `v1_plan`).
    let threads: Vec<Value> = s["threads"].as_array().cloned().unwrap_or_default().into_iter().map(served_row).collect();
    let mut body = json!({
        "id": w.id, "name": w.name, "kind": w.kind,
        "orchestrator": served_row(s["orchestrator"].clone()), "threads": threads, "queue": s["queue"],
        "needs": c.app.needs_json(&w.path), "schedules": s["schedules"], "spend": s["spend"],
        "pauses": {"workspace": s["project"]["paused"], "outbound": s["project"]["outbound_paused"]},
        "lines": c.app.lines_in(&w.path),
    });
    unpath_lists(&mut body, &STATE_LISTS);
    cap_embedded(c, &mut body, &STATE_LISTS);
    tagged(c, None, body)
}

/// Always filtered to the client's read workspaces, even with no `ws` (N4).
async fn search(c: &Ctx<'_>) -> R1 {
    let q = c.query.get("q").cloned().unwrap_or_default();
    if q.trim().is_empty() {
        return Err(err(400, "bad_request", "q is required"));
    }
    let limit = c.query.get("limit").and_then(|l| l.parse().ok()).unwrap_or(50usize).clamp(1, 200);
    let want: Option<Vec<String>> = c.query.get("ws").filter(|s| !s.is_empty()).map(|s| s.split(',').map(str::to_string).collect());
    let cl = &c.authed.client;
    let wss: Vec<crate::app::V1Ws> = c.app.v1_workspaces().into_iter()
        .filter(|w| cl.has(&w.id, "read") && want.as_ref().is_none_or(|x| x.contains(&w.id))).collect();
    let app = c.app.clone();
    let out = tokio::task::spawn_blocking(move || {
        let mut hits = vec![];
        let mut truncated = false;
        for w in wss {
            let r = crate::app::search_chats(&app, &w.path, &q, limit);
            truncated |= r["truncated"].as_bool().unwrap_or(false);
            for mut h in r["hits"].as_array().cloned().unwrap_or_default() {
                h["ws"] = json!(w.id);
                hits.push(h);
            }
        }
        hits.sort_by(|a, b| b["ts"].as_f64().unwrap_or(0.0).total_cmp(&a["ts"].as_f64().unwrap_or(0.0)));
        truncated |= hits.len() > limit;
        hits.truncate(limit);
        (hits, truncated)
    }).await.unwrap_or_default();
    let (data, next) = c.page(out.0, usize::MAX)?;
    ok(json!({"q": c.query.get("q"), "data": data, "truncated": out.1, "next_cursor": next}))
}

/// The transcript key of `{t}` in this workspace: `orchestrator` is its orchestrator.
pub(super) fn thread_key(c: &Ctx, w: &crate::app::V1Ws) -> Result<String, Err1> {
    thread_key_in(c.app, w, c.p("t"))
}

/// The transcript key of thread `t` (or the `orchestrator` alias) in workspace `w`.
pub(super) fn thread_key_in(app: &crate::app::App, w: &crate::app::V1Ws, t: &str) -> Result<String, Err1> {
    if t == "orchestrator" {
        return Ok(w.id.clone());
    }
    let st = app.store.lock().unwrap();
    st.in_workspace(&w.path).into_iter().find(|r| r.name == t).map(|r| r.name).ok_or_else(|| err(404, "no_thread", "no thread with that name in this workspace"))
}

/// A thread's row as v1 serves it: the window's row with its task list clipped (`v1_plan`)
/// and no path in it (`unpath`).
pub(super) fn served_row(mut v: Value) -> Value {
    if v.get("plan").is_some() {
        v["plan"] = crate::app::v1_plan(&v["plan"]);
    }
    unpath(&mut v);
    v
}

/// No v1 body carries a filesystem path (the orchestrator's decision, 2026-11-29, as
/// relayed): on one server-made object (a queue item, Needs you entry, question, thread
/// row, message, or a list's holder), a `ws` or `workspace` holding a path becomes that
/// workspace's id, `attachments` become file names, and `drop_dir`, `cwd` and `path` go;
/// the queue item a Needs you entry carries (`queue`) gets the same. Only these fields:
/// agent-written JSON inside the object is never touched.
///
/// A queue item's attachments are names too, from 0.7.3, and `{name, path, …}` objects
/// lose `path`: hash_v 4 hashes the name, not the path (api-design §8 "No PC paths in
/// queue items"). A hash_v 3 item with attachments can't be recomputed without its
/// paths, so v1 refuses to decide it (`old_hash_version`).
pub(super) fn unpath(v: &mut Value) {
    let Value::Object(m) = v else { return };
    for k in ["ws", "workspace"] {
        if let Some(p) = m.get(k).and_then(Value::as_str).filter(|s| s.contains(['\\', '/', ':'])) {
            let id = crate::app::orch_key(p);
            m.insert(k.to_string(), json!(id));
        }
    }
    if let Some(q) = m.get_mut("queue").filter(|q| q.get("payload_hash").is_some()) {
        unpath(q);
    }
    if let Some(Value::Array(a)) = m.get_mut("attachments") {
        for x in a.iter_mut() {
            match x {
                Value::String(s) => *x = json!(crate::queue::attachment_name(s)),
                Value::Object(o) => {
                    o.remove("path");
                }
                _ => {}
            }
        }
    }
    for k in ["drop_dir", "cwd", "path"] {
        m.remove(k);
    }
}

/// `unpath` on every entry of each embedded list of a `/state` or `/snapshot` body, and on
/// each object holding one.
fn unpath_lists(body: &mut Value, lists: &[Embedded]) {
    for (at, key, _) in lists {
        if let Some(holder) = body.pointer_mut(at) {
            unpath(holder);
            if let Some(Value::Array(a)) = holder.get_mut(*key) {
                a.iter_mut().for_each(unpath);
            }
        }
    }
}

fn threads(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let mut data = vec![json!({"name": "orchestrator", "key": w.id, "orchestrator": served_row(c.app.orch_json_in(&w.path))})];
    data.extend(c.app.threads_json_in(&w.path).into_iter().map(served_row));
    let (data, next) = c.page(data, usize::MAX)?;
    ok(json!({"data": data, "next_cursor": next}))
}

fn thread(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let key = thread_key(c, &w)?;
    let page = c.app.hub.page(&key, None, None, 1);
    let info = served_row(if c.p("t") == "orchestrator" {
        c.app.orch_json_in(&w.path)
    } else {
        c.app.threads_json_in(&w.path).into_iter().find(|t| t["name"] == c.p("t")).unwrap_or(Value::Null)
    });
    let plan = info.get("plan").cloned().unwrap_or(json!([]));
    ok(json!({"name": c.p("t"), "thread_epoch": page.epoch, "latest_mid": page.latest, "plan": plan, "thread": info}))
}

fn num(c: &Ctx, k: &str) -> Result<Option<u64>, Err1> {
    match c.query.get(k) {
        None => Ok(None),
        Some(v) => v.parse().map(Some).map_err(|_| err(400, "bad_cursor", format!("{k} must be a message id"))),
    }
}

/// `messages?after=&before=&limit=&epoch=` (§4): by `mid`, never a whole-file scan.
fn messages(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let key = thread_key(c, &w)?;
    let limit = c.query.get("limit").and_then(|l| l.parse().ok()).unwrap_or(50usize).clamp(1, 200);
    let (after, before) = (num(c, "after")?, num(c, "before")?);
    let mut page = c.app.hub.page(&key, after, before, limit);
    if let Some(e) = c.query.get("epoch") {
        if !crate::api::auth::ct_eq(e.as_bytes(), page.epoch.as_bytes()) {
            return Err(err(409, "epoch_changed", format!("this thread was reset or recreated (epoch {}): drop your copy and reload it", page.epoch)));
        }
    }
    let scrub = |s: &str| c.app.v1_scrub(s);
    for m in page.messages.iter_mut() {
        crate::events::tag_origin(m);
        super::v1_media::tag_media(m);
        unpath(m);
        crate::events::clip_message(m, &scrub);
    }
    // `after` pages forward (keep the oldest that fit); otherwise the newest are kept.
    page.messages = c.fit(std::mem::take(&mut page.messages), after.is_none())?;
    let more = match (after, page.messages.last()) {
        (Some(_), Some(m)) => m["mid"].as_u64().unwrap_or(0) < page.latest,
        _ => page.messages.first().and_then(|m| m["mid"].as_u64()).is_some_and(|m| m > 1),
    };
    ok(json!({"thread": c.p("t"), "thread_epoch": page.epoch, "latest_mid": page.latest, "messages": page.messages, "more": more}))
}

/// The most raw bytes of text one `…/messages/{mid}/text` piece holds.
pub const TEXT_PIECE_MAX: usize = 512 * 1024;
/// ... and at most this many once JSON-escaped (a piece of newlines or ANSI colours is
/// shorter, so the body stays under `RESPONSE_CAP`).
pub const TEXT_PIECE_ESCAPED_MAX: usize = 704 * 1024;

/// `…/messages/{mid}/text?offset=`: a message's served text (scrubbed as a whole first,
/// so no piece splits a secret) in pieces of at most `TEXT_PIECE_MAX` bytes from `offset`
/// (bytes into the served text, moved forward to a char boundary).
fn message_text(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let key = thread_key(c, &w)?;
    let mid: u64 = c.p("mid").parse().ok().filter(|m| *m >= 1).ok_or_else(|| err(400, "bad_cursor", "mid must be a message id"))?;
    let page = c.app.hub.page(&key, Some(mid - 1), None, 1);
    let m = page.messages.into_iter().find(|m| m["mid"].as_u64() == Some(mid)).ok_or_else(|| err(404, "no_message", "no message with that mid in this thread"))?;
    let full = crate::events::served_text(m["text"].as_str().unwrap_or(""), &|s: &str| c.app.v1_scrub(s));
    let total = full.len();
    let offset: usize = match c.query.get("offset") {
        None => 0,
        Some(v) => v.parse().ok().filter(|o| *o <= total).ok_or_else(|| err(400, "bad_request", format!("offset must be a byte offset from 0 to {total}")))?,
    };
    use crate::vault::{redact_clip, Cut, Shape};
    let (tail, _) = redact_clip(&full, Shape::AsIs, Cut::LastBytes(total - offset));
    let start = total - tail.len();
    let (piece, whole) = crate::events::text_prefix(&tail, TEXT_PIECE_MAX, TEXT_PIECE_ESCAPED_MAX);
    let next = (!whole).then(|| start + piece.len());
    ok(json!({"mid": mid, "offset": start, "text": piece, "next_offset": next, "total": total}))
}

fn needs(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let mut data = c.app.needs_json(&w.path);
    unpath(&mut data);
    // One cursor over the three lists in order; each page holds the part of each that fits.
    const LISTS: [&str; 3] = ["open", "snoozed", "done_today"];
    let mut all = vec![];
    for list in LISTS {
        for mut e in data[list].as_array().cloned().unwrap_or_default() {
            // Hashed entry text is served whole; an entry too long for the phone says so.
            crate::app::mark_too_long(&mut e, &|s: &str| c.app.v1_scrub(s));
            unpath(&mut e);
            all.push(json!({"list": list, "e": e}));
        }
    }
    let (page, next) = c.page(all, usize::MAX)?;
    for list in LISTS {
        data[list] = json!(page.iter().filter(|x| x["list"] == list).map(|x| x["e"].clone()).collect::<Vec<_>>());
    }
    ok(json!({"data": data, "next_cursor": next}))
}

/// The open entries of every workspace the client reads, each with its `ws`.
fn needs_all(c: &Ctx) -> R1 {
    let cl = &c.authed.client;
    let mut data = vec![];
    for w in c.app.v1_workspaces().into_iter().filter(|w| cl.has(&w.id, "read")) {
        let n = c.app.needs_json(&w.path);
        for mut e in n["open"].as_array().cloned().unwrap_or_default() {
            crate::app::mark_too_long(&mut e, &|s: &str| c.app.v1_scrub(s));
            unpath(&mut e);
            e["ws"] = json!(w.id);
            data.push(e);
        }
    }
    let (data, next) = c.page(data, usize::MAX)?;
    ok(json!({"data": data, "next_cursor": next}))
}

/// All of a workspace's queue items (pending first, newest first), each one too large for
/// the phone marked `too_large` (0.7.2b caps).
fn queue_items(c: &Ctx, w: &crate::app::V1Ws) -> Vec<Value> {
    let q = c.app.queue_json(&w.path);
    let mut out: Vec<Value> = q["pending"].as_array().cloned().unwrap_or_default();
    out.extend(q["decided"].as_array().cloned().unwrap_or_default());
    let scrub = |s: &str| c.app.v1_scrub(s);
    crate::app::mark_too_large_items(c.app, &w.path, &mut out, &scrub);
    out.iter_mut().for_each(unpath);
    out
}

/// `?status=&limit=&cursor=` (§2: `{data, next_cursor}`; the cursor is an offset).
fn queue(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let mut items = queue_items(c, &w);
    if let Some(s) = c.query.get("status").filter(|s| !s.is_empty()) {
        items.retain(|i| i["status"].as_str() == Some(s));
    }
    let limit = c.query.get("limit").and_then(|l| l.parse().ok()).unwrap_or(50usize).clamp(1, 200);
    let (page, next) = c.page(items, limit)?;
    ok(json!({"data": page, "next_cursor": next}))
}

/// One item, with ETag = its payload_hash.
fn queue_item(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let item = queue_items(c, &w).into_iter().find(|i| i["id"] == c.p("item")).ok_or_else(|| err(404, "no_item", "no such item in this workspace"))?;
    // The ETag covers the whole item (status, revision), not only payload_hash, so a
    // decision never answers a stale 304; payload_hash stays a field.
    tagged(c, None, item)
}

/// A pending item's attachment: `?size=thumb` (default; JPEG, at most 512 px) or `full`
/// (0.7.2b: in one range of at most 768 KiB, `v1_media::serve_range`), opened with media's
/// handle checks (`v1_media::open_attachment`, review-072b2-s2b LOW 1).
async fn attachment(c: &Ctx<'_>) -> R1 {
    let w = c.ws(Scope::Read)?;
    let path = c.app.feed_attachment(&w.path, c.p("item"), c.p("name")).ok_or_else(|| err(404, "no_attachment", "no such attachment"))?;
    let full = c.query.get("size").is_some_and(|s| s == "full");
    let range = c.headers.get(header::RANGE).map(|v| v.to_str().map(str::to_string).unwrap_or_else(|_| "?".into()));
    let app = c.app.clone();
    let (app_dirs, own) = super::v1_media::served_dirs(c.app);
    let r = tokio::task::spawn_blocking(move || {
        let f = super::v1_media::open_attachment(&path, &app_dirs, &own).ok_or_else(|| err(404, "no_attachment", "no such attachment"))?;
        if full { super::v1_media::serve_range(&app.v1.media, &f, range.as_deref()) } else { super::v1_media::thumb(&f) }
    }).await.map_err(|_| err(404, "no_attachment", "no such attachment"))??;
    Ok(Reply::Raw(r))
}

fn pauses(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Status)?;
    let (paused, outbound) = {
        let st = c.app.store.lock().unwrap();
        st.notes(&w.path).map(|n| (n.paused, n.outbound_paused)).unwrap_or_default()
    };
    let mut body = json!({"workspace": paused, "outbound": outbound, "outbound_all": w.kind == "business" && c.app.outbound_paused_all()});
    body["rev"] = json!(rev_of(&body));
    ok(body)
}

/// Status gets the percentages only; a `"*"` read grant gets everything.
fn usage(c: &Ctx) -> R1 {
    let cl = &c.authed.client;
    if cl.grants.is_empty() {
        return Err(err(403, "missing_scope", "this client holds no scope"));
    }
    let plan = c.app.store.lock().unwrap().plan_usage.clone();
    if cl.reads_all() {
        ok(json!({"plan_usage": plan, "usage": c.app.v1_usage_json()}))
    } else {
        ok(json!({"plan_usage": usage_pct(plan.as_ref().unwrap_or(&Value::Null))}))
    }
}

fn money(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let mut m = c.app.money_json(&w.path);
    let all = m["lines"].as_array().cloned().unwrap_or_default();
    let (lines, next) = c.page(all, usize::MAX)?;
    m["lines"] = json!(lines);
    m["next_cursor"] = next;
    ok(m)
}

fn lines(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let all = c.app.lines_in(&w.path).into_iter().map(|l| json!(l)).collect();
    let (data, next) = c.page(all, usize::MAX)?;
    ok(json!({"data": data, "next_cursor": next}))
}

fn budget(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let (caps, spend) = c.app.budget(&w.path);
    ok(json!({"caps": {"day": caps.day, "week": caps.week}, "spend": {"day": spend.day, "week": spend.week}}))
}

fn schedules(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    let all = c.app.schedules_json(&w.path).as_array().cloned().unwrap_or_default();
    let (data, next) = c.page(all, usize::MAX)?;
    ok(json!({"data": data, "next_cursor": next}))
}

fn notes(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    ok(json!({"notes": c.app.v1_notes(&w.path)}))
}

/// The lessons about the user: a `"*"` read grant (they apply to every workspace).
fn lessons(c: &Ctx) -> R1 {
    need_star_read(c)?;
    ok(c.app.v1_lessons())
}

/// Settings, `"*"` read only; secrets and the API key as presence only.
fn settings(c: &Ctx) -> R1 {
    need_star_read(c)?;
    let mut s = c.app.settings_json();
    // App-wide only: the window's current workspace's fields aren't the client's business
    // (v1 never uses the window's workspace, §3).
    if let Value::Object(m) = &mut s {
        m.remove("permission");
        m.insert("usage".into(), c.app.v1_usage_json());
    }
    scrub_secrets(&mut s);
    ok(s)
}

fn need_star_read(c: &Ctx) -> Result<(), Err1> {
    if c.authed.client.reads_all() {
        Ok(())
    } else {
        Err(err(403, "missing_scope", "this needs read for all workspaces (\"*\")"))
    }
}

/// Any field that looks like a key or secret becomes a presence flag.
fn scrub_secrets(v: &mut Value) {
    if let Value::Object(m) = v {
        for (k, x) in m.iter_mut() {
            let lk = k.to_lowercase();
            if (lk.contains("key") || lk.contains("secret") || lk.contains("token") || lk.contains("password")) && !x.is_boolean() {
                let set = match x {
                    Value::String(s) => !s.trim().is_empty(),
                    Value::Null => false,
                    _ => true,
                };
                *x = json!({"set": set});
            } else {
                scrub_secrets(x);
            }
        }
    } else if let Value::Array(a) = v {
        a.iter_mut().for_each(scrub_secrets);
    }
}

fn busy(c: &Ctx) -> R1 {
    if c.authed.client.grants.is_empty() {
        return Err(err(403, "missing_scope", "this client holds no scope"));
    }
    ok(c.app.busy_state_json())
}

fn digests(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Status)?;
    let mut d = c.app.digest_json(&w.path);
    // Status gets the times and counts, not the held texts.
    if !c.authed.client.has(&w.id, "read") {
        if let Value::Object(m) = &mut d {
            m.remove("held_items");
        }
    }
    ok(d)
}

// ---- 0.7.3 QR pairing: GET and POST /api/v1/pairing (§1.3.1). Pre-auth, loopback, and
// ---- grants nothing: a bundle held here still needs the native Allow to enrol.

/// The largest pairing body.
pub const PAIRING_BODY_CAP: usize = 4 * 1024;

/// The body: the v1 bundle and nothing else.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PairingBody {
    bundle: super::clients::Bundle,
}

/// The pairing routes, reached only by v1.rs's exact match of method and path. They take no
/// credential: any `Authorization`, `Orch-Intent`, shared token, MCP secret or query is
/// refused unread.
pub async fn pairing(app: &std::sync::Arc<crate::app::App>, rid: &str, req: axum::extract::Request) -> axum::response::Response {
    use super::v1::err_response;
    use crate::app::PairAnswer;
    let h = req.headers();
    let credential = [header::AUTHORIZATION.as_str(), "orch-intent", "x-orch-token", crate::app::MCP_SECRET_HEADER].iter().any(|k| h.contains_key(*k));
    if credential || req.uri().query().is_some() {
        return err_response(err(401, "bad_auth_header", "the pairing route takes no credentials"), rid);
    }
    if req.method() == axum::http::Method::GET {
        let install_id = app.store.lock().unwrap().install_id.clone();
        return (StatusCode::OK, axum::Json(json!({"install_id": install_id}))).into_response();
    }
    // The strict parse first (cheap, at most 4 KiB), then a pop-check slot.
    let Ok(body) = axum::body::to_bytes(req.into_body(), PAIRING_BODY_CAP).await else {
        return err_response(err(400, "bad_request", format!("the body is larger than {PAIRING_BODY_CAP} bytes")), rid);
    };
    // `{"bundle": {…}}` only: serde would also read these structs from JSON arrays, so the body
    // and the bundle must be objects first (redteam-073b LOW 1; paste pairing is unchanged).
    let parsed = serde_json::from_slice::<serde_json::Value>(&body).map_err(|e| e.to_string()).and_then(|v| {
        if v.is_object() && v.get("bundle").is_none_or(|b| b.is_object()) {
            serde_json::from_value::<PairingBody>(v).map_err(|e| e.to_string())
        } else {
            Err("the body is {\"bundle\": {…}}, objects only".into())
        }
    });
    let b = match parsed {
        Ok(b) => b.bundle,
        Err(e) => return err_response(err(400, "bad_request", format!("bad body: {e}")), rid),
    };
    if let Err(e) = super::clients::precheck(&b) {
        return err_response(err(400, "bad_request", e), rid);
    }
    let wait = std::time::Duration::from_millis(crate::app::QR_SLOT_WAIT_MS);
    let Ok(Ok(_slot)) = tokio::time::timeout(wait, app.v1.qr_slots.acquire()).await else {
        let mut e = err(503, "busy", "pairing checks are busy: try again");
        e.retry_after = Some(1);
        return err_response(e, rid);
    };
    match app.pairing_answer(&b) {
        PairAnswer::Held => (StatusCode::ACCEPTED, axum::Json(json!({"state": "waiting"}))).into_response(),
        PairAnswer::State(state, client) => {
            let mut v = json!({"state": state});
            if let Some(c) = client {
                v["client"] = json!(c);
            }
            (StatusCode::OK, axum::Json(v)).into_response()
        }
        PairAnswer::Contested => err_response(err(409, "offer_contested", "a second device used this code: the pairing was cancelled"), rid),
        PairAnswer::Gone => err_response(err(410, "offer_gone", "no pairing is waiting for this code"), rid),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_secrets_become_presence() {
        let mut v = json!({"api_key": "sk-x", "theme": "dark", "nested": {"bot_token": ""}, "api_key_set": true});
        scrub_secrets(&mut v);
        assert_eq!(v["api_key"], json!({"set": true}));
        assert_eq!(v["nested"]["bot_token"], json!({"set": false}));
        assert_eq!(v["theme"], "dark");
        assert_eq!(v["api_key_set"], true);
    }
}
