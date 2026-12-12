//! The prompt cache survives between an orchestrator's turns: the system prompt, the tool
//! list and every other argument stay the same while live stats change, notes and lessons
//! are saved, and the user asks for a handoff. Runs real turns against a fake Claude Code
//! (a .cmd that never calls Claude) that keeps each turn's arguments and system prompt.

// The tests hold the shared SERIAL lock for their whole run on purpose (one fake CLI at a time).
#![allow(clippy::await_holding_lock)]

use super::resume_tests::{until, TempRoot};
use super::*;

fn app(name: &str) -> (Arc<App>, String, TempRoot) {
    let root = std::env::temp_dir().join(format!("orch-cache-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let root = TempRoot(root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "projects": {ws.clone(): {}}});
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    // Turn n's arguments go on line n of args.log, its system prompt in sys<n>.md.
    let cmd = root.join("fake-claude.cmd");
    let script = "@echo off\r\n\
         if \"%~1\"==\"--help\" ( echo Usage: claude --system-prompt-snapshot --settings & exit /b 0 )\r\n\
         if \"%~1\"==\"--version\" ( echo 9.9.9 fake & exit /b 0 )\r\n\
         echo %*>> \"%~dp0args.log\"\r\n\
         set N=0\r\n\
         if exist \"%~dp0n.txt\" set /p N=<\"%~dp0n.txt\"\r\n\
         set /a N+=1\r\n\
         (echo %N%)> \"%~dp0n.txt\"\r\n\
         set D=%~dp0\r\n\
         powershell -NoProfile -Command \"[Console]::In.ReadLine()\" > \"%D%msg%N%.txt\"\r\n\
         set SID=s%N%\r\n\
         :loop\r\n\
         if \"%~1\"==\"\" goto done\r\n\
         if \"%~1\"==\"--append-system-prompt-file\" copy /y \"%~2\" \"%D%sys%N%.md\" >nul\r\n\
         set A=%~1\r\n\
         if \"%A:~0,9%\"==\"--resume=\" set SID=%A:~9%\r\n\
         shift\r\n\
         goto loop\r\n\
         :done\r\n\
         (echo [%ANTHROPIC_API_KEY%])> \"%D%key%N%.txt\"\r\n\
         if exist \"%D%sid.txt\" set /p SID=<\"%D%sid.txt\"\r\n\
         if exist \"%D%limit.flag\" if \"%ANTHROPIC_API_KEY%\"==\"\" ( echo {\"type\":\"result\",\"is_error\":true,\"result\":\"usage limit reached, resets at 5pm\",\"session_id\":\"%SID%\"} & exit /b 0 )\r\n\
         if exist \"%D%fail.flag\" ( echo {\"type\":\"result\",\"is_error\":true,\"result\":\"boom\",\"session_id\":\"%SID%\"} & exit /b 0 )\r\n\
         echo {\"type\":\"result\",\"is_error\":false,\"result\":\"HANDOFF-NOTE\",\"session_id\":\"%SID%\"}\r\n";
    std::fs::write(&cmd, script).unwrap();
    let app = reopen(&root);
    (app, ws, root)
}

/// The app over `root` (its state.json), started again as after a restart, on the fake CLI.
fn reopen(root: &Path) -> Arc<App> {
    let cmd = root.join("fake-claude.cmd");
    let app = App::new(Paths { config_dir: root.to_path_buf(), data_dir: root.to_path_buf() }, "t".repeat(40));
    app.settings.write().unwrap().cli_path = cmd.to_string_lossy().into();
    // Never a real Claude Code.
    assert_eq!(app.settings().claude_exe(), cmd);
    app
}

fn turns(root: &Path) -> usize {
    std::fs::read_to_string(root.join("args.log")).unwrap_or_default().lines().count()
}

/// Turn `n`'s arguments (1-based), with the per-turn temp file names blanked.
fn args(root: &Path, n: usize) -> String {
    let log = std::fs::read_to_string(root.join("args.log")).unwrap();
    let line = log.lines().nth(n - 1).unwrap();
    line.split(' ').map(|a| if a.contains("orchestrator-prompts") { "<temp file>" } else { a }).collect::<Vec<_>>().join(" ")
}

/// The user message turn `n` was given (the stream-json line the fake CLI read).
fn message(root: &Path, n: usize) -> String {
    std::fs::read_to_string(root.join(format!("msg{n}.txt"))).unwrap()
}

/// Whether turn `n` ran with the API key (the api backend) or without it (plan, or auto's plan side).
fn on_api(root: &Path, n: usize) -> bool {
    std::fs::read_to_string(root.join(format!("key{n}.txt"))).unwrap().contains("sk-test-not-real")
}

fn system(root: &Path, n: usize) -> String {
    std::fs::read_to_string(root.join(format!("sys{n}.md"))).unwrap()
}

#[tokio::test]
async fn the_cache_prefix_stays_the_same_through_saves_stats_and_a_handoff() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("prefix");
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.save_notes(&ws, Some("BRIEF-ONE"), None).unwrap();
    app.submit_orchestrator(&key, "one", vec![], false);
    until("turn 1", || turns(&root) >= 1 && !app.busy(&key)).await;

    // Between turns: the live stats change, and the orchestrator saves a lesson and notes.
    app.store.lock().unwrap().record_usage(&ws, "api", 40.0);
    let c1 = app.turn_context(&ws);
    app.save_lessons(&key, Some(&ws), Lessons { general: Some("LESSON-NEW"), dev: None, business: None, project: None }).unwrap();
    app.save_notes(&ws, Some("BRIEF-TWO"), Some("RULE-NEW")).unwrap();
    let (_, block, _) = app.prompt_for_turn(&ws, Some("s1"), false);
    let block = block.expect("the change goes in the message");
    assert!(block.contains("LESSON-NEW") && block.contains("BRIEF-TWO") && block.contains("RULE-NEW"), "{block}");
    app.submit_orchestrator(&key, "two", vec![], false);
    until("turn 2", || turns(&root) >= 2 && !app.busy(&key)).await;
    assert!(app.prompt_for_turn(&ws, Some("s1"), false).1.is_none(), "delivered once, not repeated");
    let m2 = message(&root, 2);
    assert!(m2.contains("[notes updated]") && m2.contains("LESSON-NEW") && m2.contains("RULE-NEW"), "turn 2's message: {m2}");
    assert!(!message(&root, 1).contains("[notes updated]"));

    // More usage, then the user hands off: the handoff turn resumes the same session.
    app.store.lock().unwrap().record_usage(&ws, "plan", 300.0);
    assert_ne!(c1, app.turn_context(&ws), "the [context] block did change");
    app.handoff(&key).unwrap();
    until("the handoff and the new session's first turn", || turns(&root) >= 4 && !app.busy(&key)).await;

    let s1 = system(&root, 1);
    assert!(s1.contains("BRIEF-ONE") && !s1.contains("LESSON-NEW"), "turn 1 ran on the notes of the time");
    for n in 2..=3 {
        assert_eq!(s1, system(&root, n), "turn {n}: the session's system prompt must stay byte-identical");
    }
    assert_eq!(args(&root, 2), args(&root, 3), "a handoff turn must pass the same arguments (tools, model, flags)");
    assert!(args(&root, 2).contains("--resume=s1"), "{}", args(&root, 2));
    // The new session after the handoff starts from today's notes.
    let s4 = system(&root, 4);
    assert!(s4.contains("LESSON-NEW") && s4.contains("BRIEF-TWO") && !s4.contains("BRIEF-ONE"), "{s4}");
    // The handed-off session is never resumed again: its bookkeeping is gone, the new one's is kept.
    assert!(!app.session_notes.lock().unwrap().contains_key("s1"), "old session's notes pruned at the handoff");
    assert!(!app.last_context.lock().unwrap().contains_key("s1"), "old session's [context] pruned at the handoff");
    assert!(app.session_notes.lock().unwrap().contains_key("s4"));
}

/// A turn that comes back under a new session id (a rewind, a fork, a resume that started
/// fresh) leaves the old session behind: its bookkeeping goes too.
#[tokio::test]
async fn a_turn_that_returns_a_new_session_id_prunes_the_old_one() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("newsid");
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.submit_orchestrator(&key, "one", vec![], false);
    until("turn 1", || turns(&root) >= 1 && !app.busy(&key)).await;
    assert!(app.session_notes.lock().unwrap().contains_key("s1") && app.last_context.lock().unwrap().contains_key("s1"));
    std::fs::write(root.join("sid.txt"), "s9").unwrap();
    app.submit_orchestrator(&key, "two", vec![], false);
    until("turn 2", || turns(&root) >= 2 && !app.busy(&key)).await;
    assert!(app.session_notes.lock().unwrap().contains_key("s9"));
    assert!(!app.session_notes.lock().unwrap().contains_key("s1"), "old session's notes pruned");
    assert!(!app.last_context.lock().unwrap().contains_key("s1"), "old session's [context] pruned");
}

