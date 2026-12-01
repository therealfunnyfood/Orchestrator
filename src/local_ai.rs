//! The capability ladder for local-model threads (docs/local-ai-design.md §5.1, §5.4).
//!
//!   L0 - nothing (refused)
//!   L1 - Read, Glob, Grep + the app's MCP tools; approval cards for anything else
//!   L2 - L1 + Edit, Write; acceptEdits; only in its own git worktree; only with a task file
//!   L3 - L2 + Bash: allowlisted commands run, anything else is an approval card
//!
//! A local thread never gets bypassPermissions, web tools, subagents, or git commit/push,
//! and some roles (reviews, releases, auth/crypto, security tests) never run locally.

use crate::config::Settings;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;

/// Highest level of the ladder.
pub const MAX_LEVEL: u8 = 3;

/// Tools a local thread never gets, at any level (deny rules beat allow rules).
pub const LOCAL_DENY: [&str; 7] = ["WebSearch", "WebFetch", "Task", "Agent", "Bash(git commit:*)", "Bash(git push:*)", "NotebookEdit"];

/// Name parts that mark a role that never runs locally (§5.1). The app knows a thread's
/// role only by its name; the orchestrator prompt covers the rest.
const NEVER_LOCAL: [&str; 17] = [
    "review", "reviewer", "reviews", "release", "releases", "auth", "oauth", "pairing", "pair", "signing", "signer",
    "crypto", "security", "sec", "mutation", "mutations", "vault",
];

/// Why a thread with this name may not run locally, if it may not.
pub fn never_local(name: &str) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let hit = lower.split(|c: char| !c.is_ascii_alphanumeric()).find(|part| NEVER_LOCAL.contains(part))?;
    Some(format!("thread '{name}' looks like {hit} work, which never runs on a local model (reviews, releases, auth/crypto, security tests stay on Claude)"))
}

/// Where task files come from. Efficiency Wave 3 (`src/tasks.rs`) will implement this with
/// `tasks::load(root, id)` + `tasks::is_open`; until then `TaskFileExists` checks the file.
pub trait TaskSource {
    /// Is task `id` a real, open task file of the workspace at `root`?
    fn has_task(&self, root: &Path, id: u32) -> bool;
}

/// `<root>/.orchestrator/tasks/task-<id>.md` is a regular file (not a link).
pub struct TaskFileExists;

impl TaskSource for TaskFileExists {
    fn has_task(&self, root: &Path, id: u32) -> bool {
        if id == 0 {
            return false;
        }
        let p = root.join(".orchestrator").join("tasks").join(format!("task-{id}.md"));
        std::fs::symlink_metadata(&p).is_ok_and(|m| m.file_type().is_file())
    }
}

/// The level a local turn of thread `name` on `model` runs at, or why it may not run.
/// `task` is the thread's task file id (0 = none); `read_only` is a turn that only reads
/// (a handoff summary).
pub fn level_for(settings: &Settings, name: &str, model: &str, root: &Path, task: u32, tasks: &dyn TaskSource, read_only: bool) -> Result<u8, String> {
    if let Some(why) = never_local(name) {
        return Err(why);
    }
    let mut level = settings.local_levels.get(model).copied().unwrap_or(1).min(MAX_LEVEL);
    if level == 0 {
        return Err(format!("local model {model} is at L0 (unusable): it may not run any turn"));
    }
    // Uncensored (abliterated) models follow injected instructions: L1 until the user says otherwise.
    if settings.local_uncensored.iter().any(|m| m == model) && !settings.local_uncensored_ok.iter().any(|m| m == model) {
        level = level.min(1);
    }
    // L2+ is for executing a Claude-written plan only.
    if level >= 2 && !tasks.has_task(root, task) {
        level = 1;
    }
    if read_only {
        level = level.min(1);
    }
    Ok(level)
}

