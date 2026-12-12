//! The share op table's contract: unknown names are refused (here and through the window's
//! IPC arm), and `tests/fixtures/share_replies.json` holds exactly what the real handlers
//! reply to each op's sample request.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{json, Value};

use super::*;

/// One sample request per op in `SHARE_OPS` (without `op`/`req`): the fixture holds the real
/// handler's reply to it. A slice that appends an op adds its sample here.
fn samples() -> BTreeMap<&'static str, Value> {
    BTreeMap::new()
}

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("share_replies.json")
}

/// Every op's reply to its sample, produced by dispatching through `table`. An op without a
/// sample, or a sample naming no op, is an error.
fn replies(table: &[ShareOp], samples: &BTreeMap<&'static str, Value>, app: &Arc<App>) -> Result<Value, String> {
    let mut out = serde_json::Map::new();
    for o in table {
        let req = samples.get(o.name).ok_or_else(|| format!("{} has no sample request in share/ops_tests.rs samples()", o.name))?;
        let mut msg = req.clone();
        msg["op"] = json!(o.name);
        let reply = match dispatch_in(table, app, &msg) {
            Ok(v) => json!({"ok": true, "result": v}),
            Err(e) => json!({"ok": false, "error": e}),
        };
        out.insert(o.name.to_string(), json!({"request": req, "reply": reply}));
    }
    if let Some(k) = samples.keys().find(|k| !table.iter().any(|o| o.name == **k)) {
        return Err(format!("sample {k} names no op in the table"));
    }
    Ok(Value::Object(out))
}

/// With `update`, write `generated` to `path`; otherwise the file must hold exactly it.
fn check_fixture(path: &Path, generated: &Value, update: bool) -> Result<(), String> {
    let text = serde_json::to_string_pretty(generated).map_err(|e| e.to_string())? + "\n";
    if update {
        return std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()));
    }
    let on_disk = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?.replace("\r\n", "\n");
    if on_disk == text {
        Ok(())
    } else {
        Err(format!("{} is stale or hand-edited: regenerate it with UPDATE_FIXTURES=1 cargo test fixture_matches_real_handlers", path.display()))
    }
}

fn echo(_: &Arc<App>, msg: &Value) -> Result<Value, String> {
    Ok(json!({"echo": msg["text"]}))
}

fn refuse(_: &Arc<App>, _: &Value) -> Result<Value, String> {
    Err("refused".into())
}

const DUMMY: &[ShareOp] = &[ShareOp { name: "share_echo", handler: echo }, ShareOp { name: "share_refuse", handler: refuse }];

fn dummy_samples() -> BTreeMap<&'static str, Value> {
    BTreeMap::from([("share_echo", json!({"text": "hi"})), ("share_refuse", json!({}))])
}

#[test]
fn unknown_share_op_refused() {
    let (app, _, _) = crate::app::v1_test_app();
    assert_eq!(dispatch_in(DUMMY, &app, &json!({"op": "share_echo", "text": "x"})), Ok(json!({"echo": "x"})), "a listed op runs its handler");
    for msg in [json!({"op": "share_nope"}), json!({"op": "share_echo2"}), json!({"op": ""}), json!({})] {
        assert_eq!(dispatch_in(DUMMY, &app, &msg), Err(format!("unknown share op {:?}", msg["op"].as_str().unwrap_or(""))), "{msg}");
    }
    // The real table: every name it doesn't list is refused.
    assert!(dispatch(&app, &json!({"op": "share_nope"})).unwrap_err().contains("unknown share op"));
}

/// The window's IPC arm (main.rs handle_ipc) sends share_* to dispatch: an unknown name gets
/// an ipc_reply error, never silence and never a success.
#[tokio::test]
async fn share_ipc_arm_refuses_unknown_op() {
    let (app, _, _) = crate::app::v1_test_app();
    let mut rx = app.hub.subscribe_all();
    crate::handle_ipc(&app, &json!({"op": "share_nope", "req": "r-share-s0"}).to_string());
    let reply = tokio::time::timeout(Duration::from_secs(20), async {
        loop {
            let ev: Value = serde_json::from_str(&rx.recv().await.expect("hub closed")).unwrap_or(Value::Null);
            if ev["kind"] == "ipc_reply" && ev["req"] == "r-share-s0" {
                return ev;
            }
        }
    })
    .await
    .expect("no ipc_reply for an unknown share op: the share_* arm didn't answer");
    assert_eq!(reply["ok"], json!(false), "{reply}");
    assert_eq!(reply["error"], json!("unknown share op \"share_nope\""), "{reply}");
}

/// tests/fixtures/share_replies.json holds the real handlers' replies; UPDATE_FIXTURES=1
/// regenerates it.
#[test]
fn fixture_matches_real_handlers() {
    let (app, _, _) = crate::app::v1_test_app();
    let generated = replies(SHARE_OPS, &samples(), &app).unwrap();
    let update = std::env::var("UPDATE_FIXTURES").is_ok_and(|v| v == "1");
    check_fixture(&fixture_path(), &generated, update).unwrap();
}

/// The harness itself, on a dummy table: replies come from the handlers, a hand-edited or
/// stale fixture fails, and an op without a sample (or a sample without an op) fails.
#[test]
fn fixture_harness_self_test() {
    let (app, _, _) = crate::app::v1_test_app();
    let generated = replies(DUMMY, &dummy_samples(), &app).unwrap();
    assert_eq!(generated["share_echo"]["reply"], json!({"ok": true, "result": {"echo": "hi"}}));
    assert_eq!(generated["share_refuse"]["reply"], json!({"ok": false, "error": "refused"}));
    let dir = std::env::temp_dir().join(format!("orch-share-fixture-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("replies.json");
    check_fixture(&path, &generated, true).unwrap();
    check_fixture(&path, &generated, false).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(&path, text.replace("\"hi\"", "\"edited\"")).unwrap();
    assert!(check_fixture(&path, &generated, false).unwrap_err().contains("stale or hand-edited"));
    // A stale fixture: the handlers now reply differently from what was written.
    check_fixture(&path, &generated, true).unwrap();
    let mut changed = dummy_samples();
    changed.insert("share_echo", json!({"text": "new"}));
    assert!(check_fixture(&path, &replies(DUMMY, &changed, &app).unwrap(), false).is_err());
    assert!(check_fixture(&dir.join("missing.json"), &generated, false).is_err(), "no fixture file fails");
    let mut missing = dummy_samples();
    missing.remove("share_refuse");
    assert!(replies(DUMMY, &missing, &app).unwrap_err().contains("share_refuse has no sample"));
    let mut extra = dummy_samples();
    extra.insert("share_gone", json!({}));
    assert!(replies(DUMMY, &extra, &app).unwrap_err().contains("share_gone names no op"));
    std::fs::remove_dir_all(&dir).unwrap();
}