/// A change in the notes stays waiting until a turn finished with it: a failed turn
/// delivered nothing, so the next one carries it again.
#[tokio::test]
async fn a_failed_turn_keeps_the_notes_update_waiting() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("notesfail");
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.submit_orchestrator(&key, "one", vec![], false);
    until("turn 1", || turns(&root) >= 1 && !app.busy(&key)).await;
    app.save_notes(&ws, Some("BRIEF-LATER"), None).unwrap();
    std::fs::write(root.join("fail.flag"), "").unwrap();
    app.submit_orchestrator(&key, "two", vec![], false);
    until("turn 2", || turns(&root) >= 2 && !app.busy(&key)).await;
    assert!(message(&root, 2).contains("BRIEF-LATER"), "the failing turn was given the update");
    std::fs::remove_file(root.join("fail.flag")).unwrap();
    app.submit_orchestrator(&key, "three", vec![], false);
    until("turn 3", || turns(&root) >= 3 && !app.busy(&key)).await;
    assert!(message(&root, 3).contains("BRIEF-LATER"), "a failed turn must not count as delivered: {}", message(&root, 3));
    app.submit_orchestrator(&key, "four", vec![], false);
    until("turn 4", || turns(&root) >= 4 && !app.busy(&key)).await;
    assert!(!message(&root, 4).contains("[notes updated]"), "delivered by a finished turn, not repeated");
    // The replaced session's bookkeeping goes with it.
    assert!(app.session_notes.lock().unwrap().contains_key("s1"));
    app.reset_orchestrator();
    assert!(app.session_notes.lock().unwrap().is_empty() && app.last_context.lock().unwrap().is_empty());
}