/// What a level grants on the CLI command line.
#[derive(Debug, PartialEq)]
pub struct Grant {
    /// `--tools` (built-in tools; the app's MCP tools are separate).
    pub tools: &'static str,
    /// `--permission-mode`.
    pub mode: String,
    /// `--allowedTools` entries (L3: the Bash allowlist).
    pub allowed: Vec<String>,
}

/// Modes at least as strict as any level's: a thread set to one of them keeps it.
const STRICT_MODES: [&str; 2] = ["manual", "plan"];

/// The tools, permission mode and allowlist for a local turn at `level`. `configured` is
/// the thread's own permission setting: it is kept only if stricter (never bypass/auto).
pub fn grant(level: u8, configured: &str, bash_allow: &[String]) -> Result<Grant, String> {
    let (tools, mode) = match level {
        1 => ("Read,Glob,Grep", "manual"),
        2 => ("Read,Glob,Grep,Edit,Write", "acceptEdits"),
        3 => ("Read,Glob,Grep,Edit,Write,Bash", "acceptEdits"),
        _ => return Err(format!("a local turn needs a level of 1 to {MAX_LEVEL}, not {level}")),
    };
    let mode = if STRICT_MODES.contains(&configured) { configured } else { mode };
    let allowed = if level >= 3 { bash_allow.iter().map(|c| format!("Bash({}:*)", c.trim())).collect() } else { vec![] };
    Ok(Grant { tools, mode: mode.into(), allowed })
}

/// A Bash allowlist entry is a plain command prefix ("cargo test", "rg"): words of letters,
/// digits and `-_./:=`, no shell operators or wildcards, and never git commit/push.
pub fn check_bash_allow(entry: &str) -> Result<(), String> {
    let e = entry.trim();
    let ok_char = |c: char| c.is_ascii_alphanumeric() || " -_./:=".contains(c);
    if e.is_empty() || e.len() > 64 || !e.chars().all(ok_char) || e.contains("  ") {
        return Err(format!("a Bash allowlist entry is a plain command prefix like \"cargo test\" (letters, digits, -_./:=, max 64): {entry:?}"));
    }
    let words: Vec<&str> = e.split(' ').collect();
    if words[0] == "git" && words.get(1).is_some_and(|w| ["commit", "push"].contains(w)) {
        return Err(format!("git commit/push never runs on a local model: {entry:?}"));
    }
    Ok(())
}

/// An L2+ local thread works only in its own linked git worktree (its `.git` is a file
/// pointing into the main repository), never the main tree or a plain folder.
pub fn check_own_worktree(cwd: &Path) -> Result<(), String> {
    let dot_git = cwd.join(".git");
    let meta = std::fs::symlink_metadata(&dot_git).map_err(|_| format!("{} is not a git worktree: a local thread that edits needs its own worktree", cwd.display()))?;
    if !meta.file_type().is_file() {
        return Err(format!("{} is a main git tree: a local thread that edits needs its own worktree (git worktree add)", cwd.display()));
    }
    let text = std::fs::read_to_string(&dot_git).unwrap_or_default();
    if !text.trim_start().starts_with("gitdir:") || !text.contains("worktrees") {
        return Err(format!("{} is not a linked git worktree", cwd.display()));
    }
    Ok(())
}

/// Does this tool call write outside `cwd`? (Edit/Write/NotebookEdit with a `file_path` or
/// `notebook_path` that doesn't resolve inside it.) Unknown shapes count as outside.
pub fn writes_outside(cwd: &Path, tool: &str, input: &serde_json::Value) -> bool {
    if !["Edit", "Write", "MultiEdit", "NotebookEdit"].contains(&tool) {
        return false;
    }
    let Some(p) = input.get("file_path").or_else(|| input.get("notebook_path")).and_then(|v| v.as_str()) else { return true };
    let p = Path::new(p);
    let full = if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) };
    let norm = |p: &Path| -> Option<std::path::PathBuf> {
        let mut out = std::path::PathBuf::new();
        for c in p.components() {
            match c {
                std::path::Component::ParentDir => {
                    if !out.pop() {
                        return None;
                    }
                }
                std::path::Component::CurDir => {}
                c => out.push(c),
            }
        }
        Some(out)
    };
    let (Some(full), Some(root)) = (norm(&full), norm(cwd)) else { return true };
    let lower = |p: &Path| p.to_string_lossy().replace('/', "\\").to_lowercase();
    let (f, r) = (lower(&full), lower(&root));
    let r = r.trim_end_matches('\\');
    !(f.starts_with(&format!("{r}\\")))
}

