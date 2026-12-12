//! An orchestrator turn whose last API call is over the auto-handoff threshold hands off by
//! itself; one under it doesn't. Runs real turns against a fake Claude Code (a .cmd that
//! never calls Claude).

// The tests hold the shared SERIAL lock for their whole run on purpose (one fake CLI at a time).
#![allow(clippy::await_holding_lock)]

use super::resume_tests::{until, TempRoot};
use super::*;

/// A fake CLI whose every turn makes one API call with `cache_read` cached tokens (plus
/// 2,003 more input), then ends with `HANDOFF-NOTE`. Each turn's arguments go on args.log.
fn app(name: &str, cache_read: u64) -> (Arc<App>, String, TempRoot) {
    let root = std::env::temp_dir().join(format!("orch-autohandoff-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let root = TempRoot(root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "projects": {ws.clone(): {}}});
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    let cmd = root.join("fake-claude.cmd");
    let script = format!(
        "@echo off\r\n\
         if \"%~1\"==\"--help\" ( echo Usage: claude --settings & exit /b 0 )\r\n\
         if \"%~1\"==\"--version\" ( echo 9.9.9 fake & exit /b 0 )\r\n\
         echo %*>> \"%~dp0args.log\"\r\n\
         echo {{\"type\":\"assistant\",\"parent_tool_use_id\":null,\"message\":{{\"role\":\"assistant\",\"content\":[{{\"type\":\"text\",\"text\":\"ok\"}}],\"usage\":{{\"input_tokens\":3,\"cache_read_input_tokens\":{cache_read},\"cache_creation_input_tokens\":2000,\"output_tokens\":5}}}}}}\r\n\
         echo {{\"type\":\"result\",\"is_error\":false,\"result\":\"HANDOFF-NOTE\"}}\r\n"
    );
    std::fs::write(&cmd, script).unwrap();
    let app = App::new(Paths { config_dir: root.to_path_buf(), data_dir: root.to_path_buf() }, "t".repeat(40));
    {
        let mut s = app.settings.write().unwrap();
        s.cli_path = cmd.to_string_lossy().into();
        s.auto_handoff_at = 60_000;
    }
    // Never a real Claude Code.
    assert_eq!(app.settings().claude_exe(), cmd);
    (app, ws, root)
}

fn turns(root: &Path) -> usize {
    std::fs::read_to_string(root.join("args.log")).unwrap_or_default().lines().count()
}

fn notices(app: &App, key: &str, part: &str) -> usize {
    app.hub.history(key, 1000).iter()
        .filter(|e| e.get("kind").and_then(Value::as_str) == Some("notice"))
        .filter(|e| e.get("text").and_then(Value::as_str).is_some_and(|t| t.contains(part)))
        .count()
}

#[tokio::test]
async fn an_orchestrator_turn_over_the_threshold_hands_off_by_itself() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("over", 70_000);
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.submit_orchestrator(&key, "hello", vec![], false);
    until("the handoff finished", || {
        app.hub.history(&key, 1000).iter().any(|e| e.get("kind").and_then(Value::as_str) == Some("handoff"))
    })
    .await;
    until("the turns end", || !app.busy(&key)).await;
    assert_eq!(notices(&app, &key, "Context reached 72,003 tokens; handing off"), 1);
    // The user's turn, the handoff turn and the fresh session's first turn; no loop after
    // it, though every turn reports the same big context.
    assert_eq!(turns(&root), 3);
    assert!(app.auto_handoffs.lock().unwrap().is_empty(), "a finished handoff clears the back-off");
    assert_eq!(notices(&app, &key, "Auto-handoff failed"), 0);
}

#[tokio::test]
async fn a_dropped_continuation_clears_the_pending_auto_handoff() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = app("dropped", 10_000);
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.auto_handoffs.lock().unwrap().insert(key.clone(), auto_handoff_app::AutoHandoff::Pending);
    app.resumes.lock().unwrap().insert(key.clone(), Resume { at: now() + 3600.0, sender: HANDOFF.into(), cause: vec![] });
    app.stop(&key);
    assert!(app.auto_handoffs.lock().unwrap().is_empty(), "stop dropped the continuation");
    // A failed one is a deliberate back-off and stays.
    app.auto_handoffs.lock().unwrap().insert(key.clone(), auto_handoff_app::AutoHandoff::Failed);
    app.resumes.lock().unwrap().insert(key.clone(), Resume { at: now() + 3600.0, sender: HANDOFF.into(), cause: vec![] });
    app.stop(&key);
    assert_eq!(app.auto_handoffs.lock().unwrap().get(&key).copied(), Some(auto_handoff_app::AutoHandoff::Failed));
}