#[test]
fn the_update_block_lists_only_changed_and_emptied_sections() {
    let s = |v: &[(&str, &str)]| v.iter().map(|(h, t)| (h.to_string(), t.to_string())).collect::<Vec<_>>();
    let before = s(&[("Brief", "a"), ("Rules", "r"), ("Lessons", "x")]);
    assert_eq!(notes_update_block(&before, &before), None);
    let b = notes_update_block(&before, &s(&[("Brief", "a"), ("Lessons", "y")])).unwrap();
    assert!(b.contains("# Lessons\ny") && b.contains("# Rules\n(now empty)") && !b.contains("# Brief"), "{b}");
}

/// Open task files reach the orchestrator through [context] only: the block changes when
/// a task's Status or state does and not otherwise; the system prompts never change.
#[tokio::test]
async fn open_tasks_change_the_context_only_when_a_status_changes() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = app("tasks");
    let root = Path::new(&ws);
    let (o1, w1, c0) = (app.prompt_for_turn(&ws, None, false).0, app.worker_prompt(&ws), app.turn_context(&ws));
    assert!(!c0.contains("Open tasks"), "no tasks, no line: {c0}");
    crate::tasks::create(root, crate::tasks::Task { title: "parser".into(), status: "planning".into(), ..Default::default() }).unwrap();
    let c1 = app.turn_context(&ws);
    assert!(c1.contains("# Open tasks") && c1.contains("task-1 (open): parser. Status: planning"), "{c1}");
    assert_eq!(c1, app.turn_context(&ws), "nothing changed: same block, not re-sent");
    app.last_context.lock().unwrap().insert("s1".into(), c1.clone());
    assert!(app.context_for_turn(&ws, Some("s1"), false).is_none());
    let up = |u| crate::tasks::update(root, 1, u).unwrap();
    up(crate::tasks::Update { add_decisions: vec!["keep it small".into()], ..Default::default() });
    assert_eq!(c1, app.turn_context(&ws), "a decision alone doesn't touch the block");
    up(crate::tasks::Update { status: Some("building".into()), ..Default::default() });
    let c2 = app.turn_context(&ws);
    assert!(c2.contains("Status: building"), "{c2}");
    assert!(app.context_for_turn(&ws, Some("s1"), false).is_some(), "a Status change is sent");
    up(crate::tasks::Update { state: Some("done".into()), ..Default::default() });
    assert!(!app.turn_context(&ws).contains("Open tasks"), "a done task leaves the list");
    assert_eq!(o1, app.prompt_for_turn(&ws, None, false).0, "orchestrator system prompt must not change with tasks");
    assert_eq!(w1, app.worker_prompt(&ws), "thread system prompt must not change with tasks");
}