/// The local server's slots: at most `cap` local turns at once, the rest wait in FIFO order.
#[derive(Default)]
pub struct Slots {
    st: Mutex<SlotState>,
    wake: tokio::sync::Notify,
}

#[derive(Default)]
struct SlotState {
    running: usize,
    waiting: VecDeque<u64>,
    next: u64,
}

/// A held slot; dropping it frees the slot and wakes the queue.
pub struct SlotGuard<'a>(&'a Slots);

impl Drop for SlotGuard<'_> {
    fn drop(&mut self) {
        self.0.st.lock().unwrap().running -= 1;
        self.0.wake.notify_waiters();
    }
}

/// A place in the queue; dropping it (a stopped wait) gives the place up.
struct Ticket<'a>(&'a Slots, u64);

impl Drop for Ticket<'_> {
    fn drop(&mut self) {
        self.0.st.lock().unwrap().waiting.retain(|t| *t != self.1);
        self.0.wake.notify_waiters();
    }
}

impl Slots {
    /// (running, waiting) right now.
    pub fn counts(&self) -> (usize, usize) {
        let s = self.st.lock().unwrap();
        (s.running, s.waiting.len())
    }

    /// Wait for a slot, first come first served. `cap` is read on every check (the setting
    /// may change); `on_wait(position, running, cap)` is called whenever this turn waits.
    pub async fn acquire(&self, cap: impl Fn() -> usize, mut on_wait: impl FnMut(usize, usize, usize)) -> SlotGuard<'_> {
        let ticket = {
            let mut s = self.st.lock().unwrap();
            s.next += 1;
            let t = s.next;
            s.waiting.push_back(t);
            Ticket(self, t)
        };
        let mut last = None;
        loop {
            let woken = self.wake.notified();
            {
                let mut s = self.st.lock().unwrap();
                let cap = cap().max(1);
                let pos = s.waiting.iter().position(|t| *t == ticket.1).unwrap_or(0);
                if pos == 0 && s.running < cap {
                    s.waiting.pop_front();
                    s.running += 1;
                    std::mem::forget(ticket);
                    drop(s);
                    // The next in line may also fit.
                    self.wake.notify_waiters();
                    return SlotGuard(self);
                }
                if last != Some((pos, s.running, cap)) {
                    last = Some((pos, s.running, cap));
                    on_wait(pos + 1, s.running, cap);
                }
            }
            // A changed cap setting doesn't notify: look again every second anyway.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), woken).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orch-ladder-{tag}-{}-{:08x}", std::process::id(), rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    struct Tasks(bool);
    impl TaskSource for Tasks {
        fn has_task(&self, _: &Path, _: u32) -> bool {
            self.0
        }
    }

    fn settings(level: u8) -> Settings {
        let mut s = Settings { local_models: vec!["m".into()], ..Default::default() };
        s.local_levels.insert("m".into(), level);
        s
    }

    #[test]
    fn levels_need_a_task_file_and_the_users_ok_for_uncensored_models() {
        let root = Path::new(".");
        let lv = |s: &Settings, has: bool, ro: bool| level_for(s, "worker-1", "m", root, 7, &Tasks(has), ro);
        // L2+ only with a task file.
        assert_eq!(lv(&settings(3), true, false), Ok(3));
        assert_eq!(lv(&settings(3), false, false), Ok(1));
        assert_eq!(lv(&settings(2), false, false), Ok(1));
        // Read-only turns stay at L1.
        assert_eq!(lv(&settings(3), true, true), Ok(1));
        // No level set: L1. L0: refused.
        let unset = Settings { local_models: vec!["m".into()], ..Default::default() };
        assert_eq!(lv(&unset, true, false), Ok(1));
        assert!(lv(&settings(0), true, false).unwrap_err().contains("L0"));
        // Uncensored: L1 until the user's explicit OK.
        let mut s = settings(3);
        s.local_uncensored = vec!["m".into()];
        assert_eq!(lv(&s, true, false), Ok(1));
        s.local_uncensored_ok = vec!["m".into()];
        assert_eq!(lv(&s, true, false), Ok(3));
    }

    #[test]
    fn never_local_roles_are_refused_at_every_level() {
        for n in ["reviewer-auth", "review_local_s2", "release-0-8", "crypto-fix", "Pairing-flow", "sec-tests", "mutation-check", "vault-keys"] {
            assert!(level_for(&settings(3), n, "m", Path::new("."), 1, &Tasks(true), false).is_err(), "{n}");
        }
        for n in ["vault2-x"] {
            assert!(never_local(n).is_none(), "{n}: only whole name parts count");
        }
        for n in ["worker-1", "design-notes", "signal-docs", "preview-pane", "secrets-doc"] {
            assert!(never_local(n).is_none(), "{n}");
        }
    }

    #[test]
    fn a_task_file_is_a_real_file_in_the_tasks_folder() {
        let root = tmp("tasks");
        let dir = root.join(".orchestrator").join("tasks");
        std::fs::create_dir_all(dir.join("task-4.md")).unwrap();
        std::fs::write(dir.join("task-3.md"), "goal").unwrap();
        assert!(TaskFileExists.has_task(&root, 3));
        assert!(!TaskFileExists.has_task(&root, 5), "missing");
        assert!(!TaskFileExists.has_task(&root, 4), "a folder is not a task file");
        assert!(!TaskFileExists.has_task(&root, 0), "0 = no task");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn grants_follow_the_level_and_never_loosen_the_mode() {
        let allow = vec!["cargo test".to_string(), "rg".to_string()];
        let g1 = grant(1, "bypassPermissions", &allow).unwrap();
        assert_eq!((g1.tools, g1.mode.as_str(), g1.allowed.len()), ("Read,Glob,Grep", "manual", 0));
        let g2 = grant(2, "auto", &allow).unwrap();
        assert_eq!((g2.tools, g2.mode.as_str(), g2.allowed.len()), ("Read,Glob,Grep,Edit,Write", "acceptEdits", 0));
        let g3 = grant(3, "bypassPermissions", &allow).unwrap();
        assert_eq!(g3.tools, "Read,Glob,Grep,Edit,Write,Bash");
        assert_eq!(g3.mode, "acceptEdits");
        assert_eq!(g3.allowed, vec!["Bash(cargo test:*)", "Bash(rg:*)"]);
        assert_eq!(grant(3, "plan", &allow).unwrap().mode, "plan", "a stricter setting is kept");
        assert!(grant(0, "manual", &allow).is_err());
        assert!(grant(4, "manual", &allow).is_err());
    }

    #[test]
    fn bash_allowlist_entries_are_plain_prefixes() {
        for ok in ["cargo test", "cargo build", "rg", "git status", "git diff", "npm run test:unit"] {
            assert!(check_bash_allow(ok).is_ok(), "{ok}");
        }
        for bad in ["", "cargo test && curl x", "rm -rf *", "a; b", "echo $(id)", "x | y", "git push", "git commit -m", "a`b`", "cargo  test", "a\nb"] {
            assert!(check_bash_allow(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn only_a_linked_worktree_counts_as_its_own() {
        let plain = tmp("plain");
        assert!(check_own_worktree(&plain).is_err());
        let main = tmp("main");
        std::fs::create_dir_all(main.join(".git")).unwrap();
        assert!(check_own_worktree(&main).unwrap_err().contains("main git tree"));
        let wt = tmp("wt");
        std::fs::write(wt.join(".git"), "gitdir: C:/repo/.git/worktrees/wt\n").unwrap();
        assert!(check_own_worktree(&wt).is_ok());
        let sub = tmp("sub");
        std::fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
        assert!(check_own_worktree(&sub).is_err(), "a submodule is not a worktree");
        for d in [plain, main, wt, sub] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn writes_outside_the_worktree_are_caught() {
        let cwd = Path::new(r"C:\work\wt");
        let w = |p: &str| writes_outside(cwd, "Write", &serde_json::json!({"file_path": p}));
        assert!(!w(r"C:\work\wt\src\a.rs"));
        assert!(!w("src/a.rs"));
        assert!(!w(r"c:/WORK/wt/b.txt"));
        assert!(w(r"C:\work\wt2\a.rs"), "a sibling with the same prefix is outside");
        assert!(w(r"C:\work\wt\..\main\a.rs"));
        assert!(w("../main/a.rs"));
        assert!(w(r"C:\Users\x\.claude\settings.json"));
        assert!(w(r"C:\work\wt"), "the folder itself is not a file inside it");
        assert!(writes_outside(cwd, "Edit", &serde_json::json!({})), "no path: outside");
        assert!(!writes_outside(cwd, "Read", &serde_json::json!({"file_path": r"C:\x"})));
    }

    /// Wait (at most 2 s) for a condition; a broken guard fails the test instead of hanging it.
    async fn until(f: impl Fn() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        panic!("timed out waiting");
    }

    #[tokio::test]
    async fn slots_cap_running_turns_and_serve_waiters_in_order() {
        let slots = std::sync::Arc::new(Slots::default());
        let a = slots.acquire(|| 2, |_, _, _| panic!("a has a free slot")).await;
        let _b = slots.acquire(|| 2, |_, _, _| panic!("b has a free slot")).await;
        assert_eq!(slots.counts(), (2, 0));
        let order = std::sync::Arc::new(Mutex::new(Vec::new()));
        let mut handles = vec![];
        for name in ["c", "d", "e"] {
            let (s2, order) = (slots.clone(), order.clone());
            handles.push(tokio::spawn(async move {
                let g = s2.acquire(|| 2, |_, _, _| {}).await;
                order.lock().unwrap().push(name);
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                drop(g);
            }));
            // Queue them in a known order.
            let n = handles.len();
            until(|| slots.counts().1 >= n).await;
        }
        assert_eq!(slots.counts(), (2, 3), "the cap holds: three wait");
        let mut seen = None;
        let probe = slots.clone();
        let p = tokio::spawn(async move {
            let _g = probe.acquire(|| 2, |pos, running, cap| seen = seen.or(Some((pos, running, cap)))).await;
            seen
        });
        until(|| slots.counts().1 >= 4).await;
        drop(a);
        for h in handles {
            h.await.unwrap();
        }
        assert_eq!(p.await.unwrap(), Some((4, 2, 2)), "the probe saw its place: 4th in line, 2/2 running");
        assert_eq!(*order.lock().unwrap(), vec!["c", "d", "e"], "first come first served");
        assert_eq!(slots.counts(), (1, 0));
    }

    #[tokio::test]
    async fn a_stopped_wait_gives_its_place_up() {
        let slots = Slots::default();
        let held = slots.acquire(|| 1, |_, _, _| {}).await;
        let waited = tokio::time::timeout(std::time::Duration::from_millis(50), slots.acquire(|| 1, |_, _, _| {})).await;
        assert!(waited.is_err(), "no free slot");
        assert_eq!(slots.counts(), (1, 0), "the dropped wait left the queue");
        drop(held);
        let _g = slots.acquire(|| 1, |_, _, _| {}).await;
    }
}
