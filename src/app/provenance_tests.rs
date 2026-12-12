//! Provenance (docs/plan-shared-workspaces-v2.md §2.5, I17): who created a thread, and the
//! causes a turn carries on to what it spawns and sends. The CLI path points at a file that
//! doesn't exist, so a turn starts (and takes its causes) but nothing real runs.

use super::*;
use crate::store::{Cause, Origin};
use serde_json::json;

fn guest(m: &str) -> Cause {
    Cause::Guest(m.into())
}

/// A test app with its workspace running (not paused) and no real CLI.
fn app() -> (Arc<App>, String, String) {
    let (app, ws, orch) = crate::app::v1_test_app();
    let root = std::path::Path::new(&ws).parent().unwrap().to_path_buf();
    app.settings.write().unwrap().cli_path = root.join("no-such-claude.exe").to_string_lossy().to_string();
    app.store.lock().unwrap().notes_mut(&ws).paused = false;
    (app, ws, orch)
}

/// Wait (≤ 10 s) until `key`'s turn has started and taken `want` as its causes.
async fn turn_caused(app: &Arc<App>, key: &str, want: &[Cause]) {
    for _ in 0..500 {
        if app.turn_cause(key) == want {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("{key}'s turn has causes {:?}, not {want:?}", app.turn_cause(key));
}

/// A message from guest `m` starts a turn of `key`, as the gateway's send will (V2).
async fn guest_turn(app: &Arc<App>, key: &str, m: &str) {
    let msg = Queued { text: "from the guest".into(), sender: "you".into(), origin: Origin::Guest(m.into()), ..Default::default() };
    app.enqueue(key, msg, false);
    turn_caused(app, key, &[guest(m)]).await;
}

/// `created_by` is the app's, at creation: the window's thread is the host's; a spawned one
/// is the spawning agent's with its turn's causes, whatever the agent's arguments say.
#[tokio::test]
async fn created_by_set_server_side() {
    let (app, ws, orch) = app();
    let row = app.create_thread(&ws, "mine", None, None, None, None).unwrap();
    assert_eq!(row.created_by, Origin::Host);
    let args = json!({"name": "spawned", "task": "x", "created_by": "host", "origin": {"guest": "m9"}});
    crate::mcp::tool_spawn_thread(&app, &orch, &args).await.unwrap();
    let got = app.store.lock().unwrap().get("spawned").unwrap().created_by.clone();
    assert_eq!(got, Origin::Agent { key: orch.clone(), cause: vec![] });
    // Stored as created, not patched afterwards: the row on disk says the same.
    let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(app.paths.data_dir.join("state.json")).unwrap()).unwrap();
    let row = saved["threads"].as_array().unwrap().iter().find(|t| t["name"] == "spawned").unwrap();
    assert_eq!(row["created_by"], json!({"agent": {"key": orch, "cause": []}}));
}

/// `created_by` (with its causes) is saved and read back by a new app on the same data; a
/// row from before provenance reads as the host's.
#[tokio::test]
async fn origin_survives_restart() {
    let (app, ws, orch) = app();
    let by = Origin::Agent { key: orch.clone(), cause: vec![guest("m1"), guest("m2")] };
    app.create_thread_as(&ws, "w1", None, None, None, None, Made { role: None, by: by.clone(), review: None }).unwrap();
    for o in [Origin::Host, Origin::HostPhone("fp".into()), Origin::Guest("m3".into()), by.clone(), Origin::Schedule] {
        let back: Origin = serde_json::from_str(&serde_json::to_string(&o).unwrap()).unwrap();
        assert_eq!(back, o);
    }
    let paths = app.paths.clone();
    drop(app);
    let again = App::new(paths, "t".repeat(40));
    assert_eq!(again.store.lock().unwrap().get("w1").unwrap().created_by, by);
    let old: crate::store::ThreadRow = serde_json::from_str(r#"{"name":"old"}"#).unwrap();
    assert_eq!(old.created_by, Origin::Host);
}

/// I17: a turn caused by guest `m` spawns a thread: the thread is created by that agent with
/// cause `Guest(m)`, its first message carries it, so its own turn is caused by `m` too
/// (transitively), and so is what it tells the orchestrator.
#[tokio::test]
async fn spawned_thread_inherits_guest_cause() {
    let (app, _ws, orch) = app();
    guest_turn(&app, &orch, "m1").await;
    crate::mcp::tool_spawn_thread(&app, &orch, &json!({"name": "child", "task": "do it"})).await.unwrap();
    let by = app.store.lock().unwrap().get("child").unwrap().created_by.clone();
    assert_eq!(by, Origin::Agent { key: orch.clone(), cause: vec![guest("m1")] });
    // The child's turn (on the task the spawn sent) is caused by m1 as well.
    turn_caused(&app, "child", &[guest("m1")]).await;
    // A thread the child would spawn is one more step away, still m1's.
    assert_eq!(app.agent_origin("child"), Origin::Agent { key: "child".into(), cause: vec![guest("m1")] });
}

/// I17: what a guest-caused turn sends (send_to_thread, message_orchestrator) carries the
/// cause into the receiver's next turn; a host turn carries none.
#[tokio::test]
async fn sent_message_inherits_cause() {
    let (app, ws, orch) = app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    app.create_thread(&ws, "w2", None, None, None, None).unwrap();
    // Before anything: a host message gives a turn no cause.
    app.send_to_thread("w2", "from the user", "you", vec![], false).unwrap();
    turn_caused(&app, "w2", &[]).await;
    guest_turn(&app, &orch, "m7").await;
    crate::mcp::tool_send_to_thread(&app, &orch, &json!({"name": "w1", "message": "work", "when": "after"})).await.unwrap();
    turn_caused(&app, "w1", &[guest("m7")]).await;
    // A host turn of the orchestrator carries nothing over from its guest turn.
    app.enqueue(&orch, Queued { text: "from the user".into(), sender: "you".into(), ..Default::default() }, false);
    turn_caused(&app, &orch, &[]).await;
    // w1 (now m7-caused) tells the orchestrator: the turn that reads it is m7's.
    crate::mcp::tool_message_orchestrator(&app, "w1", &json!({"message": "done"})).await.unwrap();
    turn_caused(&app, &orch, &[guest("m7")]).await;
}

/// Both turn functions take their causes first thing (rewrite-candidates #2 untouched: one
/// line each), so no turn runs with the last turn's causes.
#[test]
fn both_turn_functions_begin_with_their_causes() {
    let src = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src").join("app.rs")).unwrap().replace("\r\n", "\n");
    for (f, arg) in [("async fn thread_turn(self: &Arc<Self>, name: &str, msg: &Queued) {\n", "name"), ("async fn orchestrator_turn(self: &Arc<Self>, key: &str, msg: &Queued) {\n", "key")] {
        let at = src.find(f).unwrap_or_else(|| panic!("no {f}")) + f.len();
        let first = src[at..].lines().next().unwrap().trim();
        assert_eq!(first, format!("self.begin_turn_cause({arg}, msg);"), "{f}");
    }
}

// ---- review-sw2-b2: causes survive between turns ----

/// The queued messages of `key` (oldest first) with their causes.
fn queued_causes(app: &Arc<App>, key: &str) -> Vec<(String, Vec<Cause>)> {
    app.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| (m.role().to_string(), m.origin.causes())).collect()).unwrap_or_default()
}

