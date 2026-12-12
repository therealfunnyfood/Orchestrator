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

/// One hub line in, the events (name, data) this v1 stream sends for it, in order, before
/// `frame`. The hub already scrubbed every delta (its stream sink holds back a secret split
/// across deltas, with the union set v1 redacts with); this applies the stream's gap rule
/// (`scrub::GapTrack`, external review C5): a turn's deltas go out only while this stream
/// has seen every one from n = 1, and the producer's flush (held text, sent just before
/// `turn_ended`) only if it's the next one. A turn joined mid-way, gapped (a lag, or a grant
/// lost and regained so `visible` hid some deltas), or evicted sends nothing more. The
/// tracker sees every delta and flush the client may see, before the type filter.
pub fn v1_line(app: &App, client: &Client, live: bool, line: &str, want_ws: &Option<Vec<String>>, types: &Option<Vec<String>>, track: &mut crate::scrub::GapTrack) -> Vec<(String, Value)> {
    let Some((name, data)) = visible(app, client, line, want_ws) else { return vec![] };
    // A client gone or unverified gets only its own revocation (and nothing is tracked).
    if !live && name != "client_revoked" {
        return vec![];
    }
    let f = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (dws, thread, turn) = (f("ws"), f("thread"), f("turn_id"));
    if name == "turn_delta" {
        let Some(n) = data.get("n").and_then(Value::as_u64) else { return vec![] };
        let part = data.get("part").and_then(Value::as_u64).unwrap_or(1);
        // `visible` strips `flush`: read it from the hub line.
        let flush = serde_json::from_str::<Value>(line).ok().and_then(|v| v.get("flush").and_then(Value::as_bool)) == Some(true);
        let ok = if flush { track.flush(&dws, &thread, &turn, part, n) } else { track.delta(&dws, &thread, &turn, part, n) };
        log_notes(app, track);
        if !ok {
            return vec![];
        }
    }
    if name == "turn_ended" {
        track.end(&dws, &thread, &turn);
    }
    if wanted(types, &name) { vec![(name, data)] } else { vec![] }
}

