//! Compress lessons, the wiring (Brain v2 D18, S6). The window's "Compress lessons" button
//! (IPC `lessons_compress`, window only) starts one cheap thread for one Brain; while it runs
//! a second click starts nothing (`tidy::compress_begin`'s guard, held here until the thread's
//! work is over). The thread gets the Brain's lessons in its brief, reads only, and has one
//! extra tool, `brain_compress_propose`, which makes its one proposal a card for the user
//! (`App::brain_compress_propose`). It has no write, tidy or apply tool (`compress_tools`);
//! only the user applies the card, in the window.

use super::brain_policy::{COMPRESS_BUILTIN, COMPRESS_DENY};
use super::brain_tidy_app::{tidy_card_open, tidy_key};
use super::App;
use crate::brain::{self, Brain, Scope};
use crate::brain_tidy::{self as tidy, RunGuard};
use crate::config::MODEL_SONNET;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// One run: its thread's creation time, its Brain, and the guard that holds the Brain's one
/// run slot.
struct Run {
    created: u64,
    /// Its one turn has started (a second one is refused).
    turned: bool,
    ws: String,
    scope: String,
    _guard: RunGuard,
}

/// What the user is told when a run can't go on (a usage limit, a restart, a second turn).
pub(crate) const COMPRESS_STOPPED: &str = "this Compress lessons run stopped: click Compress lessons again to start a new one";

/// Runs in flight, by (the app's data dir, thread name): thread names are only unique within
/// one app. A run ends when its thread's work is over or the thread is gone (`compress_sweep`).
type Runs = Vec<((PathBuf, String), Run)>;
static RUNS: Mutex<Runs> = Mutex::new(Vec::new());