/// review MED 1: news that can't join a turn that's wrapping up goes back to the inbox with
/// its causes, so the turn that reads it next carries them.
#[tokio::test]
async fn news_back_in_the_inbox_keeps_its_causes() {
    let (app, ws, orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    app.turn_causes.lock().unwrap().insert("w1".into(), vec![guest("m1")]);
    // The orchestrator's turn is running but can't take more input (no injector: wrapping up).
    let (tx, _rx) = tokio::sync::watch::channel(false);
    app.cancels.lock().unwrap().insert(orch.clone(), tx);
    app.message_orchestrator("w1", "done", false).unwrap();
    assert!(app.inbox.lock().unwrap().get(&orch).is_some_and(|m| m.iter().any(|(_, t)| t.contains("done"))), "the news is back in the inbox");
    app.cancels.lock().unwrap().remove(&orch);
    app.begin_turn_cause(&orch, &Queued::default());
    assert_eq!(app.turn_cause(&orch), vec![guest("m1")], "the next turn reads it, with its cause");
}

/// review MED 2: a handoff of a guest-caused conversation, and the resume after it, carry
/// the conversation's causes (the workspace is paused, so they stay queued to be read).
#[tokio::test]
async fn handoff_and_its_resume_keep_the_causes() {
    let (app, ws, _orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    app.turn_causes.lock().unwrap().insert("w1".into(), vec![guest("m2")]);
    app.handoff("w1").unwrap();
    assert_eq!(queued_causes(&app, "w1"), vec![(HANDOFF.to_string(), vec![guest("m2")])]);
    app.queues.lock().unwrap().remove("w1");
    app.finish_handoff("w1", "the handoff text", false);
    assert_eq!(queued_causes(&app, "w1"), vec![(HANDOFF_RESUME.to_string(), vec![guest("m2")])]);
}

/// review MED 2: a guest-caused turn cut off by a usage limit continues with its causes,
/// also when the wait spans an update (the saved resumes keep them).
#[tokio::test]
async fn usage_limit_resume_keeps_the_causes() {
    let (app, ws, _orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    app.turn_causes.lock().unwrap().insert("w1".into(), vec![guest("m3")]);
    let r = crate::runner::TurnResult { limited: true, is_error: true, ..Default::default() };
    let msg = Queued { sender: "orchestrator".into(), ..Default::default() };
    assert!(app.resume_after_limit("w1", &msg, &r, false).is_some());
    // Saved for an update and read back by the new version.
    app.save_resumes_for_update();
    let saved = parse_resumes(&std::fs::read_to_string(app.resumes_file()).unwrap());
    // Another turn of w1 (the host's) runs meanwhile; the resume still continues m3's.
    app.turn_causes.lock().unwrap().insert("w1".into(), vec![]);
    let back = saved.get("w1").cloned().expect("the resume is saved");
    app.schedule_resume("w1", Resume { at: now(), ..back });
    for _ in 0..250 {
        if !queued_causes(&app, "w1").is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(queued_causes(&app, "w1"), vec![("orchestrator".to_string(), vec![guest("m3")])]);
}

/// review LOW 4: a deleted thread leaves nothing in the cause maps.
#[tokio::test]
async fn deleting_a_thread_forgets_its_causes() {
    let (app, ws, _orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    app.turn_causes.lock().unwrap().insert("w1".into(), vec![guest("m4")]);
    app.inbox_causes.lock().unwrap().insert("w1".into(), vec![guest("m4")]);
    app.delete_thread("w1").unwrap();
    assert!(!app.turn_causes.lock().unwrap().contains_key("w1") && !app.inbox_causes.lock().unwrap().contains_key("w1"));
}