fn log_notes(app: &App, track: &mut crate::scrub::GapTrack) {
    for note in track.take_notes() {
        crate::config::log_line(&app.paths.data_dir, &format!("v1 events: {note}"));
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
    let rx = app.hub.subscribe_all();
    app.hub.v1_subs.fetch_add(1, Ordering::Relaxed);
    let sub = Sub(app.clone(), client.id.clone());
    let started = crate::store::now();
    let state = (rx, sub, client, want_ws, want_types, 0u64, false, crate::scrub::GapTrack::default(), std::collections::VecDeque::<Event>::new());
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
                    let out = v1_line(&sub.0, live.as_ref().unwrap_or(&client), live.is_some(), &line, &ws, &types, &mut scrub);
                    let mut close = false;
                    for (name, data) in out {
                        n += 1;
                        close |= name == "client_revoked";
                        ready.push_back(frame(&sub.0, n, &name, data));
                    }
                    if let Some(ev) = ready.pop_front() {
                        return Some((Ok(ev), (rx, sub, client, ws, types, n, close, scrub, ready)));
                    }
                }
                // Missed events: reload the snapshots and resume by mid (§4). The turns open
                // now lost deltas, so they send no more (C5, fail closed).
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    scrub.lagged();
                    log_notes(&sub.0, &mut scrub);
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

    /// The real path for the tests below: the hub's producer (`translate`, `turn_end`) puts
    /// scrubbed lines on the bus, and this stream's `v1_line` decides what goes out.
    fn drain(app: &App, client: &Client, rx: &mut tokio::sync::broadcast::Receiver<String>, track: &mut crate::scrub::GapTrack) -> Vec<(String, Value)> {
        let mut out = vec![];
        while let Ok(line) = rx.try_recv() {
            out.extend(v1_line(app, client, true, &line, &None, &None, track));
        }
        out
    }

    fn cli_delta(text: &str) -> Value {
        json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"text": text}}})
    }

    fn cli_message_start() -> Value {
        json!({"type": "stream_event", "event": {"type": "message_start"}})
    }

    /// review-scrub-k2 MED 2: `frame` redacts again on the way out. A line already scrubbed
    /// and queued on the bus, carrying a value added to the vault after it was sent, still
    /// goes out redacted. Mutation: `frame` without `v1_scrub`.
    #[tokio::test]
    async fn frame_redacts_a_secret_added_while_the_line_was_queued() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let t = super::super::v1_tests::serve("ev-egress").await;
        let c = t.pair(66, &[(&t.a.1, &["read"])], false);
        let client = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().clone();
        let key = crate::app::orch_key(&t.a.0);
        let late = "queued_Wd5Ty8Pm3_hjkl";
        let mut rx = t.app.hub.subscribe_all();
        t.app.hub.turn_start(&key, "t-q");
        t.app.hub.translate(&key, &cli_delta(&format!("aa {late} bb")));
        t.app.hub.turn_end(&key);
        let mut lines = vec![];
        while let Ok(l) = rx.try_recv() {
            lines.push(l);
        }
        assert!(lines.concat().contains(late), "not in the vault yet when sent: {lines:?}");
        crate::vault::tests::add_secret("QUEUED_EGRESS", late);
        let mut track = crate::scrub::GapTrack::default();
        let mut sent = String::new();
        for l in &lines {
            for (name, data) in v1_line(&t.app, &client, true, l, &None, &None, &mut track) {
                sent += &format!("{:?}\n", frame(&t.app, 1, &name, data));
            }
        }
        assert!(sent.contains("turn_delta"), "{sent}");
        assert_eq!(crate::vault::tests::leak(&sent, late), None, "{sent}");
        assert!(sent.contains("[secret:QUEUED_EGRESS] bb"), "{sent}");
    }

    /// (part, n, text) of each `turn_delta` of `turn` among `evs`.
    fn deltas_of(evs: &[(String, Value)], turn: &str) -> Vec<(u64, u64, String)> {
        evs.iter().filter(|(n, d)| n == "turn_delta" && d["turn_id"] == turn)
            .map(|(_, d)| (d["part"].as_u64().unwrap(), d["n"].as_u64().unwrap(), d["text"].as_str().unwrap().to_string())).collect()
    }

    /// C5: a secret split across two deltas never goes out in clear, and nothing else is
    /// lost: the concatenated text is the redacted whole. Mutation-checked: with no
    /// held-back tail, this fails. (K2: through the hub's producer and `v1_line`.)
    #[tokio::test]
    async fn a_secret_split_across_deltas_is_redacted() {
        let t = super::super::v1_tests::serve("ev-c5").await;
        let secret = t.app.token.clone();
        assert!(secret.len() >= 16);
        let c = t.pair(63, &[(&t.a.1, &["read"])], false);
        let client = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().clone();
        let key = crate::app::orch_key(&t.a.0);
        let whole = format!("before {secret} after");
        for split in [7, 8, 7 + secret.len() / 2, 7 + secret.len() - 1] {
            let mut track = crate::scrub::GapTrack::default();
            let mut rx = t.app.hub.subscribe_all();
            let (a, b) = whole.split_at(split);
            t.app.hub.turn_start(&key, "t-1");
            for part in [a, b] {
                t.app.hub.translate(&key, &cli_delta(part));
            }
            t.app.hub.turn_end(&key);
            let ds = deltas_of(&drain(&t.app, &client, &mut rx, &mut track), "t-1");
            assert!(ds.len() == 2 || ds.len() == 3, "{ds:?}");
            for (i, (_, n, _)) in ds.iter().enumerate() {
                assert_eq!(*n, i as u64 + 1, "the flush is n = 3: {ds:?}");
            }
            let out: String = ds.iter().map(|(_, _, t)| t.as_str()).collect();
            assert!(!out.contains(&secret[..secret.len() / 2]), "part of the secret went out in clear at split {split}: {out}");
            assert_eq!(out, "before [redacted] after", "split {split}");
        }
    }

    /// LOW 1 (review-072-sse): after the stream lags, a turn that was open sends no more
    /// deltas and flushes nothing (its held text may be a secret's start), while a turn
    /// that starts after the lag streams as usual. (K2: through the hub and `v1_line`.)
    #[tokio::test]
    async fn after_a_lag_open_turns_send_nothing_more() {
        let t = super::super::v1_tests::serve("ev-lag").await;
        let tok = t.app.token.clone();
        let c = t.pair(64, &[(&t.a.1, &["read"])], false);
        let client = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().clone();
        let key = crate::app::orch_key(&t.a.0);
        let mut track = crate::scrub::GapTrack::default();
        let mut rx = t.app.hub.subscribe_all();
        t.app.hub.turn_start(&key, "t-1");
        t.app.hub.translate(&key, &cli_delta(&format!("before {}", &tok[..20])));
        assert_eq!(deltas_of(&drain(&t.app, &client, &mut rx, &mut track), "t-1"), vec![(1, 1, String::new())]);
        track.lagged();
        t.app.hub.translate(&key, &cli_delta(&format!("{} after {}", &tok[20..], "y".repeat(60))));
        assert_eq!(deltas_of(&drain(&t.app, &client, &mut rx, &mut track), "t-1"), vec![], "no delta after the lag");
        t.app.hub.turn_end(&key);
        let end = drain(&t.app, &client, &mut rx, &mut track);
        assert_eq!(deltas_of(&end, "t-1"), vec![], "no flush after the lag");
        assert!(end.iter().any(|(n, d)| n == "turn_ended" && d["turn_id"] == "t-1"));
        t.app.hub.turn_start(&key, "t-2");
        t.app.hub.translate(&key, &cli_delta("new turn"));
        assert_eq!(deltas_of(&drain(&t.app, &client, &mut rx, &mut track), "t-2"), vec![(1, 1, String::new())]);
        t.app.hub.turn_end(&key);
        assert_eq!(deltas_of(&drain(&t.app, &client, &mut rx, &mut track), "t-2"), vec![(1, 2, "new turn".to_string())]);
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
        let mut rx = t.app.hub.subscribe_all();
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
        // The real path: part 2's bubble gets only part 2's text.
        let tok = t.app.token.clone();
        let mut track = crate::scrub::GapTrack::default();
        let mut rx = t.app.hub.subscribe_all();
        t.app.hub.turn_start(&key, "t-1");
        t.app.hub.translate(&key, &cli_message_start());
        t.app.hub.translate(&key, &cli_delta(&format!("first {}", &tok[..10])));
        t.app.hub.translate(&key, &cli_message_start());
        t.app.hub.translate(&key, &cli_delta(&format!("{} second", &tok[10..])));
        t.app.hub.turn_end(&key);
        let ds = deltas_of(&drain(&t.app, &client, &mut rx, &mut track), "t-1");
        assert_eq!(ds.iter().map(|(p, n, _)| (*p, *n)).take(2).collect::<Vec<_>>(), vec![(1, 1), (2, 2)], "{ds:?}");
        let (p1, p2) = (ds[0].2.clone(), ds[1].2.clone());
        let (lp, ln, tail) = ds.get(2).cloned().unwrap_or((2, 3, String::new()));
        let all = format!("{p1}|{p2}{tail}");
        assert!(!all.contains(&tok[..8]) && !all.contains(&tok[10..18]), "part of the secret went out: {all}");
        // Part 2's bubble is p2 and the flushed tail (sent in part 2): neither has part 1's text.
        assert!(!format!("{p2}{tail}").contains("first"), "part 1's text in part 2's bubble: {p2}|{tail}");
        assert_eq!((lp, ln), (2, 3));
        assert!(format!("{p2}{tail}").ends_with(" second"), "{p2}{tail}");
    }
}
