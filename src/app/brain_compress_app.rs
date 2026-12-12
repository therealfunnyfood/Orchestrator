//! Compress lessons, the wiring (Brain v2 D18, S6). The window's "Compress lessons" button
//! (IPC `lessons_compress`, window only) starts one cheap thread for one Brain; while it runs
//! a second click starts nothing (`tidy::compress_begin`'s guard, held here until the thread's
//! work is over). The thread gets the Brain's lessons in its brief, reads only, and has one
//! extra tool, `brain_compress_propose`, which makes its one proposal a card for the user
//! (`App::brain_compress_propose`). It has no write, tidy or apply tool (`compress_tools`);
//! only the user applies the card, in the window.

use super::brain_policy::{COMPRESS_BUILTIN, COMPRESS_DENY};
use super::brain_tidy_app::{tidy_key, KIND};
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
    ws: String,
    scope: String,
    _guard: RunGuard,
}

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
        if self.store.lock().unwrap().needs.iter().any(|n| n.kind == KIND && n.status == "open" && n.brain_tidy["key"] == json!(key)) {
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
        runs().push(((self.paths.data_dir.clone(), name.clone()), Run { created: row.created_at.to_bits(), ws, scope: scope.to_string(), _guard: guard }));
        // The brief is the app's text, not the user's words: it comes from "orchestrator" like any spawn.
        if let Err(e) = self.send_to_thread(&name, &compress_brief(&lessons), "orchestrator", vec![], false) {
            self.compress_end(&name);
            return Err(e);
        }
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
        // Lock order: RUNS, then the store and the queues (in compress_live); nothing takes them the other way.
        runs().retain(|((d, name), r)| *d != self.paths.data_dir || self.compress_live(name, r.created));
    }

    fn compress_end(&self, name: &str) {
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

    /// A thread turn's (built-in tools, --disallowedTools): a run's thread reads only
    /// (`COMPRESS_BUILTIN`, plus `COMPRESS_DENY` on top of the role's), whatever else allows
    /// more (fail closed). Any other session keeps its lists unchanged.
    pub(super) fn compress_turn_tools(&self, name: &str, (tools, mut deny): (Option<String>, Vec<String>)) -> (Option<String>, Vec<String>) {
        if !runs().iter().any(|((d, n), _)| *d == self.paths.data_dir && n == name) {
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
}
