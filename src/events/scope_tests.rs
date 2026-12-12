//! Event scope (SW2 A4, W3, I6): the producer stamps each line with its workspace once, and
//! `subscribe_ws` yields only lines stamped with that workspace. Real `App`s: the stamp comes
//! from the store's scope index, rebuilt on every save.

use crate::app::{orch_key, App};
use crate::config::Paths;
use crate::workspaces::WorkspaceId;
use serde_json::{json, Value};
use std::sync::Arc;

const ID_A: &str = "w_0AAAAAAAAAAAAAAAAAAAAAAAAA";
const ID_B: &str = "w_0BBBBBBBBBBBBBBBBBBBBBBBBB";

fn id(s: &str) -> WorkspaceId {
    serde_json::from_value(json!(s)).unwrap()
}

/// An App with workspaces `a` (id A, thread `ta`) and `b` (id B, thread `tb`), and `c` with
/// no id yet (thread `tc`).
fn app(name: &str) -> (Arc<App>, String, String, String) {
    let root = std::env::temp_dir().join(format!("orch-scope-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mk = |n: &str| {
        let p = root.join(n);
        std::fs::create_dir_all(&p).unwrap();
        p.to_string_lossy().to_string()
    };
    let (a, b, c) = (mk("a"), mk("b"), mk("c"));
    let state = json!({
        "workspace": a, "open_workspaces": [a, b, c],
        "projects": {a.clone(): {"id": ID_A}, b.clone(): {"id": ID_B}},
        "threads": [{"name": "ta", "workspace": a}, {"name": "tb", "workspace": b}, {"name": "tc", "workspace": c}],
    });
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    std::fs::write(root.join("settings.json"), "{}").unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    (app, a, b, c)
}

fn lines(rx: &mut super::WsReceiver) -> Vec<Value> {
    let mut out = vec![];
    while let Ok(l) = rx.try_recv() {
        out.push(serde_json::from_str(&l).unwrap());
    }
    out
}

fn all(rx: &mut tokio::sync::broadcast::Receiver<String>) -> Vec<Value> {
    let mut out = vec![];
    while let Ok(l) = rx.try_recv() {
        out.push(serde_json::from_str(&l).unwrap());
    }
    out
}

/// The marker each test event carries, in order.
fn marks(v: &[Value]) -> Vec<String> {
    v.iter().filter_map(|e| e.get("mark").or(e.get("text")).and_then(Value::as_str)).filter(|m| !m.is_empty()).map(str::to_string).collect()
}

/// `emit`, `broadcast` and the stream sink stamp each line with its workspace: an
/// orchestrator's and a thread's transcript events, a business event (by its `ws`), a
/// pipeline event (by its folder), a delta and its turn's v1 signals.
#[tokio::test]
async fn emit_stamps_ws() {
    let (app, a, b, _) = app("stamp");
    let mut ra = app.hub.subscribe_ws(&id(ID_A));
    let mut rb = app.hub.subscribe_ws(&id(ID_B));
    let mut every = app.hub.subscribe_all();
    app.hub.emit(&orch_key(&a), json!({"kind": "notice", "text": "A-ORCH"}));
    app.hub.emit("ta", json!({"kind": "text", "text": "A-THREAD"}));
    app.hub.emit("tb", json!({"kind": "text", "text": "B-THREAD"}));
    app.hub.emit(&orch_key(&b), json!({"kind": "notice", "text": "B-ORCH"}));
    app.business_event(&a, "needs_you_changed", None, json!({"mark": "A-BUSINESS"}));
    app.hub.broadcast(json!({"kind": "pipeline", "workspace": b, "id": "p1", "mark": "B-PIPELINE"}));
    app.hub.turn_start("ta", "turn-1");
    app.hub.translate("ta", &json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"text": "A-DELTA"}}}));
    app.hub.turn_end("ta");
    let got_a = lines(&mut ra);
    let got_b = lines(&mut rb);
    assert_eq!(marks(&got_a), ["A-ORCH", "A-THREAD", "A-BUSINESS", "A-DELTA"], "{got_a:#?}");
    assert!(got_a.iter().any(|e| e["kind"] == "v1" && e["event"] == "turn_ended" && e["thread"] == "ta"), "{got_a:#?}");
    assert_eq!(marks(&got_b), ["B-THREAD", "B-ORCH", "B-PIPELINE"], "{got_b:#?}");
    // Every line went to the window too, unchanged (the stamp is not in the line).
    let every = all(&mut every);
    assert_eq!(every.len(), got_a.len() + got_b.len(), "{every:#?}");
    assert!(every.iter().all(|e| e.get("ws_id").is_none() && e.get("scope").is_none()));
}