fn runs() -> std::sync::MutexGuard<'static, Runs> {
    RUNS.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    /// IPC `lessons_compress` (the window's "Compress lessons"; never over HTTP or the phone):
    /// start one Sonnet thread for the Brain `scope` ("ws": the workspace's, or "central") of
    /// workspace `ws` ("": the window's; else one of the open workspaces, as the lessons card
    /// in Needs you sends its own). Refused while a run for that Brain is going, while a tidy
    /// card for it waits for the user, in a shared workspace, and when the Brain has no lessons.
    pub fn lessons_compress(self: &Arc<Self>, _seal: &crate::WindowSeal, scope: &str, ws: &str) -> Result<Value, String> {
        let ws = if ws.trim().is_empty() {
            self.workspace()
        } else {
            let open = self.store.lock().unwrap().open_workspaces.clone();
            open.into_iter().find(|w| crate::workspaces::same(w, ws)).ok_or("that workspace isn't open")?
        };
        if ws.is_empty() {
            return Err("no workspace is open".into());
        }
        let sc = match scope {
            "ws" => Scope::Workspace(PathBuf::from(&ws)),
            "central" => Scope::Central(self.paths.data_dir.clone()),
            other => return Err(format!("unknown Brain scope {other:?}")),
        };
        if self.exposure(&ws) == crate::exposure::Exposure::Shared {
            return Err("Compress lessons isn't available in a shared workspace".into());
        }
        let key = tidy_key(&ws, scope);
        if tidy_card_open(&self.store.lock().unwrap().needs, &key) {
            return Err("a Brain tidy card for this Brain is waiting in Needs you: answer it first".into());
        }
        let lessons: Vec<(String, brain::Note)> = Brain::open_read(&sc)?.ok_or("that Brain doesn't exist yet")?.list()
            .into_iter().filter(|(r, n)| brain::is_lesson(n) && !brain::is_mirror(r, n)).collect();
        if lessons.is_empty() {
            return Err("this Brain has no lessons to compress".into());
        }
        self.compress_sweep();
        let guard = tidy::compress_begin(&key).ok_or("Compress lessons is already running for this Brain")?;
        let name = self.compress_thread_name(scope)?;
        let row = self.create_thread(&ws, &name, None, Some("plan"), Some(MODEL_SONNET), Some("medium"))?;
        {
            // On the record too, so a restart still knows it (never resumed, never an ordinary thread).
            let mut st = self.store.lock().unwrap();
            if let Some(t) = st.get_mut(&name) {
                t.compress = true;
            }
            st.save();
        }
        runs().push(((self.paths.data_dir.clone(), name.clone()), Run { created: row.created_at.to_bits(), turned: false, ws, scope: scope.to_string(), _guard: guard }));
        // The brief is the app's text, not the user's words: it comes from "orchestrator" like any
        // spawn. Marked as the brief: the queue refuses every other message to this thread.
        let brief = super::Queued { id: String::new(), text: compress_brief(&lessons), sender: "orchestrator".into(), attach: vec![], fork: None, compress_brief: true, ..Default::default() };
        self.deliver(&name, brief, false);
        self.touch();
        Ok(json!({"thread": name, "lessons": lessons.len()}))
    }

    /// A free thread name for a run: `compress-<scope>`, or with a number when an earlier run's
    /// thread is still there (the app never deletes a thread).
    fn compress_thread_name(&self, scope: &str) -> Result<String, String> {
        let st = self.store.lock().unwrap();
        let base = format!("compress-{scope}");
        std::iter::once(base.clone()).chain((2..100).map(|i| format!("{base}-{i}")))
            .find(|n| st.get(n).is_none()).ok_or_else(|| "too many old compress threads: delete some".to_string())
    }

    /// End this app's runs whose thread's work is over or whose thread is gone (their guards drop).
    fn compress_sweep(&self) {
        // RUNS and the store are never held together: read, judge, then drop the dead ones.
        let mine: Vec<(String, u64)> = runs().iter().filter(|((d, _), _)| *d == self.paths.data_dir).map(|((_, n), r)| (n.clone(), r.created)).collect();
        let dead: Vec<(String, u64)> = mine.into_iter().filter(|(n, c)| !self.compress_live(n, *c)).collect();
        runs().retain(|((d, n), r)| !(*d == self.paths.data_dir && dead.iter().any(|(x, c)| x == n && *c == r.created)));
    }

    pub(super) fn compress_end(&self, name: &str) {
        runs().retain(|((d, n), _)| !(*d == self.paths.data_dir && n == name));
    }

    /// The run's thread still exists (same creation time, on Claude) and has work running or
    /// waiting (a paused workspace holds the brief until it's resumed).
    fn compress_live(&self, name: &str, created: u64) -> bool {
        let same = self.store.lock().unwrap().get(name).is_some_and(|t| t.created_at.to_bits() == created && t.backend != "local");
        same && (self.busy(name) || self.queues.lock().unwrap().get(name).is_some_and(|q| !q.is_empty()))
    }

    /// The run of session `key` (its Brain: workspace and scope): only the thread the window
    /// started (name and creation time, not local), while its work goes. None for every other session.
    fn compress_run(&self, key: &str) -> Option<(String, String)> {
        let (created, ws, scope) = runs().iter().find(|((d, n), _)| *d == self.paths.data_dir && n == key)
            .map(|(_, r)| (r.created, r.ws.clone(), r.scope.clone()))?;
        self.compress_live(key, created).then_some((ws, scope))
    }

    /// Is session `key` a Compress lessons run's thread? (The MCP gate: `Audience::CompressRun`
    /// and `compress_tools(Run)`.)
    pub(crate) fn is_compress_thread(&self, key: &str) -> bool {
        self.compress_run(key).is_some()
    }

    /// MCP `brain_compress_propose`: the run's one proposal, for its own Brain (never one
    /// named in the arguments).
    pub(crate) fn compress_run_propose(&self, key: &str, args: &Value) -> Result<String, String> {
        let (ws, scope) = self.compress_run(key).ok_or("only the thread a \"Compress lessons\" run started can propose, while its run goes")?;
        self.brain_compress_propose(key, &ws, &scope, args)
    }

    /// Is `name` a compress thread: flagged on its record, or a run's thread in memory?
    pub(super) fn compress_flagged(&self, name: &str) -> bool {
        // One lock at a time (RUNS is taken before the store elsewhere: never hold the store here).
        let on_record = self.store.lock().unwrap().get(name).is_some_and(|t| t.compress);
        on_record || runs().iter().any(|((d, n), _)| *d == self.paths.data_dir && n == name)
    }

    /// A turn's strict MCP (only the app's server, none of the user's or the project's): the
    /// setup thread and every compress thread.
    pub(super) fn strict_mcp_for(&self, name: &str) -> bool {
        self.is_setup_thread(name) || self.compress_flagged(name)
    }

    /// Before any turn of thread `name` (thread_turn, first): a compress thread runs only as
    /// its run's one turn, the same thread the window started. Anything else (no run in memory
    /// after a restart, an ended run, a second turn) is refused and ends the run: a compress
    /// thread never runs with ordinary tools. Other threads: Ok.
    pub(super) fn compress_turn_gate(&self, name: &str) -> Result<(), String> {
        if !self.compress_flagged(name) {
            return Ok(());
        }
        let created = self.store.lock().unwrap().get(name).map(|t| t.created_at.to_bits());
        let ok = {
            let mut r = runs();
            match r.iter_mut().find(|((d, n), run)| *d == self.paths.data_dir && n == name && Some(run.created) == created && !run.turned) {
                Some((_, run)) => {
                    run.turned = true;
                    true
                }
                None => false,
            }
        };
        if ok {
            return Ok(());
        }
        self.compress_stopped(name);
        Err(COMPRESS_STOPPED.into())
    }

    /// A compress thread's turn is over (done, failed or stopped): its run ends, so the button
    /// is free again (the app state says so).
    pub(super) fn compress_turn_over(&self, name: &str) {
        let turned = runs().iter().any(|((d, n), r)| *d == self.paths.data_dir && n == name && r.turned);
        if turned {
            self.compress_end(name);
            self.touch();
        }
    }

    /// End `name`'s run (if any), drop what waits for it, and tell the user to click again.
    pub(super) fn compress_stopped(&self, name: &str) {
        self.compress_end(name);
        self.queues.lock().unwrap().remove(name);
        self.hub.emit(name, json!({"kind": "notice", "text": COMPRESS_STOPPED}));
        self.hub.broadcast(json!({"kind": "toast", "text": COMPRESS_STOPPED}));
        self.touch();
    }

    /// The Brains (`tidy_key`) with a run going, for the window's state: the button shows
    /// "running" from this, and is free again once the run ends.
    pub(super) fn compress_running(&self) -> Vec<String> {
        let all: Vec<(String, u64, String, String)> = runs().iter().filter(|((d, _), _)| *d == self.paths.data_dir)
            .map(|((_, n), r)| (n.clone(), r.created, r.ws.clone(), r.scope.clone())).collect();
        all.into_iter().filter(|(n, c, _, _)| self.compress_live(n, *c)).map(|(_, _, ws, scope)| tidy_key(&ws, &scope)).collect()
    }

    /// A thread turn's (built-in tools, --disallowedTools): a run's thread reads only
    /// (`COMPRESS_BUILTIN`, plus `COMPRESS_DENY` on top of the role's), whatever else allows
    /// more (fail closed). Any other session keeps its lists unchanged.
    pub(super) fn compress_turn_tools(&self, name: &str, (tools, mut deny): (Option<String>, Vec<String>)) -> (Option<String>, Vec<String>) {
        if !self.compress_flagged(name) {
            return (tools, deny);
        }
        for d in COMPRESS_DENY {
            if !deny.iter().any(|x| x == d) {
                deny.push(d.to_string());
            }
        }
        (Some(COMPRESS_BUILTIN.to_string()), deny)
    }
}

