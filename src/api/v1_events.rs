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
const MAX_LIFETIME_S: f64 = 24.0 * 3600.0;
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
pub fn visible(app: &App, c: &Client, line: &str, want_ws: &Option<Vec<String>>, want_types: &Option<Vec<String>>) -> Option<(String, Value)> {
    let v: Value = serde_json::from_str(line).ok()?;
    let kind = v.get("kind").and_then(Value::as_str)?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    // An unknown thread's events are dropped (never shown as the window's workspace's).
    let ws_of_thread = |t: &str| app.ws_of_known(t).map(|w| crate::app::orch_key(&w));
    // Routes address a workspace's orchestrator by the alias `orchestrator` (§3.3).
    let alias = |t: &str| if t.starts_with(crate::app::ORCHESTRATOR) { crate::app::ORCHESTRATOR.to_string() } else { t.to_string() };
    let (name, ws, mut data) = match kind {
        "business" => (s("event")?, s("ws"), v.clone()),
        "delta" => {
            let t = s("thread")?;
            v.get("turn_id")?;
            (String::from("turn_delta"), Some(ws_of_thread(&t)?), json!({"thread": alias(&t), "turn_id": v["turn_id"], "n": v["n"], "text": v["text"]}))
        }
        "v1" => {
            let ev = s("event")?;
            match ev.as_str() {
                // Every client learns a client was paired (§1.3).
                "client_enrolled" => return pass(want_types, ev, json!({"name": v["name"], "fp": v["fp"]})),
                "client_revoked" if s("client").as_deref() == Some(c.id.as_str()) => return Some((ev, json!({"client": c.id}))),
                "message_created" | "turn_ended" => {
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
    pass(want_types, name, data)
}

fn pass(want_types: &Option<Vec<String>>, name: String, data: Value) -> Option<(String, Value)> {
    if want_types.as_ref().is_some_and(|t| !t.contains(&name)) {
        return None;
    }
    Some((name, data))
}

fn strip_text(mut v: Value) -> Value {
    if let Value::Object(m) = &mut v {
        m.retain(|k, _| !matches!(k.as_str(), "text" | "title" | "body" | "tldr" | "details" | "why" | "note" | "reason"));
    }
    v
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
    let state = (rx, sub, client, want_ws, want_types, 0u64, false);
    let stream = futures_util::stream::unfold(state, move |(mut rx, sub, client, ws, types, mut n, done)| async move {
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
                return Some((Ok::<Event, std::convert::Infallible>(ev), (rx, sub, client, ws, types, n, true)));
            }
            let got = match tokio::time::timeout(std::time::Duration::from_secs(RECHECK_S), rx.recv()).await {
                Ok(r) => r,
                Err(_) => continue,
            };
            match got {
                Ok(line) => {
                    let Some((name, data)) = visible(&sub.0, &client, &line, &ws, &types) else { continue };
                    if name != "client_revoked" && !sub.0.v1_client_live(&client.id) {
                        continue;
                    }
                    n += 1;
                    let close = name == "client_revoked";
                    let ev = Event::default().id(n.to_string()).event(name).data(sub.0.v1_scrub(&data.to_string()));
                    return Some((Ok(ev), (rx, sub, client, ws, types, n, close)));
                }
                // Missed events: reload the snapshots and resume by mid (§4).
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    n += 1;
                    let ev = Event::default().id(n.to_string()).event("resync").data(r#"{"event":"resync"}"#);
                    return Some((Ok(ev), (rx, sub, client, ws, types, n, false)));
                }
                Err(_) => return None,
            }
        }
    });
    Ok(Reply::Raw(Sse::new(stream).keep_alive(KeepAlive::default()).into_response()))
}