/// An event with no workspace (no thread, an unknown thread, an app-wide event such as
/// `state`, a toast, `client_enrolled`) is unstamped and reaches no workspace subscriber,
/// though the window still gets it (I6; mutation: treat an unstamped event as a match).
#[tokio::test]
async fn unstamped_event_never_reaches_peer() {
    let (app, _, _, c) = app("unstamped");
    let mut ra = app.hub.subscribe_ws(&id(ID_A));
    let mut every = app.hub.subscribe_all();
    app.hub.broadcast(json!({"kind": "state"}));
    app.hub.broadcast(json!({"kind": "toast", "text": "U-TOAST"}));
    app.hub.broadcast(json!({"kind": "v1", "event": "client_enrolled", "name": "phone", "fp": "U-FP"}));
    app.hub.emit("no-such-thread", json!({"kind": "text", "text": "U-UNKNOWN"}));
    // A workspace with no id yet: its thread's and its orchestrator's events are unstamped.
    app.hub.emit("tc", json!({"kind": "text", "text": "U-NO-ID"}));
    app.hub.emit(&orch_key(&c), json!({"kind": "text", "text": "U-NO-ID-ORCH"}));
    app.business_event(&c, "needs_you_changed", None, json!({"mark": "U-NO-ID-BUSINESS"}));
    // The first line the workspace receiver yields is the next stamped one: all seven
    // before it were skipped.
    app.hub.emit("ta", json!({"kind": "text", "text": "U-LAST-A"}));
    let first: Value = serde_json::from_str(&ra.recv().await.unwrap()).unwrap();
    assert_eq!(first["text"], "U-LAST-A");
    assert_eq!(lines(&mut ra), Vec::<Value>::new());
    assert_eq!(all(&mut every).len(), 8, "the window gets every line");
    // The match rule itself: only an equal stamp matches.
    assert!(!super::in_scope(&None, &id(ID_A)));
    assert!(!super::in_scope(&Some(id(ID_B)), &id(ID_A)));
    assert!(super::in_scope(&Some(id(ID_A)), &id(ID_A)));
}

/// The index is rebuilt only by `Store::save` (orchestrator condition, 12-12): a key added
/// since the last save is missing from it, and a key removed by a save is gone from it, so
/// either way its events are unstamped and never reach a workspace subscriber (fail closed).
/// Mutations: `Scopes::rebuild` merging into the old map (stale entries kept); `Scopes::get`
/// answering a missing key with some workspace's id.
#[tokio::test]
async fn missing_or_stale_key_is_unstamped() {
    let (app, a, _, _) = app("stale");
    let mut ra = app.hub.subscribe_ws(&id(ID_A));
    let row = |name: &str| serde_json::from_value::<crate::store::ThreadRow>(json!({"name": name, "workspace": a})).unwrap();
    // Added without a save: missing from the index.
    app.store.lock().unwrap().threads.push(row("tnew"));
    app.hub.emit("tnew", json!({"kind": "text", "text": "S-BEFORE-SAVE"}));
    assert_eq!(marks(&lines(&mut ra)), Vec::<String>::new());
    // Saved: stamped.
    app.store.lock().unwrap().save();
    app.hub.emit("tnew", json!({"kind": "text", "text": "S-AFTER-SAVE"}));
    assert_eq!(marks(&lines(&mut ra)), ["S-AFTER-SAVE"]);
    // Removed and saved: gone from the index (a stale entry would still stamp it).
    {
        let mut st = app.store.lock().unwrap();
        st.threads.retain(|t| t.name != "tnew" && t.name != "ta");
        st.save();
    }
    app.hub.emit("tnew", json!({"kind": "text", "text": "S-REMOVED"}));
    app.hub.emit("ta", json!({"kind": "text", "text": "S-REMOVED-TA"}));
    assert_eq!(marks(&lines(&mut ra)), Vec::<String>::new());
}