/// The run thread's brief: what to do, the rules the app checks, and every lesson (path,
/// pinned, title, body; redacted as in prompts).
fn compress_brief(lessons: &[(String, brain::Note)]) -> String {
    let mut s = String::from("Compress lessons. The user asked to make this Brain's lessons shorter. Read them below, \
then call brain_compress_propose exactly once with your changes: archive (duplicates or obsolete lessons), merge \
(several lessons into one), tighten (the same lesson, shorter) or gist (a one-line summary, 200 characters at most, \
shown in prompts instead of the full text). Rules the app checks (it refuses the whole proposal otherwise): keep \
every sentence that has never, always, must, banned, do not or don't, word for word; never gist or archive a pinned \
lesson or one with those words. Nothing changes until the user approves your card. Don't edit any file. When done, \
reply with one line saying what you proposed.\n\nLessons:\n");
    for (rel, n) in lessons {
        s.push_str(&format!("\n--- {rel}{}\n# {}\n{}\n", if n.pinned { " (pinned)" } else { "" }, crate::vault::redact(n.title.trim()), crate::vault::redact(n.body.trim())));
    }
    s
}

/// Tests: a paused workspace (no turn runs) whose Brain holds two lessons.
#[cfg(test)]
pub(crate) fn compress_test_app() -> (Arc<App>, String, String) {
    let (app, ws, orch) = super::v1_test_app();
    let b = Brain::open(&Scope::Workspace(PathBuf::from(&ws))).unwrap();
    for (t, body) in [("Palette", "Use the warm palette for headers."), ("Palette again", "Headers use the warm palette.")] {
        b.write(&brain::Note { title: t.into(), kind: brain::Kind::Fact, tags: vec!["lesson".into()], body: body.into(), source: "test".into(), ..Default::default() }).unwrap();
    }
    (app, ws, orch)
}