/// An orchestrator's handoff is small now that task files hold the state: no numeric cap
/// (prompt-audit #6), a pointer to the queue and task files, only what isn't in them. A thread has no task files,
/// so its handoff keeps the full-context request. Both are constants, picked by role.
#[test]
fn orchestrators_get_the_small_handoff_and_threads_the_full_one() {
    let (orch, thread) = (handoff_prompt(&orch_key("ws")), handoff_prompt("t-worker"));
    for want in ["Write only what is NOT in .orchestrator/", "Read .orchestrator/queue.md and the open task files", "NOT in .orchestrator/",
        "task_update", "decisions the user made in chat", "promised the user", "each thread's name and status"] {
        assert!(orch.contains(want), "missing {want:?}: {orch}");
    }
    assert!(!orch.contains("Be specific and complete"), "the orchestrator's long-form ask is gone");
    assert!(!orch.contains("SHORT") && !orch.contains("15 lines"), "no capitals or line cap: {orch}");
    assert!(thread.contains("Be specific and complete") && thread.contains("what's in progress and the exact next steps"), "{thread}");
    assert!(!thread.contains("15 lines") && !thread.contains(".orchestrator"), "a thread's handoff has no cap and no task files: {thread}");
}

/// After a handoff, an orchestrator's resume names its open tasks and queue.md; a thread's
/// doesn't (threads have no task tools).
#[tokio::test]
async fn an_orchestrator_resume_names_open_tasks_and_a_thread_resume_does_not() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = app("resume-tasks");
    let key = orch_key(&ws);
    assert_eq!(app.resume_tasks_note(&key), "", "no open task: nothing added");
    crate::tasks::create(Path::new(&ws), crate::tasks::Task { title: "a".into(), ..Default::default() }).unwrap();
    crate::tasks::create(Path::new(&ws), crate::tasks::Task { title: "b".into(), state: "done".into(), ..Default::default() }).unwrap();
    let n = app.resume_tasks_note(&key);
    assert!(n.contains("task-1") && n.contains(".orchestrator/queue.md") && !n.contains("task-2"), "{n}");
    assert_eq!(app.resume_tasks_note("t-worker"), "", "a thread's resume has no task note");
}

