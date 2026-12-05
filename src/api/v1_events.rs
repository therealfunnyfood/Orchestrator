//! `GET /api/v1/events?ws=&types=` (design §3.9): live events only, no replay. Each line on
//! the hub is shown to this client only if its grants allow, with text removed for a
//! status-only grant, and redacted when sent.

use super::clients::Client;
use super::v1::{Ctx, Reply, R1};
use crate::app::App;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::IntoResponse;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;

/// The counter events a status-only client gets, without their text (S9).
const COUNTERS: [&str; 5] = ["needs_you", "needs_you_changed", "pause_changed", "kill_switch", "busy_changed"];

/// The longest a stream stays open; the client reconnects and resumes (§4).
pub(super) const MAX_LIFETIME_S: f64 = 24.0 * 3600.0;
/// How often a quiet stream rechecks that its client is still paired.
const RECHECK_S: u64 = 15;

/// Counts an open stream for the hub (so `message_created` is only worked out when needed)
/// and holds the client's stream slot (S4).
struct Sub(Arc<App>, String);

impl Drop for Sub {
    fn drop(&mut self) {
        self.0.hub.v1_subs.fetch_sub(1, Ordering::Relaxed);
        self.0.v1.stream_close(&self.1);
    }
}

/// What this client may see of one hub line: (event name, data), or None.
/// The type filter (`?types=`) is applied later, by `wanted`, after the stream's scrubber
/// has seen the event: a filtered-out `turn_ended` must still flush its turn (C5).
pub fn visible(app: &App, c: &Client, line: &str, want_ws: &Option<Vec<String>>) -> Option<(String, Value)> {
    let v: Value = serde_json::from_str(line).ok()?;
    let kind = v.get("kind").and_then(Value::as_str)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    // An unknown thread's events are dropped (never shown as the window's workspace's).
    let ws_of_thread = |t: &str| app.ws_of_known(t).map(|w| crate::app::orch_key(&w));
    // Routes address a workspace's orchestrator by the alias `orchestrator` (§3.3).
    let alias = |t: &str| if t.starts_with(crate::app::ORCHESTRATOR) { crate::app::ORCHESTRATOR.to_string() } else { t.to_string() };
    let (name, ws, mut data) = match kind {
        "business" => (s("event")?, s("ws"), v.clone()),
        // 0.8.0: a pipeline's board changed. The hub names the workspace by its path; the
        // phone gets its v1 id (no such workspace: dropped) and the pipeline id, nothing else.
        "pipeline" => {
            let path = s("workspace")?;
            let id = app.v1_workspaces().into_iter().find(|w| crate::store::same_path(&w.path, &path))?.id;
            (String::from("pipeline_changed"), Some(id), json!({"id": s("id")?}))
        }
        "delta" => {
            let t = s("thread")?;
            v.get("turn_id")?;
            (String::from("turn_delta"), Some(ws_of_thread(&t)?), json!({"thread": alias(&t), "turn_id": v["turn_id"], "part": v["part"], "n": v["n"], "text": v["text"]}))
        }
        "v1" => {
            let ev = s("event")?;
            match ev.as_str() {
                // Every client learns a client was paired (§1.3).
                "client_enrolled" => return Some((ev, json!({"name": v["name"], "fp": v["fp"]}))),
                "client_revoked" if s("client").as_deref() == Some(c.id.as_str()) => return Some((ev, json!({"client": c.id}))),
                "message_created" | "turn_ended" | "plan_changed" => {
                    let t = s("thread")?;
                    let mut d = v.clone();
                    if let Value::Object(m) = &mut d {
                        m.remove("kind");
                        m.remove("event");
                        m.insert("thread".into(), json!(alias(&t)));
                    }
                    (ev, Some(ws_of_thread(&t)?), d)
                }
                _ => (ev, None, v.clone()),
            }
        }
        _ => return None,
    };
    match &ws {
        Some(w) => {
            if want_ws.as_ref().is_some_and(|x| !x.contains(w)) {
                return None;
            }
            // Every workspace event says which workspace it's from: `thread: "orchestrator"`
            // alone doesn't, so one stream over two workspaces would mix chats (C4).
            if let Value::Object(m) = &mut data {
                m.entry("ws").or_insert_with(|| json!(w));
            }
            if !c.has(w, "read") {
                if !(c.sees(w) && COUNTERS.contains(&name.as_str())) {
                    return None;
                }
                data = if name == "kill_switch" {
                    json!({"ws": w, "paused": v["paused"], "by": v["by"], "via": v["via"], "scope": v["scope"]})
                } else {
                    strip_text(data)
                };
            }
        }
        // No workspace: `"*"` read clients only.
        None => {
            if !c.reads_all() {
                return None;
            }
        }
    }
    Some((name, data))
}

