//! A turn cut off by a usage limit continues by itself once the limit resets, and ends like
//! the turn it continues: a briefed thread's report reaches its orchestrator, and a handoff
//! finishes. Runs real turns against a fake Claude Code (a .cmd that never calls Claude).

// The tests hold the shared SERIAL lock for their whole run on purpose (one fake CLI at a time).
#![allow(clippy::await_holding_lock)]

use super::*;

/// A fake CLI: its first turn hits a usage limit, every later one succeeds with `reply`.
/// Each turn's arguments go on a line of args.log.
fn fake_cli(root: &Path, reply: &str) -> PathBuf {
    fake_cli_turns(
        root,
        Some(r#"{"type":"result","is_error":true,"api_error_status":429,"result":"You have hit your usage limit, resets 3pm"}"#),
        &format!(r#"{{"type":"result","is_error":false,"result":"{reply}"}}"#),
    )
}

/// A fake CLI: `first` (a result line, if given) is printed once, behind limited.flag, and
/// that turn exits 1; `every` is printed on every other turn. Each turn's arguments go on a
/// line of args.log.
pub(super) fn fake_cli_turns(root: &Path, first: Option<&str>, every: &str) -> PathBuf {
    let cmd = root.join("fake-claude.cmd");
    let first = first.map_or(String::new(), |f| {
        format!(
            "if not exist \"%~dp0limited.flag\" (\r\n\
             echo x> \"%~dp0limited.flag\"\r\n\
             echo {f}\r\n\
             exit /b 1\r\n\
             )\r\n"
        )
    });
    let script = format!(
        "@echo off\r\n\
         if \"%~1\"==\"--help\" ( echo Usage: claude --settings & exit /b 0 )\r\n\
         if \"%~1\"==\"--version\" ( echo 9.9.9 fake & exit /b 0 )\r\n\
         echo %*>> \"%~dp0args.log\"\r\n\
         {first}echo {every}\r\n"
    );
    std::fs::write(&cmd, script).unwrap();
    cmd
}

/// A test's scratch dir, removed when it drops (also when the test fails).
pub(super) struct TempRoot(pub(super) PathBuf);

impl std::ops::Deref for TempRoot {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn app(name: &str, reply: &str) -> (Arc<App>, String, TempRoot) {
    app_with(name, reply, json!({}))
}

fn app_with(name: &str, reply: &str, project: Value) -> (Arc<App>, String, TempRoot) {
    app_cli(name, project, |root| fake_cli(root, reply))
}

/// An app whose CLI is the .cmd `cli` writes into the scratch root.
pub(super) fn app_cli(name: &str, project: Value, cli: impl FnOnce(&Path) -> PathBuf) -> (Arc<App>, String, TempRoot) {
    let root = std::env::temp_dir().join(format!("orch-resume-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let root = TempRoot(root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "projects": {ws.clone(): project}});
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    let app = App::new(Paths { config_dir: root.to_path_buf(), data_dir: root.to_path_buf() }, "t".repeat(40));
    let cli = cli(&root);
    app.settings.write().unwrap().cli_path = cli.to_string_lossy().into();
    // Never a real Claude Code.
    assert_eq!(app.settings().claude_exe(), cli);
    (app, ws, root)
}

/// The `--tools` value of each turn the fake CLI ran, in order ("" when it had none).
fn turn_tools(root: &Path) -> Vec<String> {
    let log = std::fs::read_to_string(root.join("args.log")).unwrap_or_default();
    log.lines()
        .map(|l| {
            let a: Vec<&str> = l.split_whitespace().collect();
            a.iter().position(|x| *x == "--tools").and_then(|i| a.get(i + 1)).map_or(String::new(), |t| t.trim_matches('"').to_string())
        })
        .collect()
}

/// Waits (up to 30 s) for `f` to hold.
pub(super) async fn until(what: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..300 {
        if f() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    panic!("timed out waiting for: {what}");
}

/// The first turn hit the limit: the resume is recorded with the turn's sender. Bring it
/// forward to now, as if the limit had just reset (the real wait is at least a minute).
async fn limit_then_reset(app: &Arc<App>, key: &str, sender: &str) {
    until("the resume after the limit", || app.resumes.lock().unwrap().contains_key(key)).await;
    let r = app.resumes.lock().unwrap().get(key).cloned().unwrap();
    assert_eq!(r.sender, sender);
    app.schedule_resume(key, Resume { at: now(), ..r });
}

#[tokio::test]
async fn a_briefed_threads_report_reaches_the_orchestrator_after_a_limit() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = app("report", "REPORT-AFTER-RESUME");
    app.create_thread(&ws, "worker", None, None, None, None).unwrap();
    app.send_to_thread("worker", "do the task", "orchestrator", vec![], false).unwrap();
    limit_then_reset(&app, "worker", "orchestrator").await;
    let orch = orch_key(&ws);
    // The report wakes the orchestrator (a turn of its own) instead of waiting in the
    // passive notices for a turn that nothing starts.
    until("the report in the orchestrator's chat", || {
        app.hub.history(&orch, 1000).iter().any(|e| {
            e.get("kind").and_then(Value::as_str) == Some("user")
                && e.get("text").and_then(Value::as_str).is_some_and(|t| t.contains("Its final report:\nREPORT-AFTER-RESUME"))
        })
    })
    .await;
    // The continuation was shown as the app's own message, not the orchestrator's.
    let senders: Vec<String> = app.hub.history("worker", 1000).iter()
        .filter(|e| e.get("kind").and_then(Value::as_str) == Some("user"))
        .filter_map(|e| e.get("sender").and_then(Value::as_str).map(str::to_string)).collect();
    assert_eq!(senders, ["orchestrator", "app"]);
    until("the orchestrator's turn ends", || !app.busy(&orch)).await;
}

/// `key` hands off, the handoff turn hits a usage limit, and it continues after the reset.
async fn handoff_cut_off_by_a_limit(app: &Arc<App>, root: &Path, key: &str, handoff_tools: &str, normal_tools: &str) {
    app.handoff(key).unwrap();
    limit_then_reset(app, key, HANDOFF).await;
    until("the handoff finished", || {
        app.hub.history(key, 1000).iter().any(|e| e.get("kind").and_then(Value::as_str) == Some("handoff"))
    })
    .await;
    // The continuation asked for the handoff again, not to "finish the task".
    assert!(app.hub.history(key, 1000).iter().any(|e| {
        e.get("sender").and_then(Value::as_str) == Some("app")
            && e.get("text").and_then(Value::as_str).is_some_and(|t| t.contains(handoff_prompt(key)))
    }));
    // The new session starts from the handoff the resumed turn wrote.
    until("the new session's first message", || {
        app.hub.history(key, 1000).iter().any(|e| {
            e.get("sender").and_then(Value::as_str) == Some("handoff-resume")
                && e.get("text").and_then(Value::as_str).is_some_and(|t| t.contains("HANDOFF-NOTE"))
        })
    })
    .await;
    until("the turns end", || !app.busy(key)).await;
    until("the new session's turn ran", || turn_tools(root).len() >= 3).await;
    // A thread's cut-off handoff and its continuation were both read-only; the new session
    // isn't. (An orchestrator only has read-only tools, the same on every turn for the cache.)
    let tools = turn_tools(root);
    assert_eq!(tools[..3], [handoff_tools, handoff_tools, normal_tools], "--tools per turn: {tools:?}");
}

#[tokio::test]
async fn a_threads_handoff_cut_off_by_a_limit_finishes_after_the_reset() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("handoff", "HANDOFF-NOTE");
    app.create_thread(&ws, "worker", None, None, None, None).unwrap();
    handoff_cut_off_by_a_limit(&app, &root, "worker", "Read,Glob,Grep", "").await;
}

#[tokio::test]
async fn an_orchestrators_handoff_cut_off_by_a_limit_finishes_after_the_reset() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("orchhandoff", "HANDOFF-NOTE");
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    let all = "Read,Glob,Grep,WebSearch,WebFetch";
    handoff_cut_off_by_a_limit(&app, &root, &key, all, all).await;
}

/// A continued handoff waiting in the queue counts as a queued handoff: a second is refused.
#[tokio::test]
async fn a_second_handoff_is_refused_while_a_continued_one_waits() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Paused business workspace: the continuation waits in the queue and no turn runs.
    let (app, ws, root) = app_with("handoff2", "HANDOFF-NOTE", json!({"kind": "business", "paused": true}));
    app.create_thread(&ws, "worker", None, None, None, None).unwrap();
    app.schedule_resume("worker", Resume { at: now(), sender: HANDOFF.into(), cause: vec![] });
    until("the continuation is queued", || {
        app.queues.lock().unwrap().get("worker").is_some_and(|q| q.iter().any(|m| m.sender == "app" && m.acts_as.as_deref() == Some(HANDOFF)))
    })
    .await;
    assert_eq!(app.handoff("worker"), Err("a handoff is already queued".to_string()));
    assert!(turn_tools(&root).is_empty(), "no turn may run in a paused workspace");
}

/// What `handoff` queues: an orchestrator gets the small prompt, a thread the full one.
#[tokio::test]
async fn the_queued_handoff_text_depends_on_the_role() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // Paused business workspace: both handoffs wait in the queue and no turn runs.
    let (app, ws, root) = app_with("handoff-text", "HANDOFF-NOTE", json!({"kind": "business", "paused": true}));
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.create_thread(&ws, "worker", None, None, None, None).unwrap();
    app.handoff(&key).unwrap();
    app.handoff("worker").unwrap();
    let queued = |k: &str| app.queues.lock().unwrap().get(k).and_then(|q| q.iter().find(|m| m.role() == HANDOFF).map(|m| m.text.clone())).unwrap();
    let (o, t) = (queued(&key), queued("worker"));
    assert_eq!(o, ORCH_HANDOFF_PROMPT);
    assert_eq!(t, THREAD_HANDOFF_PROMPT);
    assert_ne!(o, t);
    assert!(turn_tools(&root).is_empty(), "no turn may run in a paused workspace");
}

#[test]
fn saved_resumes_keep_the_sender_and_still_read_the_old_format() {
    let old = parse_resumes(r#"{"worker": 1700000000.5}"#);
    assert_eq!(old["worker"], Resume { at: 1700000000.5, sender: "app".into(), cause: vec![] });
    // 0.7.2 to B2: time and sender, no causes (an update from it keeps every resume).
    let prev = parse_resumes(r#"{"worker": {"at": 5.0, "sender": "orchestrator"}}"#);
    assert_eq!(prev.get("worker"), Some(&Resume { at: 5.0, sender: "orchestrator".into(), cause: vec![] }));
    let m: HashMap<String, Resume> = [("worker".to_string(), Resume { at: 5.0, sender: "orchestrator".into(), cause: vec![] })].into();
    assert_eq!(parse_resumes(&serde_json::to_string(&m).unwrap()), m);
    assert!(parse_resumes("not json").is_empty());
}

/// An app whose Claude Code has no --settings (it can't be pinned to its backend's server).
fn old_cli_app(name: &str) -> (Arc<App>, String, TempRoot) {
    let (app, ws, root) = app(name, "NEVER");
    let old = root.join("old-claude.cmd");
    std::fs::write(&old, "@echo off\r\nif \"%~1\"==\"--help\" ( echo Usage: claude & exit /b 0 )\r\necho ran>> \"%~dp0ran.txt\"\r\n").unwrap();
    app.settings.write().unwrap().cli_path = old.to_string_lossy().into();
    assert_eq!(app.settings().claude_exe(), old);
    (app, ws, root)
}

fn update_needs(app: &App, ws: &str) -> usize {
    app.store.lock().unwrap().needs.iter().filter(|n| n.workspace == ws && n.title.starts_with("Update Claude Code")).count()
}

/// A thread's turn on such a CLI is refused before anything runs, and the user gets one
/// Needs-you entry to update it (the user's own message: the orchestrator isn't woken).
#[tokio::test]
async fn a_cli_without_settings_refuses_a_threads_turn_and_asks_the_user_to_update() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = old_cli_app("oldcli-thread");
    app.create_thread(&ws, "worker", None, None, None, None).unwrap();
    app.send_to_thread("worker", "do the task", "you", vec![], false).unwrap();
    until("the Needs-you entry", || update_needs(&app, &ws) == 1).await;
    until("the thread's turn ends", || !app.busy("worker")).await;
    assert!(!app.busy(&orch_key(&ws)));
    assert_eq!(update_needs(&app, &ws), 1);
    assert!(!root.join("ran.txt").exists(), "no turn ran");
}

/// The same for the orchestrator's own turn.
#[tokio::test]
async fn a_cli_without_settings_refuses_the_orchestrators_turn_and_asks_the_user_to_update() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = old_cli_app("oldcli-orch");
    app.submit_orchestrator(&orch_key(&ws), "hello", vec![], false);
    until("the Needs-you entry", || update_needs(&app, &ws) == 1).await;
    until("the orchestrator's turn ends", || !app.busy(&orch_key(&ws))).await;
    assert_eq!(update_needs(&app, &ws), 1);
    assert!(!root.join("ran.txt").exists(), "no turn ran");
}