/// H1: the plan/API mix picks a session's backend once. A resumed session keeps it however
/// the usage split moves, so it never re-bills its prefix on the other side; a handoff picks again.
#[tokio::test]
async fn a_resumed_session_keeps_its_backend_when_the_mix_moves() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("sticky");
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.update_app_keys(&crate::test_seal(), &mut json!({"api_key": "sk-test-not-real"})).unwrap();
    app.set_mix_in(&ws, 5);
    assert_eq!(app.resolve_backend(&ws), "api", "no usage yet: API is behind the target");
    app.submit_orchestrator(&key, "one", vec![], false);
    until("turn 1", || turns(&root) >= 1 && !app.busy(&key)).await;
    assert!(on_api(&root, 1), "turn 1 started the session on api");

    // The split moves past the target: a new session would start on the plan side now.
    app.store.lock().unwrap().record_usage(&ws, "api", 50.0);
    assert_eq!(app.resolve_backend(&ws), "auto");
    app.submit_orchestrator(&key, "two", vec![], false);
    until("turn 2", || turns(&root) >= 2 && !app.busy(&key)).await;
    assert!(args(&root, 2).contains("--resume=s1"), "{}", args(&root, 2));
    assert!(on_api(&root, 2), "the resumed session must stay on api");

    // The handoff turn still resumes s1 (same side); the new session picks again.
    app.handoff(&key).unwrap();
    until("the handoff and the new session's first turn", || turns(&root) >= 4 && !app.busy(&key)).await;
    assert!(on_api(&root, 3), "the handoff turn resumes s1 on its backend");
    assert!(!args(&root, 4).contains("--resume=") && !on_api(&root, 4), "the new session follows the mix: {}", args(&root, 4));
}

/// H1: after an auto turn fell back to the API, the session stays on api; mix 0, mix 10
/// and a removed API key override the stored backend at once; a thread keeps its own.
#[test]
fn the_stored_backend_follows_a_fallback_and_yields_to_clear_intent() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _root) = app("sticky-rules");
    let used = |b: &str| crate::runner::TurnResult { backend_used: b.into(), ..Default::default() };
    assert_eq!(fallback_backend("auto", &used("api")).as_deref(), Some("api"), "auto that ran on the API stays there");
    assert_eq!(fallback_backend("auto", &used("plan")), None);
    assert_eq!(fallback_backend("plan", &used("plan")), None);

    app.update_app_keys(&crate::test_seal(), &mut json!({"api_key": "sk-test-not-real"})).unwrap();
    app.set_mix_in(&ws, 5);
    app.store.lock().unwrap().record_usage(&ws, "api", 50.0);
    assert_eq!(app.resolve_backend(&ws), "auto");
    assert_eq!(app.sticky_backend(&ws, "api", Some("s1")), "api", "a resumed session keeps its backend");
    assert_eq!(app.sticky_backend(&ws, "api", None), "auto", "a new session follows the mix");
    assert_eq!(app.sticky_backend(&ws, "", Some("s1")), "auto", "nothing stored: the mix");
    let row = ThreadRow { workspace: ws.clone(), session_id: Some("t1".into()), session_backend: "api".into(), ..Default::default() };
    assert_eq!(app.thread_backend_for(&row, Some("t1")), "api", "a thread's resumed session keeps its backend");
    assert_eq!(app.thread_backend_for(&row, None), "auto");

    app.set_mix_in(&ws, 0);
    assert_eq!(app.sticky_backend(&ws, "api", Some("s1")), "plan", "mix 0 moves even a resumed session to the plan");
    app.set_mix_in(&ws, 10);
    assert_eq!(app.sticky_backend(&ws, "auto", Some("s1")), "api", "mix 10 moves it to the API");
    app.set_mix_in(&ws, 5);
    app.settings.write().unwrap().api_key.clear();
    assert_eq!(app.sticky_backend(&ws, "api", Some("s1")), "plan", "no API key: the plan");
}