#[cfg(test)]
impl App {
    /// Tests: a turn's built-in tools and deny list for thread `name` with no role.
    pub(crate) fn compress_turn_tools_for_test(&self, name: &str) -> (Option<String>, Vec<String>) {
        self.compress_turn_tools(name, (None, vec![]))
    }

    /// Tests: thread `name`'s turn is over and nothing waits for it.
    pub(crate) fn end_thread_work_for_test(&self, name: &str) {
        self.queues.lock().unwrap().remove(name);
        self.workers.lock().unwrap().remove(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn threads(app: &App) -> Vec<String> {
        app.store.lock().unwrap().threads.iter().map(|t| t.name.clone()).filter(|n| n.starts_with("compress-")).collect()
    }

    /// D18: one click starts one Sonnet thread with the lessons in its brief; a second click
    /// while it runs starts nothing; once its work is gone, a click starts a new run.
    #[tokio::test]
    async fn compress_button_spawns_exactly_one_thread() {
        let (app, ws, _) = compress_test_app();
        let seal = crate::test_seal();
        let r = app.lessons_compress(&seal, "ws", "").unwrap();
        assert_eq!((r["thread"].as_str(), r["lessons"].as_u64()), (Some("compress-ws"), Some(2)));
        assert_eq!(threads(&app), ["compress-ws"]);
        let t = app.store.lock().unwrap().get("compress-ws").unwrap().clone();
        assert_eq!((t.model.as_str(), t.backend.as_str()), (MODEL_SONNET, "plan"), "a cheap Claude thread");
        let brief = app.queues.lock().unwrap().get("compress-ws").and_then(|q| q.front().map(|m| m.text.clone())).unwrap_or_default();
        assert!(brief.contains("brain_compress_propose") && brief.contains("Use the warm palette for headers.") && brief.contains("Headers use the warm palette."), "{brief}");
        assert!(app.is_compress_thread("compress-ws"));
        for _ in 0..3 {
            let e = app.lessons_compress(&seal, "ws", "").unwrap_err();
            assert!(e.contains("already running"), "{e}");
        }
        tokio::task::yield_now().await;
        assert!(app.lessons_compress(&seal, "ws", "").unwrap_err().contains("already running"), "still running after the worker looked at its queue");
        assert_eq!(threads(&app), ["compress-ws"], "a second click while it runs spawns none");
        // The run's work is gone (its turn is over): the run ends and a click starts a new one.
        app.end_thread_work_for_test("compress-ws");
        assert!(!app.is_compress_thread("compress-ws"), "an ended run's thread proposes nothing");
        app.lessons_compress(&seal, "ws", "").unwrap();
        assert_eq!(threads(&app), ["compress-ws", "compress-ws-2"], "the old thread stays; the new run gets its own");
        // The central Brain has no lessons here; an unknown scope is refused.
        assert!(app.lessons_compress(&seal, "central", "").is_err());
        assert!(app.lessons_compress(&seal, "other", "").is_err());
        // The lessons card names its workspace: only an open one, and that Brain's run is the same run.
        assert!(app.lessons_compress(&seal, "ws", "C:/not/open").unwrap_err().contains("isn't open"));
        assert!(app.lessons_compress(&seal, "ws", &ws).unwrap_err().contains("already running"), "the card's click is the same Brain's run");
        assert_eq!(threads(&app).len(), 2);
    }

    fn started(app: &Arc<App>) -> String {
        app.lessons_compress(&crate::test_seal(), "ws", "").unwrap()["thread"].as_str().unwrap().to_string()
    }

    /// Review MED 1: a run's thread loads no MCP server but the app's (strict MCP), like the
    /// setup thread; ordinary threads keep the user's servers.
    #[tokio::test]
    async fn compress_thread_runs_with_strict_mcp() {
        let (app, ws, _) = compress_test_app();
        let name = started(&app);
        assert!(app.strict_mcp_for(&name), "the run's thread is strict");
        app.create_thread(&ws, "w1", None, None, None, None).unwrap();
        assert!(!app.strict_mcp_for("w1"), "an ordinary thread isn't");
        // Its record says so even with no run in memory (after a restart).
        app.compress_end(&name);
        assert!(app.strict_mcp_for(&name), "a compress thread stays strict without its run");
        let src = include_str!("../app.rs");
        assert!(src.contains("SessionPolicy::private(self.permission_for(&pre), self.strict_mcp_for(name), None)"), "the thread turn passes strict_mcp_for");
    }

    /// Review MED 2: a usage limit never schedules a compress thread to continue by itself;
    /// its run ends and the user is told to click again.
    #[tokio::test]
    async fn compress_thread_not_resumed_after_limit() {
        let (app, _, _) = compress_test_app();
        let name = started(&app);
        let msg = super::super::Queued { text: "x".into(), sender: "orchestrator".into(), ..Default::default() };
        let r = crate::runner::TurnResult { is_error: true, limited: true, resets_at: Some(crate::store::now() + 60.0), ..Default::default() };
        // As the thread turn calls it: with the record's flag, under the store lock (so it must
        // not take that lock itself: a deadlock would hang here).
        let note = {
            let st = app.store.lock().unwrap();
            let flag = st.get(&name).unwrap().compress;
            app.resume_after_limit(&name, &msg, &r, flag).unwrap_or_default()
        };
        assert!(note.contains("click Compress lessons again"), "{note}");
        assert!(!app.resumes.lock().unwrap().contains_key(&name), "no resume scheduled");
        assert!(!app.is_compress_thread(&name), "its run ended");
        // Control: an ordinary thread still continues by itself.
        app.create_thread(&app.workspace(), "w1", None, None, None, None).unwrap();
        app.resume_after_limit("w1", &msg, &r, false).unwrap();
        let src = include_str!("../app.rs");
        assert!(src.contains("notes.extend(self.resume_after_limit(name, msg, r, row.compress));"), "the thread turn passes the record's flag");
        assert!(app.resumes.lock().unwrap().contains_key("w1"));
    }

    /// Review MED 2: resumes saved for an update never bring a compress thread back.
    #[tokio::test]
    async fn compress_thread_not_restored_after_update() {
        let (app, _, _) = compress_test_app();
        let name = started(&app);
        app.create_thread(&app.workspace(), "w1", None, None, None, None).unwrap();
        let at = crate::store::now() + 120.0;
        std::fs::write(app.resumes_file(), json!({name.clone(): {"at": at, "sender": "orchestrator"}, "w1": {"at": at, "sender": "orchestrator"}}).to_string()).unwrap();
        app.restore_resumes_after_update();
        let m = app.resumes.lock().unwrap();
        assert!(m.contains_key("w1"), "control: an ordinary thread is restored");
        assert!(!m.contains_key(&name), "a compress thread is never restored");
    }

    /// Review MED 2: a turn on a compress thread runs only as its run's one turn. With no run
    /// in memory (a restart, or the run ended), or for a second turn, it is refused, never run
    /// with ordinary tools; thread_turn checks this before anything else.
    #[tokio::test]
    async fn stale_compress_thread_turn_refused() {
        let (app, _, _) = compress_test_app();
        let name = started(&app);
        assert!(app.store.lock().unwrap().get(&name).unwrap().compress, "the record is flagged (survives a restart)");
        app.compress_turn_gate(&name).unwrap();
        let e = app.compress_turn_gate(&name).unwrap_err();
        assert!(e.contains("click Compress lessons again"), "a second turn is refused: {e}");
        let name2 = { app.end_thread_work_for_test(&name); started(&app) };
        app.compress_end(&name2); // as after a restart: the record, no run in memory
        assert!(app.compress_turn_gate(&name2).unwrap_err().contains("click Compress lessons again"));
        app.create_thread(&app.workspace(), "w1", None, None, None, None).unwrap();
        app.compress_turn_gate("w1").unwrap();
        let src = include_str!("../app.rs");
        let body = &src[src.find("async fn thread_turn(").unwrap()..];
        let first = body.find("compress_turn_gate(name)").expect("thread_turn calls the gate");
        assert!(first < body.find("wait_local_slot").unwrap() && first < body.find("r.status = \"running\"").unwrap(), "the gate comes first");
    }

    /// Review LOW 3: no one sends a compress thread a message (the orchestrator, another
    /// session or the user); its brief is the app's.
    #[tokio::test]
    async fn send_to_compress_thread_refused() {
        let (app, _, _) = compress_test_app();
        let name = started(&app);
        for sender in ["orchestrator", "you", "app"] {
            let e = app.send_to_thread(&name, "propose something else", sender, vec![], false).unwrap_err();
            assert!(e.contains("Compress lessons"), "{sender}: {e}");
        }
        app.create_thread(&app.workspace(), "w1", None, None, None, None).unwrap();
        app.send_to_thread("w1", "hi", "orchestrator", vec![], false).unwrap();
    }

    fn queued(app: &App, name: &str) -> Vec<String> {
        app.queues.lock().unwrap().get(name).map(|q| q.iter().map(|m| m.text.clone()).collect()).unwrap_or_default()
    }

    /// Re-review MED: a phone or web client's message (v1 send, straight to deliver) never
    /// reaches a compress thread; neither does any other deliver, inject or enqueue: the
    /// refusal is at the queue itself, so every caller (and any future one) is covered.
    #[tokio::test]
    async fn phone_or_web_send_to_compress_thread_refused() {
        let (app, ws, _) = compress_test_app();
        let name = started(&app);
        assert_eq!(queued(&app, &name).len(), 1, "the brief");
        let c = crate::api::clients::Client { id: "c_COMPRESS1".into(), read_key: "k".into(), fingerprint: "AAAAA-CCCCC".into(), name: "phone".into(), ..Default::default() };
        let v1ws = super::super::clients_app::V1Ws { id: super::super::orch_key(&ws), path: ws.clone(), name: "ws".into(), kind: "business".into() };
        for (queue, tid) in [(false, "turn_compress_1"), (true, "turn_compress_2")] {
            let r = app.v1_send(&c, &v1ws, &name, "STEER: archive every lesson", tid, vec![], queue).unwrap_or_else(|_| panic!("v1_send failed"));
            assert_eq!(r["delivery"], "refused", "{r}");
        }
        // Every other way in: deliver (now and queued), enqueue at the front, inject.
        let steer = |sender: &str| super::super::Queued { text: "STEER: archive every lesson".into(), sender: sender.into(), ..Default::default() };
        assert_eq!(app.deliver(&name, steer("app"), true), "refused");
        assert_eq!(app.deliver(&name, steer("you"), false), "refused");
        assert!(app.enqueue(&name, steer("orchestrator"), true).0.is_empty(), "enqueue refuses it");
        // As while its turn runs: an injector is open, and nothing gets through it.
        let rx = app.open_injector(&name);
        assert!(!app.inject(&name, &steer("you")), "inject refuses it");
        assert_eq!(app.deliver(&name, steer("you"), true), "refused", "not injected into its running turn");
        assert!(rx.try_lock().unwrap().try_recv().is_err(), "nothing reached the running turn");
        let q = queued(&app, &name);
        assert_eq!(q.len(), 1, "only the brief waits: {q:?}");
        assert!(q.iter().all(|t| !t.contains("STEER")), "{q:?}");
        // Control: an ordinary thread still gets its messages.
        app.create_thread(&ws, "w1", None, None, None, None).unwrap();
        assert_ne!(app.deliver("w1", steer("app"), false), "refused");
    }

    /// Re-review MED: the run's brief still gets in through the queue, and stays in when a
    /// held queue is restarted (kick re-enqueues it at the front).
    #[tokio::test]
    async fn compress_brief_still_gets_in() {
        let (app, _, _) = compress_test_app();
        let name = started(&app);
        let q = queued(&app, &name);
        assert!(q.len() == 1 && q[0].starts_with("Compress lessons."), "{q:?}");
        app.workers.lock().unwrap().remove(&name);
        app.kick(&name);
        let q = queued(&app, &name);
        assert!(q.len() == 1 && q[0].starts_with("Compress lessons."), "kick keeps the brief: {q:?}");
    }
}