/// Whether the client's `?types=` list asks for this event. `client_revoked` always goes
/// out: the stream closes after it.
pub fn wanted(want_types: &Option<Vec<String>>, name: &str) -> bool {
    name == "client_revoked" || want_types.as_ref().is_none_or(|t| t.iter().any(|x| x == name))
}

fn strip_text(mut v: Value) -> Value {
    if let Value::Object(m) = &mut v {
        m.retain(|k, _| !matches!(k.as_str(), "text" | "title" | "body" | "tldr" | "details" | "why" | "note" | "reason"));
    }
    v
}

/// Redaction across the chunks of a streamed turn (external review C5), for one v1 event
/// stream: the stream's `events::TurnScrub` (the same scrubber the window's /ws feed uses,
/// review-072s2a MED 4), with v1's redaction, the turn's `part` and the stream's log.
/// Each delta's text is scrubbed together with the unsent tail of the turn's earlier
/// deltas, and the last `longest secret - 1` bytes are held back, so a secret split across
/// two deltas is still whole when it's scrubbed. The held text goes out with the next
/// delta, or as a final delta just before `turn_ended`.
///
/// Fails closed: a turn's deltas are sent only while this stream has seen every one of
/// them, from `n = 1` on with no gap. A turn joined mid-way, one with a gap (a lag, or a
/// grant lost and regained), and one evicted to keep the map bounded send no more deltas
/// until they end; their held text is dropped, never sent without its context. The turn's
/// whole text is still in `message_created` and the page.
#[derive(Default)]
pub struct DeltaScrub(crate::events::TurnScrub);

impl DeltaScrub {
    /// The text to send for delta `n` of a turn (possibly shorter; never part of a secret),
    /// or None: drop it, because this stream missed some of the turn's earlier deltas.
    #[allow(clippy::too_many_arguments)]
    pub fn push(&mut self, app: &App, ws: &str, thread: &str, turn: &str, part: u64, n: u64, text: &str) -> Option<String> {
        let hold = app.v1_secret_max_len().saturating_sub(1);
        let out = self.0.push_part(ws, thread, turn, part, n, text, hold, |s| app.v1_scrub(s));
        self.log_notes(app);
        out
    }

    /// At `turn_ended`: the held text as a last delta's (`part`, `n`, text), `n` one past
    /// the last, in the last part.
    pub fn flush(&mut self, app: &App, ws: &str, thread: &str, turn: &str) -> Option<(u64, u64, String)> {
        self.0.end(ws, thread, turn, |s| app.v1_scrub(s))
    }

    /// The stream lagged: every open turn may have lost deltas, so none sends more.
    pub fn lagged(&mut self, app: &App) {
        self.0.lagged();
        self.log_notes(app);
    }

    fn log_notes(&mut self, app: &App) {
        for note in self.0.take_notes() {
            crate::config::log_line(&app.paths.data_dir, &format!("v1 events: {note}"));
        }
    }
}

/// The most bytes one event's `data` takes once scrubbed (review-072b2-s2b MED 3): the
/// response cap, under the companion app's 1 MiB frame. Fields are clipped first (`frame`), so only an
/// event with very many fields can reach it.
pub const EVENT_MAX: usize = super::v1::RESPONSE_CAP;