#[tokio::test]
async fn an_orchestrator_turn_under_the_threshold_does_not_hand_off() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("under", 10_000);
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.submit_orchestrator(&key, "hello", vec![], false);
    until("the turn ran and ended", || turns(&root) >= 1 && !app.busy(&key)).await;
    assert_eq!(turns(&root), 1);
    assert_eq!(notices(&app, &key, "Context reached"), 0);
    assert!(!app.hub.history(&key, 1000).iter().any(|e| e.get("kind").and_then(Value::as_str) == Some("handoff")));
}

/// The [context] block counts as delivered only once a turn finished, in the session it ran in.
#[tokio::test]
async fn a_failed_turn_does_not_count_as_having_sent_the_context_block() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("ctxfail", 10_000);
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    let cmd = root.join("fake-claude.cmd");
    let script = "@echo off\r\n\
         if \"%~1\"==\"--help\" ( echo Usage: claude --settings & exit /b 0 )\r\n\
         if \"%~1\"==\"--version\" ( echo 9.9.9 fake & exit /b 0 )\r\n\
         echo %*>> \"%~dp0args.log\"\r\n\
         if exist \"%~dp0fail.flag\" ( echo {\"type\":\"result\",\"is_error\":true,\"result\":\"boom\",\"session_id\":\"sA\"} & exit /b 0 )\r\n\
         echo {\"type\":\"result\",\"is_error\":false,\"result\":\"ok\",\"session_id\":\"sA\"}\r\n";
    std::fs::write(&cmd, script).unwrap();
    std::fs::write(root.join("fail.flag"), "").unwrap();
    app.submit_orchestrator(&key, "one", vec![], false);
    until("the failing turn ended", || turns(&root) >= 1 && !app.busy(&key)).await;
    assert!(app.last_context.lock().unwrap().is_empty(), "a failed turn delivered nothing");
    assert!(app.context_for_turn(&ws, None, false).is_some());
    std::fs::remove_file(root.join("fail.flag")).unwrap();
    app.submit_orchestrator(&key, "two", vec![], false);
    until("the good turn ended", || turns(&root) >= 2 && !app.busy(&key)).await;
    assert!(app.last_context.lock().unwrap().contains_key("sA"), "recorded under the session it ran in");
    assert!(app.context_for_turn(&ws, Some("sA"), false).is_none());
}

fn pending_with_continuation(app: &App, key: &str) {
    app.auto_handoffs.lock().unwrap().insert(key.to_string(), auto_handoff_app::AutoHandoff::Pending);
    app.resumes.lock().unwrap().insert(key.to_string(), Resume { at: now() + 3600.0, sender: HANDOFF.into(), cause: vec![] });
}

#[tokio::test]
async fn pausing_the_workspace_clears_a_pending_auto_handoff() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = app("pausedrop", 10_000);
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    {
        let mut st = app.store.lock().unwrap();
        st.notes_mut(&ws).kind = "business".into();
    }
    pending_with_continuation(&app, &key);
    app.set_workspace_paused(&crate::api::By::window_for_test(), &ws, true).unwrap();
    assert!(app.auto_handoffs.lock().unwrap().is_empty(), "the pause dropped the continuation");
}

#[tokio::test]
async fn another_turn_running_first_clears_a_pending_auto_handoff() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("otherfirst", 10_000);
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    pending_with_continuation(&app, &key);
    app.submit_orchestrator(&key, "hello", vec![], false);
    until("the turn ended", || turns(&root) >= 1 && !app.busy(&key)).await;
    assert!(app.auto_handoffs.lock().unwrap().is_empty(), "the continuation never ran, so nothing waits on it");
}