/// H2: an orchestrator session's system prompt stays byte-identical across an app restart.
/// The notes and settings text it started with are kept with the session; changes made
/// since reach it once, as [notes updated] / [settings updated] blocks in the message.
#[tokio::test]
async fn a_resumed_orchestrator_keeps_its_prompt_across_a_restart() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("restart");
    let key = orch_key(&ws);
    app.claim_orchestrator(&ws);
    app.save_notes(&ws, Some("BRIEF-ONE"), None).unwrap();
    app.submit_orchestrator(&key, "one", vec![], false);
    until("turn 1", || turns(&root) >= 1 && !app.busy(&key)).await;
    drop(app);

    // Restart, then the brief and a setting change before the session goes on.
    let app = reopen(&root);
    app.save_notes(&ws, Some("BRIEF-TWO"), None).unwrap();
    app.set_mix_in(&ws, 7);
    app.submit_orchestrator(&key, "two", vec![], false);
    until("turn 2", || turns(&root) >= 2 && !app.busy(&key)).await;
    assert!(args(&root, 2).contains("--resume=s1"), "{}", args(&root, 2));
    assert_eq!(system(&root, 1), system(&root, 2), "the resumed session's system prompt must stay byte-identical");
    let m2 = message(&root, 2);
    assert!(m2.contains("[notes updated]") && m2.contains("BRIEF-TWO"), "turn 2's message: {m2}");
    assert!(m2.contains("[settings updated]") && m2.contains("about 7/10"), "turn 2's message: {m2}");
    drop(app);

    // Restart again: both were delivered, so nothing is sent twice.
    let app = reopen(&root);
    app.submit_orchestrator(&key, "three", vec![], false);
    until("turn 3", || turns(&root) >= 3 && !app.busy(&key)).await;
    assert_eq!(system(&root, 1), system(&root, 3));
    let m3 = message(&root, 3);
    assert!(!m3.contains("[notes updated]") && !m3.contains("[settings updated]"), "delivered once: {m3}");
}

/// H2: a thread's system prompt is fixed for its session. A change in the project rules
/// reaches it once, as a [rules updated] block; a new session after a handoff starts on them.
#[tokio::test]
async fn a_thread_keeps_its_prompt_and_gets_new_rules_once() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("thread-rules");
    app.save_notes(&ws, None, Some("RULE-ONE")).unwrap();
    app.create_thread(&ws, "worker", None, None, None, None).unwrap();
    app.send_to_thread("worker", "one", "you", vec![], false).unwrap();
    until("turn 1", || turns(&root) >= 1 && !app.busy("worker")).await;
    assert!(system(&root, 1).contains("RULE-ONE"));

    app.save_notes(&ws, None, Some("RULE-TWO")).unwrap();
    app.send_to_thread("worker", "two", "you", vec![], false).unwrap();
    until("turn 2", || turns(&root) >= 2 && !app.busy("worker")).await;
    assert!(args(&root, 2).contains("--resume=s1"), "{}", args(&root, 2));
    assert_eq!(system(&root, 1), system(&root, 2), "the thread's system prompt must stay byte-identical");
    let m2 = message(&root, 2);
    assert!(m2.contains("[rules updated]") && m2.contains("RULE-TWO"), "turn 2's message: {m2}");
    drop(app);

    let app = reopen(&root);
    app.send_to_thread("worker", "three", "you", vec![], false).unwrap();
    until("turn 3", || turns(&root) >= 3 && !app.busy("worker")).await;
    assert_eq!(system(&root, 1), system(&root, 3));
    assert!(!message(&root, 3).contains("[rules updated]"), "delivered once: {}", message(&root, 3));

    // A handoff turn still resumes s1 on its prompt; the new session starts on today's rules.
    app.handoff("worker").unwrap();
    until("the handoff and the new session's first turn", || turns(&root) >= 5 && !app.busy("worker")).await;
    assert_eq!(system(&root, 1), system(&root, 4), "the handoff turn resumes s1 on its prompt");
    let s5 = system(&root, 5);
    assert!(s5.contains("RULE-TWO") && !s5.contains("RULE-ONE"), "{s5}");
    assert!(!message(&root, 5).contains("[rules updated]"), "a new session has the rules in its prompt");
}