/// One event as it goes out (review-072b2-s2b MED 3). The queue item an `item_created`
/// carries is marked `too_large` when it's too large for the phone, as the list marks it;
/// every string over 8,000 bytes, at any depth, is clipped (scrubbed first, then
/// `events::clip_fields`) with `fields_clipped: true` on the event; then the tainted lists
/// (`message_created`'s origin and tainted are the server's own, from the stored kind and
/// sender) and v1's redaction. An event still over `EVENT_MAX` is never sent cut short:
/// `resync` goes instead (the client reloads its snapshots), and the log says so.
fn frame(app: &App, n: u64, name: &str, mut data: Value) -> Event {
    bound(app, name, &mut data);
    if name == "item_created" {
        if let Some(item) = data.get_mut("item").filter(|i| i.is_object()) {
            // No PC path in the item, as on the GET routes (0.7.3).
            super::v1_routes::unpath(item);
        }
    }
    super::taint::mark_with(&mut data, if name == "message_created" { &[""] } else { &[] });
    let out = app.v1_scrub(&data.to_string());
    if over_cap(app, "v1 events", name, &out) {
        return Event::default().id(n.to_string()).event("resync").data(r#"{"event":"resync"}"#);
    }
    Event::default().id(n.to_string()).event(name).data(out)
}

/// The size bound every event stream shares, v1's and (0.7.3) the legacy business feed's:
/// an `item_created` item too large for the phone is marked `too_large` with its strings
/// clipped, and every string over 8,000 bytes at any depth is scrubbed and clipped, with
/// `fields_clipped: true` on the event. Each stream then sends `resync` instead of an
/// event still over `EVENT_MAX` (`over_cap`).
pub fn bound(app: &App, name: &str, data: &mut Value) {
    let scrub = |s: &str| app.v1_scrub(s);
    if name == "item_created" {
        if let Some(item) = data.get_mut("item").filter(|i| i.is_object()) {
            crate::app::mark_too_large_event_item(app, item, &scrub);
        }
    }
    if crate::events::clip_fields(data, &scrub) {
        if let Value::Object(m) = data {
            m.insert("fields_clipped".into(), json!(true));
        }
    }
}

/// Is an event's `data` over `EVENT_MAX`? Then it's logged (`stream` names the stream)
/// and the caller sends `resync` instead, never the event cut short.
pub fn over_cap(app: &App, stream: &str, name: &str, out: &str) -> bool {
    if out.len() <= EVENT_MAX {
        return false;
    }
    crate::config::log_line(&app.paths.data_dir, &format!("{stream}: a {name} event was {} bytes once clipped, over the {EVENT_MAX}-byte cap; sent resync", out.len()));
    true
}

pub fn events(c: &Ctx) -> R1 {
    let list = |k: &str| c.query.get(k).filter(|s| !s.is_empty()).map(|s| s.split(',').map(str::to_string).collect::<Vec<_>>());
    let (want_ws, want_types) = (list("ws"), list("types"));
    let app = c.app.clone();
    let client = c.authed.client.clone();
    if !app.v1.stream_open(&client.id) {
        let mut e = super::v1::err(429, "too_many_streams", format!(
            "at most {} event streams per client and {} in all: close one first",
            crate::app::STREAMS_PER_CLIENT, crate::app::STREAMS_TOTAL
        ));
        e.retry_after = Some(60);
        return Err(e);
    }
    let rx = app.hub.tx.subscribe();
    app.hub.v1_subs.fetch_add(1, Ordering::Relaxed);
    let sub = Sub(app.clone(), client.id.clone());
    let started = crate::store::now();
    let state = (rx, sub, client, want_ws, want_types, 0u64, false, DeltaScrub::default(), std::collections::VecDeque::<Event>::new());
    let stream = futures_util::stream::unfold(state, move |(mut rx, sub, client, ws, types, mut n, done, mut scrub, mut ready)| async move {
        if let Some(ev) = ready.pop_front() {
            return Some((Ok::<Event, std::convert::Infallible>(ev), (rx, sub, client, ws, types, n, done, scrub, ready)));
        }
        if done {
            return None;
        }
        loop {
            if crate::store::now() - started > MAX_LIFETIME_S {
                return None;
            }
            // A revoked or unverified client's stream says so and closes, checked on every
            // event and at least every RECHECK_S when nothing happens (S4).
            if !sub.0.v1_client_live(&client.id) {
                n += 1;
                let ev = Event::default().id(n.to_string()).event("client_revoked").data(json!({"client": client.id}).to_string());
                return Some((Ok::<Event, std::convert::Infallible>(ev), (rx, sub, client, ws, types, n, true, scrub, ready)));
            }
            let got = match tokio::time::timeout(std::time::Duration::from_secs(RECHECK_S), rx.recv()).await {
                Ok(r) => r,
                Err(_) => continue,
            };
            match got {
                Ok(line) => {
                    // The client as it is now: Edit access takes a grant away at once, not
                    // at the stream's next open.
                    let live = sub.0.v1_client_now(&client.id);
                    let Some((name, mut data)) = visible(&sub.0, live.as_ref().unwrap_or(&client), &line, &ws) else { continue };
                    if name != "client_revoked" && live.is_none() {
                        continue;
                    }
                    // The scrubber sees every delta and turn_ended the client may see, before
                    // the type filter, so a filtered-out turn_ended still flushes (C5).
                    let f = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("").to_string();
                    let (dws, thread, turn) = (f("ws"), f("thread"), f("turn_id"));
                    if name == "turn_delta" {
                        let Some(dn) = data.get("n").and_then(Value::as_u64) else { continue };
                        let part = data.get("part").and_then(Value::as_u64).unwrap_or(1);
                        match scrub.push(&sub.0, &dws, &thread, &turn, part, dn, &f("text")) {
                            Some(text) => data["text"] = json!(text),
                            None => continue,
                        }
                    }
                    if name == "turn_ended" {
                        if let Some((lp, ln, text)) = scrub.flush(&sub.0, &dws, &thread, &turn).filter(|_| wanted(&types, "turn_delta")) {
                            n += 1;
                            let last = json!({"ws": dws, "thread": thread, "turn_id": turn, "part": lp, "n": ln, "text": text});
                            ready.push_back(frame(&sub.0, n, "turn_delta", last));
                        }
                    }
                    if wanted(&types, &name) {
                        n += 1;
                        let close = name == "client_revoked";
                        ready.push_back(frame(&sub.0, n, &name, data));
                        let ev = ready.pop_front().unwrap();
                        return Some((Ok(ev), (rx, sub, client, ws, types, n, close, scrub, ready)));
                    }
                    if let Some(ev) = ready.pop_front() {
                        return Some((Ok(ev), (rx, sub, client, ws, types, n, false, scrub, ready)));
                    }
                }
                // Missed events: reload the snapshots and resume by mid (§4). The turns open
                // now lost deltas, so they send no more (C5, fail closed).
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    scrub.lagged(&sub.0);
                    n += 1;
                    let ev = Event::default().id(n.to_string()).event("resync").data(r#"{"event":"resync"}"#);
                    return Some((Ok(ev), (rx, sub, client, ws, types, n, false, scrub, ready)));
                }
                Err(_) => return None,
            }
        }
    });
    Ok(Reply::Raw(Sse::new(stream).keep_alive(KeepAlive::default()).into_response()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// C4: an orchestrator's chat events carry their workspace, so a stream over two
    /// workspaces doesn't mix them.
    #[tokio::test]
    async fn orchestrator_events_carry_their_workspace() {
        let t = super::super::v1_tests::serve("ev-ws").await;
        let c = t.pair(61, &[(&t.a.1, &["read"]), (&t.b.1, &["read"])], false);
        let client = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().clone();
        for (path, id) in [&t.a, &t.b] {
            let key = crate::app::orch_key(path);
            for line in [
                json!({"kind": "delta", "thread": key, "turn_id": "t-1", "n": 1, "text": "hi"}),
                json!({"kind": "v1", "event": "message_created", "thread": key, "mid": 3, "turn_id": "t-1", "origin": "you"}),
                json!({"kind": "v1", "event": "turn_ended", "thread": key, "turn_id": "t-1"}),
            ] {
                let (name, d) = visible(&t.app, &client, &line.to_string(), &None).unwrap();
                assert_eq!((d["thread"].as_str(), d["ws"].as_str()), (Some("orchestrator"), Some(id.as_str())), "{name}");
            }
        }
    }

    /// C5: a secret split across two deltas never goes out in clear, and nothing else is
    /// lost: the concatenated text is the redacted whole. Mutation-checked: with no
    /// held-back tail, this fails.
    #[tokio::test]
    async fn a_secret_split_across_deltas_is_redacted() {
        let t = super::super::v1_tests::serve("ev-c5").await;
        let secret = t.app.token.clone();
        assert!(secret.len() >= 16);
        let ws = t.a.1.clone();
        let whole = format!("before {secret} after");
        for split in [7, 8, 7 + secret.len() / 2, 7 + secret.len() - 1] {
            let mut sc = DeltaScrub::default();
            let mut out = String::new();
            let (a, b) = whole.split_at(split);
            for (n, part) in [(1u64, a), (2, b)] {
                out.push_str(&sc.push(&t.app, &ws, "orchestrator", "t-1", 1, n, part).unwrap());
            }
            if let Some((_, n, l)) = sc.flush(&t.app, &ws, "orchestrator", "t-1") {
                assert_eq!(n, 3);
                out.push_str(&l);
            }
            assert!(!out.contains(&secret[..secret.len() / 2]), "part of the secret went out in clear at split {split}: {out}");
            assert_eq!(out, "before [redacted] after", "split {split}");
        }
    }

    /// LOW 1 (review-072-sse): after the stream lags, a turn that was open sends no more
    /// deltas and flushes nothing (its held text may be a secret's start), while a turn
    /// that starts after the lag streams as usual.
    #[tokio::test]
    async fn after_a_lag_open_turns_send_nothing_more() {
        let t = super::super::v1_tests::serve("ev-lag").await;
        let (ws, tok) = (t.a.1.clone(), t.app.token.clone());
        let mut sc = DeltaScrub::default();
        assert_eq!(sc.push(&t.app, &ws, "orchestrator", "t-1", 1, 1, &format!("before {}", &tok[..20])).as_deref(), Some(""));
        sc.lagged(&t.app);
        assert_eq!(sc.push(&t.app, &ws, "orchestrator", "t-1", 1, 2, &format!("{} after {}", &tok[20..], "y".repeat(60))), None);
        assert_eq!(sc.flush(&t.app, &ws, "orchestrator", "t-1"), None);
        assert_eq!(sc.push(&t.app, &ws, "orchestrator", "t-2", 1, 1, "new turn"), Some(String::new()));
        assert_eq!(sc.flush(&t.app, &ws, "orchestrator", "t-2"), Some((1, 2, "new turn".to_string())));
    }

    /// C6: a turn with two assistant messages streams `part` 1 then 2, with `n` still
    /// rising across them, and every delta says its workspace. What part 1 still held
    /// back isn't sent in part 2's bubble (the stored message has it), and a secret split
    /// across the boundary still never goes out in clear.
    #[tokio::test]
    async fn deltas_carry_their_part_and_n_keeps_rising() {
        let t = super::super::v1_tests::serve("ev-part").await;
        let c = t.pair(62, &[(&t.a.1, &["read"])], false);
        let client = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().clone();
        let key = crate::app::orch_key(&t.a.0);
        let mut rx = t.app.hub.tx.subscribe();
        t.app.hub.turn_start(&key, "t-parts-1");
        let ev = |ty: &str, text: &str| if ty == "message_start" {
            json!({"type": "stream_event", "event": {"type": "message_start"}})
        } else {
            json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"text": text}}})
        };
        for (ty, text) in [("message_start", ""), ("d", "one "), ("d", "two"), ("message_start", ""), ("d", "three")] {
            t.app.hub.translate(&key, &ev(ty, text));
        }
        let mut got = vec![];
        while let Ok(line) = rx.try_recv() {
            if let Some((name, d)) = visible(&t.app, &client, &line, &None) {
                if name == "turn_delta" {
                    got.push((d["part"].as_u64().unwrap(), d["n"].as_u64().unwrap(), d["ws"].as_str().unwrap().to_string()));
                }
            }
        }
        let ws = t.a.1.clone();
        assert_eq!(got, vec![(1, 1, ws.clone()), (1, 2, ws.clone()), (2, 3, ws.clone())]);
        // The stream's scrubber: part 2's bubble gets only part 2's text.
        let tok = t.app.token.clone();
        let mut sc = DeltaScrub::default();
        let p1 = sc.push(&t.app, &ws, "orchestrator", "t-1", 1, 1, &format!("first {}", &tok[..10])).unwrap();
        let p2 = sc.push(&t.app, &ws, "orchestrator", "t-1", 2, 2, &format!("{} second", &tok[10..])).unwrap();
        let (lp, ln, tail) = sc.flush(&t.app, &ws, "orchestrator", "t-1").unwrap_or((2, 3, String::new()));
        let all = format!("{p1}|{p2}{tail}");
        assert!(!all.contains(&tok[..8]) && !all.contains(&tok[10..18]), "part of the secret went out: {all}");
        // Part 2's bubble is p2 and the flushed tail (sent in part 2): neither has part 1's text.
        assert!(!format!("{p2}{tail}").contains("first"), "part 1's text in part 2's bubble: {p2}|{tail}");
        assert_eq!((lp, ln), (2, 3));
        assert!(format!("{p2}{tail}").ends_with(" second"), "{p2}{tail}");
    }
}
