//! A builder's CHECK line reaches the orchestrator and the task log after a clean turn, and
//! only then. Runs real turns against a fake Claude Code (a .cmd that never calls Claude)
//! whose every turn prints the given result line.

// The tests hold the shared SERIAL lock for their whole run on purpose (one fake CLI at a time).
#![allow(clippy::await_holding_lock)]

use super::resume_tests::{app_cli, fake_cli_turns, until, TempRoot};
use super::*;

const FAIL_LINE: &str = r#"{"type":"result","is_error":false,"result":"CHECK: fail: step 2"}"#;
const ERRORED_LINE: &str = r#"{"type":"result","is_error":true,"result":"CHECK: pass"}"#;

/// An app whose fake CLI prints `line` on every turn, with task-1-1 split from task-1 and one
/// thread `b1` of the given role (set after create, like a spawn) executing `subtask`.
fn setup(name: &str, line: &'static str, role: &str, subtask: &str) -> (Arc<App>, String, TempRoot) {
    let (app, ws, root) = app_cli(name, json!({}), |r| fake_cli_turns(r, None, line));
    let t = crate::tasks::create(Path::new(&ws), crate::tasks::Task { title: "Big".into(), ..Default::default() }).unwrap();
    let sub = crate::tasks::SubtaskFile { title: "s".into(), goal: "g".into(), tests: vec!["t".into()], ..Default::default() };
    crate::tasks::split(Path::new(&ws), t.id, vec![sub]).unwrap();
    app.create_thread(&ws, "b1", None, None, None, None).unwrap();
    {
        let mut st = app.store.lock().unwrap();
        let r = st.get_mut("b1").unwrap();
        r.role = role.into();
        r.subtask = subtask.into();
        st.save();
    }
    (app, ws, root)
}

fn log_path(ws: &str) -> PathBuf {
    Path::new(ws).join(crate::tasks::DIR).join(crate::tasks::task_log_rel(1))
}

/// The text the orchestrator was sent about `b1`'s turn, once it arrived.
async fn orchestrator_post(app: &Arc<App>, ws: &str, word: &str) -> String {
    let orch = orch_key(ws);
    let find = || {
        app.hub.history(&orch, 1000).iter().filter(|e| e.get("kind").and_then(Value::as_str) == Some("user"))
            .filter_map(|e| e.get("text").and_then(Value::as_str).map(str::to_string))
            .find(|t| t.contains(&format!("thread b1 {word}")))
    };
    until("the orchestrator's post about b1", || find().is_some()).await;
    let text = find().unwrap();
    until("the turns end", || !app.busy(&orch) && !app.busy("b1")).await;
    text
}

fn log_text(ws: &str) -> String {
    std::fs::read_to_string(log_path(ws)).unwrap_or_default()
}

#[tokio::test]
async fn a_clean_builder_turn_reports_its_check_to_the_orchestrator_and_the_log() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = setup("check-clean", FAIL_LINE, "builder", "task-1-1");
    app.send_to_thread("b1", "build it", "orchestrator", vec![], false).unwrap();
    let post = orchestrator_post(&app, &ws, "finished").await;
    assert!(post.contains(". Check: fail: step 2. Fix before spawning a reviewer."), "{post}");
    assert!(!post.contains(".."), "{post}");
    let log = log_text(&ws);
    assert_eq!(log.matches("task-1-1 check (builder's claim): fail: step 2 (thread b1)").count(), 1, "{log}");
}

#[tokio::test]
async fn an_errored_result_is_not_a_check() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = setup("check-errored", ERRORED_LINE, "builder", "task-1-1");
    // The log exists before the turn, so "no claim line" can't pass just because nothing was written yet.
    crate::tasks::append_task_log(Path::new(&ws), 1, &["seed".into()]).unwrap();
    app.send_to_thread("b1", "build it", "orchestrator", vec![], false).unwrap();
    let post = orchestrator_post(&app, &ws, "errored").await;
    // On the orchestrator route the post carries the raw report ("CHECK: pass"), so look for the
    // notice's exact text.
    assert!(!post.contains("Check: pass."), "{post}");
    assert!(log_path(&ws).exists());
    assert!(!log_text(&ws).contains("(builder's claim)"), "{}", log_text(&ws));
}

#[tokio::test]
async fn only_a_builder_with_a_subtask_gets_a_check() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (name, role, sub) in [("check-reviewer", "reviewer", "task-1-1"), ("check-nosub", "builder", "")] {
        let (app, ws, _root) = setup(name, FAIL_LINE, role, sub);
        app.send_to_thread("b1", "do it", "orchestrator", vec![], false).unwrap();
        let post = orchestrator_post(&app, &ws, "finished").await;
        assert!(!post.contains("Check: fail") && !post.contains("CHECK line"), "{name}: {post}");
        assert!(!log_text(&ws).contains("(builder's claim)"), "{name}");
    }
}

/// The handoff turn itself logs nothing; the turn that continues in the new session is an
/// ordinary builder turn and logs once.
#[tokio::test]
async fn a_handoff_turn_logs_no_check() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = setup("check-handoff", FAIL_LINE, "builder", "task-1-1");
    app.handoff("b1").unwrap();
    until("the new session's first message", || {
        app.hub.history("b1", 1000).iter().any(|e| e.get("sender").and_then(Value::as_str) == Some("handoff-resume"))
    })
    .await;
    until("both turns end", || {
        let results = app.hub.history("b1", 1000).iter().filter(|e| e.get("kind").and_then(Value::as_str) == Some("result")).count();
        results >= 2 && !app.busy("b1")
    })
    .await;
    assert_eq!(log_text(&ws).matches("(builder's claim)").count(), 1, "{}", log_text(&ws));
}