/// H1 for threads: a thread's session records the backend it started on and keeps it when
/// the mix moves; an auto turn that fell back to the API keeps the session on the API.
#[tokio::test]
async fn a_threads_session_keeps_its_backend_and_its_fallback() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("thread-sticky");
    app.update_app_keys(&crate::test_seal(), &mut json!({"api_key": "sk-test-not-real"})).unwrap();
    app.set_mix_in(&ws, 5);
    app.create_thread(&ws, "a", None, None, None, None).unwrap();
    app.send_to_thread("a", "one", "you", vec![], false).unwrap();
    until("a's turn 1", || turns(&root) >= 1 && !app.busy("a")).await;
    assert!(on_api(&root, 1), "no usage yet: a's session starts on api");
    app.store.lock().unwrap().record_usage(&ws, "api", 50.0);
    assert_eq!(app.resolve_backend(&ws), "auto");
    app.send_to_thread("a", "two", "you", vec![], false).unwrap();
    until("a's turn 2", || turns(&root) >= 2 && !app.busy("a")).await;
    assert!(args(&root, 2).contains("--resume=s1") && on_api(&root, 2), "a's resumed session must stay on api");

    // b starts on auto; the plan is limited, so the turn goes on on the API in the same session.
    std::fs::write(root.join("limit.flag"), "").unwrap();
    app.create_thread(&ws, "b", None, None, None, None).unwrap();
    app.send_to_thread("b", "one", "you", vec![], false).unwrap();
    until("b's turn and its API retry", || turns(&root) >= 4 && !app.busy("b")).await;
    assert!(!on_api(&root, 3) && on_api(&root, 4), "plan first, then the API");
    std::fs::remove_file(root.join("limit.flag")).unwrap();
    assert_eq!(app.resolve_backend(&ws), "auto");
    app.send_to_thread("b", "two", "you", vec![], false).unwrap();
    until("b's turn 2", || turns(&root) >= 5 && !app.busy("b")).await;
    assert!(args(&root, 5).contains("--resume=s3") && on_api(&root, 5), "after the fallback b stays on api: {}", args(&root, 5));
}

/// H5: changing a thread's model never resumes its conversation on the new model (that
/// re-bills the whole prefix): the old model writes a handoff, and a new session starts on
/// the new one. The same model, an effort change or a thread with no session change in place.
#[tokio::test]
async fn a_model_change_hands_off_to_a_new_session() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("model-change");
    let model = |n: &str| app.store.lock().unwrap().get(n).unwrap().model.clone();
    app.create_thread(&ws, "worker", None, None, Some("sonnet"), None).unwrap();
    app.send_to_thread("worker", "one", "you", vec![], false).unwrap();
    until("turn 1", || turns(&root) >= 1 && !app.busy("worker")).await;

    // Same model and an effort change: in place, no new session.
    app.configure_thread("worker", None, Some("sonnet"), Some("low")).unwrap();
    assert!(!app.busy("worker") && turns(&root) == 1, "no handoff for the same model");
    assert_eq!(app.store.lock().unwrap().get("worker").unwrap().effort, "low");

    app.configure_thread("worker", None, Some("opus"), None).unwrap();
    app.send_to_thread("worker", "SECOND-TASK", "you", vec![], false).unwrap();
    until("the second task ran", || {
        !app.busy("worker") && (1..=turns(&root)).any(|n| message(&root, n).contains("SECOND-TASK"))
    })
    .await;
    for n in 1..=turns(&root) {
        let a = args(&root, n);
        assert!(!(a.contains("--resume=s1") && a.contains("--model opus")), "turn {n} resumed s1 on the new model: {a}");
    }
    let n = (1..=turns(&root)).find(|&n| message(&root, n).contains("SECOND-TASK")).unwrap();
    assert!(args(&root, n).contains("--model opus") && !args(&root, n).contains("--resume=s1"), "{}", args(&root, n));
    assert!(args(&root, 2).contains("--resume=s1") && args(&root, 2).contains("--model sonnet"), "the handoff ran on the old model: {}", args(&root, 2));
    assert_eq!(model("worker"), "opus");
    assert!(app.store.lock().unwrap().get("worker").unwrap().next_model.is_none());

    // No session yet: the new model applies at once.
    let before = turns(&root);
    app.create_thread(&ws, "fresh", None, None, Some("sonnet"), None).unwrap();
    app.configure_thread("fresh", None, Some("opus"), None).unwrap();
    assert_eq!(model("fresh"), "opus");
    assert!(!app.busy("fresh") && turns(&root) == before, "nothing to hand off");
}

/// A thread moved between the cloud and local keeps its session, but not the prompt that
/// session froze: its next turn builds the prompt for the new backend (no cloud Bash note on
/// a local thread). The model applies at once: a backend change moves the thread now.
#[tokio::test]
async fn a_backend_change_drops_the_frozen_prompt() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("backend-change");
    let row = |n: &str| app.store.lock().unwrap().get(n).unwrap().clone();
    app.create_thread(&ws, "worker", None, None, Some("sonnet"), None).unwrap();
    app.send_to_thread("worker", "one", "you", vec![], false).unwrap();
    until("turn 1", || turns(&root) >= 1 && !app.busy("worker")).await;
    assert!(!row("worker").prompt_frozen.is_empty(), "turn 1 froze its prompt");

    app.update_settings(&json!({"local_enabled": true, "local_models": ["tiny-model"]})).unwrap();
    app.configure_thread("worker", None, Some("local:tiny-model"), None).unwrap();
    let r = row("worker");
    assert_eq!((r.backend.as_str(), r.model.as_str()), ("local", "tiny-model"));
    assert!(r.next_model.is_none() && !app.busy("worker"), "moved at once, no handoff");
    assert!(r.prompt_frozen.is_empty() && r.rules_seen.is_empty() && r.session_backend.is_empty(), "{} | {} | {}", r.prompt_frozen.len(), r.rules_seen, r.session_backend);
}

/// The settings path always sends a backend. A cloud backend that differs from the row's
/// (plan vs auto) changes nothing for the session, so a model change still hands off (H5).
#[tokio::test]
async fn a_cloud_backend_with_a_model_change_still_hands_off() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("cloud-backend");
    let row = |n: &str| app.store.lock().unwrap().get(n).unwrap().clone();
    app.create_thread(&ws, "worker", None, None, Some("sonnet"), None).unwrap();
    app.send_to_thread("worker", "one", "you", vec![], false).unwrap();
    until("turn 1", || turns(&root) >= 1 && !app.busy("worker")).await;
    let other = if row("worker").backend == "plan" { "api" } else { "plan" };

    app.configure_thread("worker", Some(other), Some("opus"), None).unwrap();
    let r = row("worker");
    assert_eq!((r.model.as_str(), r.next_model.as_deref()), ("sonnet", Some("opus")), "handed off, not applied in place");
    assert!(!r.prompt_frozen.is_empty(), "not a real backend change: the session keeps its prompt");
    until("the handoff", || !app.busy("worker") && row("worker").next_model.is_none()).await;
    assert!(args(&root, 2).contains("--resume=s1") && args(&root, 2).contains("--model sonnet"), "{}", args(&root, 2));
    assert_eq!(row("worker").model, "opus");
}

/// Making the workspace a business one reaches its threads' running sessions: their next
/// turn builds the prompt (and backend) for the new kind.
#[tokio::test]
async fn a_workspace_kind_change_drops_threads_frozen_prompts() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, root) = app("kind-change");
    let row = |n: &str| app.store.lock().unwrap().get(n).unwrap().clone();
    app.create_thread(&ws, "worker", None, None, Some("sonnet"), None).unwrap();
    app.send_to_thread("worker", "one", "you", vec![], false).unwrap();
    until("turn 1", || turns(&root) >= 1 && !app.busy("worker")).await;
    assert!(!row("worker").prompt_frozen.is_empty());

    app.set_workspace_kind("development").unwrap();
    assert!(!row("worker").prompt_frozen.is_empty(), "no change of kind, nothing dropped");
    app.set_workspace_kind("business").unwrap();
    let r = row("worker");
    assert!(r.prompt_frozen.is_empty() && r.rules_seen.is_empty() && r.session_backend.is_empty(), "{} | {} | {}", r.prompt_frozen.len(), r.rules_seen, r.session_backend);
    assert_eq!(r.session_id.as_deref(), Some("s1"), "the session itself goes on");
}
