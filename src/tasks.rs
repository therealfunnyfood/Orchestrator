//! Task files (efficiency design, Wave 3): `.orchestrator/` in the workspace holds
//! `tasks/task-N.md` (one per task, the resume point), `queue.md` (open tasks in order) and
//! `log.md` (one line per change). Only the app writes them, from one fixed template, so the
//! format can't drift; agents change them through the task_create / task_update MCP tools.
//! The steps/acceptance/verify fields are there for a local executor (local AI design §5.3).

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

pub const DIR: &str = ".orchestrator";
pub const STATES: [&str; 4] = ["open", "blocked", "done", "dropped"];
/// Longest title or Status (characters): both go into every [context] block.
pub const MAX_LINE: usize = 200;
/// At most this many open tasks are listed in [context]; the rest are in queue.md.
pub const MAX_CONTEXT_TASKS: usize = 15;

/// Serialises every read-modify-write under `.orchestrator/` (ids, queue, log).
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Subtask {
    pub done: bool,
    pub text: String,
}

/// One numbered step a local executor carries out; the app re-runs `verify`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub text: String,
    pub acceptance: String,
    pub verify: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    pub id: u32,
    pub title: String,
    /// open, blocked, done or dropped.
    pub state: String,
    /// One line: where the work stands and what's next (the resume point).
    pub status: String,
    pub goal: String,
    pub decisions: Vec<String>,
    pub subtasks: Vec<Subtask>,
    pub steps: Vec<Step>,
}

/// One line: newlines and runs of spaces collapse, so a field can't break the template.
pub fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A field as a task file holds it: vault values redacted first, then made one line
/// (flattening first would split a value holding a run of spaces or a newline, so it would
/// no longer match).
fn clean_line(s: &str) -> String {
    one_line(&crate::vault::redact(s))
}

/// A goal may span lines, but none may look like a section heading of the template. Vault
/// values are redacted before the lines are trimmed (see `clean_line`).
fn block(s: &str) -> String {
    let lines: Vec<String> = crate::vault::redact(s).trim().lines().map(|l| {
        let l = l.trim_end();
        if l.trim_start().starts_with('#') { l.trim_start().trim_start_matches('#').trim_start().to_string() } else { l.to_string() }
    }).collect();
    lines.join("\n").trim().to_string()
}

fn normalize_steps(steps: &mut Vec<Step>) {
    for s in steps.iter_mut() {
        s.text = clean_line(&s.text);
        s.acceptance = clean_line(&s.acceptance);
        s.verify = clean_line(&s.verify).replace('`', "'");
    }
    steps.retain(|s| !s.text.is_empty());
}

/// A list's lines: one line each (`clean_line`), empty ones dropped.
fn normalize_list(v: &mut Vec<String>) {
    *v = v.iter().map(|d| clean_line(d)).filter(|d| !d.is_empty()).collect();
}

/// A `## <heading>` section of `- item` lines, "(none)" when empty.
fn render_list(heading: &str, items: &[String]) -> String {
    let mut o = format!("\n## {heading}\n\n{}", if items.is_empty() { "(none)\n" } else { "" });
    for d in items {
        o += &format!("- {d}\n");
    }
    o
}

/// The `## Steps` section (shared by task and subtask files).
fn render_steps(steps: &[Step]) -> String {
    let mut o = format!("\n## Steps\n\n{}", if steps.is_empty() { "(none)\n" } else { "" });
    for (i, s) in steps.iter().enumerate() {
        o += &format!("{}. {}\n   - acceptance: {}\n   - verify: `{}`\n", i + 1, s.text, s.acceptance, s.verify);
    }
    o
}

/// One line of a `## Steps` section written by `render_steps`.
fn parse_step_line(steps: &mut Vec<Step>, l: &str) {
    if let Some(v) = l.strip_prefix("   - acceptance: ") {
        if let Some(s) = steps.last_mut() {
            s.acceptance = v.to_string();
        }
    } else if let Some(v) = l.strip_prefix("   - verify: ") {
        if let Some(s) = steps.last_mut() {
            s.verify = v.trim_start_matches('`').trim_end_matches('`').to_string();
        }
    } else if let Some((n, rest)) = l.split_once(". ") {
        if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
            steps.push(Step { text: rest.to_string(), ..Default::default() });
        }
    }
}

impl Task {
    pub fn name(&self) -> String {
        format!("task-{}", self.id)
    }

    /// Put every field in the shape the template can hold, so `parse(render(t)) == t`, with
    /// vault values redacted before any field is reshaped.
    pub fn normalize(&mut self) {
        self.title = clean_line(&self.title);
        self.state = clean_line(&self.state);
        self.status = clean_line(&self.status);
        self.goal = block(&self.goal);
        // "(none)" is how the template shows an empty goal, so that exact goal reads back empty.
        if self.goal == "(none)" {
            self.goal.clear();
        }
        normalize_list(&mut self.decisions);
        for s in &mut self.subtasks {
            s.text = clean_line(&s.text);
        }
        self.subtasks.retain(|s| !s.text.is_empty());
        normalize_steps(&mut self.steps);
    }

    /// The fixed template.
    pub fn render(&self) -> String {
        let mut t = self.clone();
        t.normalize();
        let none = |v: bool| if v { "(none)\n" } else { "" };
        let mut o = format!("# {}: {}\n\nState: {}\nStatus: {}\nLog: {DIR}/tasks/{}/log.md\n\n## Goal\n\n", t.name(), t.title, t.state, t.status, t.name());
        o += if t.goal.is_empty() { "(none)" } else { &t.goal };
        o += "\n";
        o += &render_list("Decisions", &t.decisions);
        o += "\n## Subtasks\n\n";
        o += none(t.subtasks.is_empty());
        for s in &t.subtasks {
            o += &format!("- [{}] {}\n", if s.done { "x" } else { " " }, s.text);
        }
        o += &render_steps(&t.steps);
        o
    }

    /// Read a file written by `render`.
    pub fn parse(text: &str) -> Result<Task, String> {
        let mut t = Task::default();
        let mut lines = text.lines();
        let head = lines.next().ok_or("empty task file")?;
        let (name, title) = head.strip_prefix("# task-").and_then(|h| h.split_once(": ")).ok_or("not a task file (bad title line)")?;
        t.id = name.parse().map_err(|_| "not a task file (bad id)")?;
        t.title = title.to_string();
        let mut section = "";
        let mut goal = vec![];
        for l in lines {
            if let Some(s) = l.strip_prefix("## ") {
                section = match s { "Goal" => "goal", "Decisions" => "decisions", "Subtasks" => "subtasks", "Steps" => "steps", _ => "" };
                continue;
            }
            match section {
                "" => {
                    if let Some(v) = l.strip_prefix("State: ") { t.state = v.to_string() }
                    if let Some(v) = l.strip_prefix("Status: ") { t.status = v.to_string() }
                }
                "goal" => goal.push(l),
                "decisions" => if let Some(d) = l.strip_prefix("- ") { t.decisions.push(d.to_string()) },
                "subtasks" => {
                    if let Some(s) = l.strip_prefix("- [x] ") { t.subtasks.push(Subtask { done: true, text: s.into() }) }
                    else if let Some(s) = l.strip_prefix("- [ ] ") { t.subtasks.push(Subtask { done: false, text: s.into() }) }
                }
                "steps" => parse_step_line(&mut t.steps, l),
                _ => {}
            }
        }
        let goal = goal.join("\n");
        t.goal = if goal.trim() == "(none)" { String::new() } else { goal.trim().to_string() };
        Ok(t)
    }
}

/// `root/.orchestrator/<rel>`, refusing anything that could leave `.orchestrator/`: an
/// absolute path, a drive or UNC prefix, or a `..` component.
pub fn confined(root: &Path, rel: &str) -> Result<PathBuf, String> {
    confined_under(&root.join(DIR), rel)
}

/// `base/<rel>`, refusing anything that could leave `base`: an absolute path, a drive or
/// UNC prefix, or a `..` component.
pub fn confined_under(base: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = Path::new(rel);
    // Defense in depth: the component check below refuses these too (RootDir, Prefix).
    if rel.is_empty() || p.is_absolute() || p.has_root() {
        return Err(format!("{rel:?} must be a relative path inside {DIR}/"));
    }
    for c in p.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(format!("{rel:?} must stay inside {DIR}/")),
        }
    }
    Ok(base.join(p))
}

/// A task name or number from an agent: `task-3` or `3`.
pub fn parse_id(s: &str) -> Result<u32, String> {
    let n = s.trim().strip_prefix("task-").unwrap_or(s.trim());
    n.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(|| format!("{s:?} is not a task id (use task-N)"))
}

/// Refuse to go through a symlink or junction (`symlink_metadata` reports a junction as a
/// symlink on Windows): `.orchestrator`, its subfolders on the way to `path`, or `path`.
pub fn no_links(root: &Path, path: &Path) -> Result<(), String> {
    no_links_under(&root.join(DIR), path)
}

/// `no_links` for any base folder: `base`, its subfolders on the way to `path`, and `path`.
pub fn no_links_under(base: &Path, path: &Path) -> Result<(), String> {
    let rest = path.strip_prefix(base).map_err(|_| format!("{} is outside {DIR}/", path.display()))?;
    let check = |p: &Path| match std::fs::symlink_metadata(p) {
        Ok(m) if m.file_type().is_symlink() => Err(format!("{} is a link; task files won't follow it", p.display())),
        _ => Ok(()),
    };
    let mut p = base.to_path_buf();
    check(&p)?;
    for c in rest.components() {
        p.push(c);
        check(&p)?;
    }
    Ok(())
}

/// `.orchestrator/` (made if missing, with a `.gitignore` of `*` so task state is never
/// committed) and the checked path of `rel` inside it.
pub fn prepare(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let p = confined(root, rel)?;
    no_links(root, &p)?;
    let base = root.join(DIR);
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let ignore = base.join(".gitignore");
    // Never write through a link (a broken one included: `exists` says no for it, and the
    // write would then create the link's target). `create_new` also never overwrites a file.
    match std::fs::symlink_metadata(&ignore) {
        Ok(m) if m.file_type().is_symlink() => return Err(format!("{} is a link; task files won't follow it", ignore.display())),
        Ok(_) => {}
        Err(_) => {
            use std::io::Write;
            let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&ignore).and_then(|mut f| f.write_all(b"*\n"));
            if let Err(e) = made {
                if e.kind() != std::io::ErrorKind::AlreadyExists {
                    return Err(e.to_string());
                }
            }
        }
    }
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    // Made just now: check again, in case a link appeared on the way.
    no_links(root, &p)?;
    Ok(p)
}

fn task_rel(id: u32) -> String {
    format!("tasks/task-{id}.md")
}

fn write(root: &Path, rel: &str, text: &str) -> Result<(), String> {
    let p = prepare(root, rel)?;
    crate::durable::write_atomic(&p, text.as_bytes()).map_err(|e| format!("can't write {rel}: {e}"))
}

pub fn load(root: &Path, id: u32) -> Result<Task, String> {
    let p = confined(root, &task_rel(id))?;
    no_links(root, &p)?;
    let text = std::fs::read_to_string(&p).map_err(|_| format!("no task-{id}"))?;
    Task::parse(&text)
}

/// Every task file, by id.
pub fn all(root: &Path) -> Vec<Task> {
    let dir = confined(root, "tasks").and_then(|d| no_links(root, &d).map(|_| d)).and_then(|d| std::fs::read_dir(d).map_err(|e| e.to_string()));
    let Ok(dir) = dir else { return vec![] };
    let mut v: Vec<Task> = dir.flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|n| n.strip_prefix("task-")?.strip_suffix(".md")?.parse::<u32>().ok()))
        .filter_map(|id| load(root, id).ok())
        .collect();
    v.sort_by_key(|t| t.id);
    v
}

pub fn is_open(t: &Task) -> bool {
    t.state == "open" || t.state == "blocked"
}

/// Open and blocked tasks, oldest first.
pub fn open(root: &Path) -> Vec<Task> {
    all(root).into_iter().filter(is_open).collect()
}

fn queue_text(tasks: &[Task]) -> String {
    let mut o = String::from("# Queue (open tasks, oldest first; written by the app)\n\n");
    if tasks.is_empty() {
        o += "(none)\n";
    }
    for t in tasks {
        o += &format!("- {} ({}): {}. Status: {}\n", t.name(), t.state, t.title, t.status);
    }
    o
}

fn log_line(root: &Path, line: &str) -> Result<(), String> {
    let p = prepare(root, "log.md")?;
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M");
    // Redact, then make it one line: flattening first could split a secret's match.
    crate::scrub::append_text(&p, &format!("{ts} {}\n", clean_line(line))).map_err(|e| e.to_string())
}

/// `tasks/task-N/log.md`: the per-step log of a local executor's attempts (local AI design
/// §5.3). Only the app writes it; the local thread works in its own worktree and can't.
pub fn task_log_rel(id: u32) -> String {
    format!("tasks/task-{id}/log.md")
}

/// The per-step log of task `id` ("" if there is none yet). Fails closed: a link on the way
/// or a read error is an error, never an empty log (which would count as no failures).
pub fn read_task_log(root: &Path, id: u32) -> Result<String, String> {
    let p = confined(root, &task_log_rel(id))?;
    no_links(root, &p)?;
    match std::fs::read_to_string(&p) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("can't read {DIR}/{}: {e}", task_log_rel(id))),
    }
}

/// Append `lines` (one line each, time-stamped) to task `id`'s per-step log.
pub fn append_task_log(root: &Path, id: u32, lines: &[String]) -> Result<(), String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = prepare(root, &task_log_rel(id))?;
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M");
    // Each entry redacted, then made one line (see `log_line`).
    let text: String = lines.iter().map(|l| format!("{ts} {}\n", clean_line(l))).collect();
    crate::scrub::append_text(&p, &text).map_err(|e| e.to_string())
}

/// Write a task, then the queue and a log line.
fn save(root: &Path, t: &Task, what: &str) -> Result<(), String> {
    write(root, &task_rel(t.id), &t.render())?;
    write(root, "queue.md", &queue_text(&open(root)))?;
    log_line(root, &format!("{} {what}", t.name()))
}

/// Title and Status are one line each and go into [context]: keep them short.
fn check_lines(t: &Task) -> Result<(), String> {
    for (what, v) in [("title", &t.title), ("status", &t.status)] {
        let n = v.chars().count();
        if n > MAX_LINE {
            return Err(format!("{what} is {n} characters; the limit is {MAX_LINE} (put detail in goal, decisions or subtasks)"));
        }
    }
    Ok(())
}

fn check_state(s: &str) -> Result<(), String> {
    if STATES.contains(&s) { Ok(()) } else { Err(format!("state must be one of {}", STATES.join(", "))) }
}

/// A new task with the next free id.
pub fn create(root: &Path, mut t: Task) -> Result<Task, String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if t.state.is_empty() {
        t.state = "open".into();
    }
    check_state(&t.state)?;
    t.normalize();
    if t.title.is_empty() {
        return Err("title is required".into());
    }
    check_lines(&t)?;
    t.id = all(root).iter().map(|t| t.id).max().unwrap_or(0) + 1;
    // A file that didn't parse still holds its id.
    while confined(root, &task_rel(t.id))?.exists() {
        t.id += 1;
    }
    save(root, &t, &format!("created: {}", t.title))?;
    Ok(t)
}

/// Changes to a task; None leaves a field as it is. A list replaces the whole list.
#[derive(Default)]
pub struct Update {
    pub title: Option<String>,
    pub state: Option<String>,
    pub status: Option<String>,
    pub goal: Option<String>,
    pub add_decisions: Vec<String>,
    pub subtasks: Option<Vec<Subtask>>,
    pub steps: Option<Vec<Step>>,
}

pub fn update(root: &Path, id: u32, u: Update) -> Result<Task, String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut t = load(root, id)?;
    let mut what = vec![];
    if let Some(s) = u.state {
        check_state(&s)?;
        what.push(format!("state {s}"));
        t.state = s;
    }
    if let Some(s) = u.status {
        what.push(format!("status: {}", clean_line(&s)));
        t.status = s;
    }
    if let Some(s) = u.title { t.title = s; what.push("title".into()) }
    if let Some(s) = u.goal { t.goal = s; what.push("goal".into()) }
    if !u.add_decisions.is_empty() {
        what.push(format!("{} decision(s)", u.add_decisions.len()));
        t.decisions.extend(u.add_decisions);
    }
    if let Some(s) = u.subtasks { t.subtasks = s; what.push("subtasks".into()) }
    if let Some(s) = u.steps { t.steps = s; what.push("steps".into()) }
    if what.is_empty() {
        return Err("nothing to change".into());
    }
    t.normalize();
    if t.title.is_empty() {
        return Err("title can't be empty".into());
    }
    check_lines(&t)?;
    save(root, &t, &format!("updated: {}", what.join("; ")))?;
    Ok(t)
}

/// One file a subtask changes, or only reads if its note says (read-only), and optionally
/// which lines (120-180).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileRange {
    pub path: String,
    pub lines: String,
    /// Free text after the path (`(read-only: why)`). For a free-text entry (no path), the whole entry.
    pub note: String,
}

impl FileRange {
    /// `path`, `path:120-180`, either followed by a note (`src/a.rs:1-9 (read-only)`), or a
    /// folder (`src/share/`). The path is relative to the workspace (or worktree) root and
    /// never leaves it. An entry that doesn't start with a path is free text: `path` is empty
    /// and `note` holds it.
    pub fn parse(s: &str) -> Result<FileRange, String> {
        let s = one_line(s);
        // (1) The head: a backtick-quoted path (for paths with spaces), or up to the first whitespace.
        let (head, rest, quoted) = match s.strip_prefix('`').and_then(|r| r.split_once('`')) {
            Some((inner, after)) => {
                let (tail, rest) = after.split_once(' ').unwrap_or((after, ""));
                (format!("{inner}{tail}"), rest.to_string(), true)
            }
            None => {
                let (h, r) = s.split_once(' ').unwrap_or((s.as_str(), ""));
                (h.trim_end_matches([',', ';']).to_string(), r.to_string(), false)
            }
        };
        // (2) Today's range rule, then the refusal on the path.
        let (path, lines) = match head.rsplit_once(':') {
            Some((p, l)) if !l.is_empty() && l.bytes().all(|b| b.is_ascii_digit() || b == b'-' || b == b',') => (p.to_string(), l.to_string()),
            _ => (head.clone(), String::new()),
        };
        let p = Path::new(&path);
        if path.is_empty() || p.is_absolute() || p.has_root() || p.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
            return Err(format!("file {s:?}: use a path relative to the workspace, without .."));
        }
        // (3) The allowlist, on the path without its range.
        let plain = path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/\\._-".contains(&b) || (quoted && b == b' '));
        let looks_like_path = path.contains(['/', '\\', '.']) || rest.is_empty() || rest.starts_with('(');
        if !(plain && looks_like_path) {
            return Ok(FileRange { path: String::new(), lines: String::new(), note: s });
        }
        Ok(FileRange { path, lines, note: rest })
    }

    /// The path as overlap checks compare it: forward slashes, no `./`, any letter case.
    pub fn key(&self) -> String {
        Path::new(&self.path.replace('\\', "/")).components()
            .filter_map(|c| match c { Component::Normal(n) => Some(n.to_string_lossy().to_lowercase()), _ => None })
            .collect::<Vec<_>>().join("/")
    }

    /// Free text: no path, so the overlap check can't use it.
    pub fn is_free_text(&self) -> bool {
        self.path.is_empty()
    }

    /// The note marks the entry as read, not changed: `(read-only`, `(read only` or `(reads only`
    /// anywhere in it, any case.
    pub fn read_only(&self) -> bool {
        let n = self.note.to_lowercase();
        ["(read-only", "(read only", "(reads only"].iter().any(|m| n.contains(m))
    }

    /// Does this entry cover the file or folder `key` (a `key()` value)? The same file, or a
    /// folder entry (raw path ends in `/` or `\`; `key()` drops that slash) above it.
    pub fn covers(&self, key: &str) -> bool {
        if self.is_free_text() || key.is_empty() {
            return false;
        }
        let me = self.key();
        me == key || (self.path.ends_with(['/', '\\']) && key.starts_with(&format!("{me}/")))
    }

    fn render(&self) -> String {
        if self.is_free_text() {
            return self.note.clone();
        }
        let path = if self.path.contains(' ') { format!("`{}`", self.path) } else { self.path.clone() };
        let mut o = if self.lines.is_empty() { path } else { format!("{path}:{}", self.lines) };
        if !self.note.is_empty() {
            o += " ";
            o += &self.note;
        }
        o
    }
}

/// A subtask file, `.orchestrator/tasks/task-N-S.md`, written by task_split from a fixed
/// template (efficiency design W3c; local AI design §5.3 adds the steps with their
/// acceptance checks and verify commands, for a local executor).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubtaskFile {
    /// The parent task's id (N).
    pub task: u32,
    /// The subtask's number within the task (S).
    pub n: u32,
    pub title: String,
    pub goal: String,
    /// The files (and line ranges) it changes, or only reads when marked (read-only): its declared file set.
    pub files: Vec<FileRange>,
    /// Signatures to add or change, exactly.
    pub signatures: Vec<String>,
    pub tests: Vec<String>,
    pub out_of_scope: Vec<String>,
    /// Other subtasks (task-N-S) that must be done first.
    pub depends_on: Vec<String>,
    pub steps: Vec<Step>,
}

/// Fixed line in every rendered subtask file: a builder stops on a missing input instead of guessing.
pub const MISSING_INPUT_LINE: &str = "If an input this subtask needs is missing, stop and say which; don't guess.";

/// Fixed line in every rendered subtask file: what a builder's report starts with, so the
/// orchestrator sees the builder's own check result first.
pub const CHECK_LINE: &str = "Builders: before your final report, run each step's verify command. Start the report with CHECK: pass, or CHECK: fail: <step and why>.";

/// What a builder's report says about its own check (its claim; it gates nothing).
#[derive(Clone, Debug, PartialEq)]
pub enum BuilderCheck {
    Pass,
    /// The reason, already redacted, one line, at most 200 characters.
    Fail(String),
    /// The first line mentions `check:` but isn't `CHECK: pass` or `CHECK: fail: <why>`.
    Malformed,
    Missing,
}

/// Read the first non-empty line of a builder's report: `CHECK: pass` or `CHECK: fail: <why>`
/// (keyword in any case). Any other first line holding `check:` is malformed; anything else,
/// or a CHECK on a later line, is missing.
pub fn parse_check(report: &str) -> BuilderCheck {
    // Redact the whole report first: a vault value that spans lines would be cut by the line split.
    let report = crate::vault::redact(report);
    let Some(line) = report.lines().map(str::trim).find(|l| !l.is_empty()) else { return BuilderCheck::Missing };
    let lower = line.to_lowercase();
    if lower == "check: pass" {
        BuilderCheck::Pass
    } else if lower.starts_with("check: fail:") {
        // `to_lowercase` can change byte lengths, so cut the original by chars, not bytes.
        let why: String = line.chars().skip("check: fail:".chars().count()).collect();
        BuilderCheck::Fail(crate::vault::redact_line(&why, crate::vault::Shape::OneLine, 200))
    } else if lower.contains("check:") {
        BuilderCheck::Malformed
    } else {
        BuilderCheck::Missing
    }
}

/// The notice added to a builder's turn-end message for the orchestrator.
pub fn check_notice(c: &BuilderCheck) -> String {
    match c {
        BuilderCheck::Pass => "Check: pass.".into(),
        BuilderCheck::Fail(why) if why.trim().is_empty() => "Check: fail. Fix before spawning a reviewer.".into(),
        BuilderCheck::Fail(why) => format!("Check: fail: {why}. Fix before spawning a reviewer."),
        BuilderCheck::Malformed => "CHECK line malformed.".into(),
        BuilderCheck::Missing => "No CHECK line.".into(),
    }
}

/// The task-log line for `sub` (`task-N-S`) built by thread `thread`.
pub fn check_log_line(sub: &str, c: &BuilderCheck, thread: &str) -> String {
    let what = match c {
        BuilderCheck::Pass => "pass".to_string(),
        BuilderCheck::Fail(why) => format!("fail: {why}"),
        BuilderCheck::Malformed => "malformed".into(),
        BuilderCheck::Missing => "none".into(),
    };
    format!("{sub} check (builder's claim): {what} (thread {thread})")
}

/// Warnings for a task that is open but has no Status (the resume point). Never an error.
pub fn lint_task(t: &Task) -> Vec<String> {
    let mut w = vec![];
    if t.state == "open" && t.status.trim().is_empty() {
        w.push(format!("{} has no status: set one line saying where the work stands and what's next, so a new session can resume it", t.name()));
    }
    w
}

/// Warnings for a subtask with no goal, or with neither tests nor steps. Never an error.
pub fn lint_subtask(s: &SubtaskFile) -> Vec<String> {
    let mut w = vec![];
    if s.goal.trim().is_empty() {
        w.push(format!("{} has no goal", s.name()));
    }
    for f in s.files.iter().filter(|f| f.is_free_text()) {
        w.push(format!("{}: file entry {:?} has no path, so the overlap check can't use it; start the entry with the path", s.name(), f.note));
    }
    if s.tests.is_empty() && s.steps.is_empty() {
        w.push(format!("{} has no tests or steps: the builder has no way to check its work", s.name()));
    }
    w
}

/// A "\nWARNING: ..." suffix for a tool result; empty when there are no warnings.
pub fn warnings_suffix(w: &[String]) -> String {
    w.iter().map(|m| format!("\nWARNING: {m}")).collect()
}

/// A file path a handoff token names (`dir/file.ext`, or anything under `.orchestrator/`),
/// without quotes, trailing punctuation or a `:12-30` line suffix; None for anything else.
fn path_token(raw: &str) -> Option<String> {
    let t = raw.trim_matches(|c: char| "`'\"()[]<>,;!?".contains(c)).trim_end_matches('.').replace('\\', "/");
    let t = t.trim_start_matches("./");
    if t.contains("://") || t.chars().any(|c| "*?{}$|=<>\"".contains(c) || c.is_whitespace()) {
        return None;
    }
    // Same relative-path rule (and `:12-30` suffix) as a subtask's declared files.
    let path = FileRange::parse(t).ok()?.path;
    let under_dir = path.len() > DIR.len() + 1 && path.starts_with(DIR) && path.as_bytes()[DIR.len()] == b'/';
    let (first, last) = (path.split('/').next().unwrap_or(""), path.rsplit('/').next().unwrap_or(""));
    let has_ext = last.rsplit_once('.').is_some_and(|(n, e)| !n.is_empty() && !e.is_empty() && e.len() <= 5 && e.bytes().all(|b| b.is_ascii_alphanumeric()));
    // `host.com/a.html` is a URL without its scheme, not a workspace file.
    let domain = first.contains('.') && !first.starts_with('.');
    (under_dir || (path.contains('/') && has_ext && !domain)).then_some(path)
}

/// The warning for a handoff that names files that don't exist; None when all resolve.
pub fn handoff_warning(handoff: &str, root: &Path) -> Option<String> {
    let broken = handoff_links(handoff, root);
    if broken.is_empty() {
        return None;
    }
    let more = if broken.len() > 10 { format!(" and {} more", broken.len() - 10) } else { String::new() };
    Some(format!("WARNING: the handoff names files that don't exist: {}{more}. Check them before relying on them.", broken.iter().take(10).cloned().collect::<Vec<_>>().join(", ")))
}

/// Paths and task names a handoff text refers to that don't resolve in `root`. Rule (from
/// ICM's link check): a `.orchestrator/` path or a `task-N` name is written by the app, so
/// it must exist; any other file passes if it exists or its parent folder does (the work
/// may be about to create it). Only reads the file system.
pub fn handoff_links(text: &str, root: &Path) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut bad = vec![];
    for raw in text.split_whitespace() {
        // (path to check, must it exist, how to show it)
        let mut candidates = vec![];
        let name = raw.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '-');
        if let Some(rest) = name.strip_prefix("task-") {
            let parts: Vec<&str> = rest.split('-').collect();
            // `task-2026-12` is a date, not subtask 12 of task 2026.
            if parts.len() <= 2 && !(parts.len() == 2 && parts[0].len() == 4) && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) {
                candidates.push((format!("{DIR}/tasks/{name}.md"), true, name.to_string()));
            }
        }
        if let Some(p) = path_token(raw) {
            candidates.push((p.clone(), p.starts_with(DIR), p));
        }
        for (rel, strict, shown) in candidates {
            if !seen.insert(shown.clone()) {
                continue;
            }
            let full = root.join(&rel);
            if !(full.exists() || (!strict && full.parent().is_some_and(|d| d.is_dir()))) {
                bad.push(shown);
            }
        }
    }
    bad
}

/// The list sections of a subtask file, in template order.
const SUB_LISTS: [&str; 4] = ["Signatures", "Tests", "Out of scope", "Depends on"];

impl SubtaskFile {
    pub fn name(&self) -> String {
        format!("task-{}-{}", self.task, self.n)
    }

    fn lists(&mut self) -> [&mut Vec<String>; 4] {
        [&mut self.signatures, &mut self.tests, &mut self.out_of_scope, &mut self.depends_on]
    }

    pub fn normalize(&mut self) {
        self.title = clean_line(&self.title);
        self.goal = block(&self.goal);
        if self.goal == "(none)" {
            self.goal.clear();
        }
        for f in &mut self.files {
            f.path = clean_line(&f.path);
            f.lines = clean_line(&f.lines);
            f.note = clean_line(&f.note);
        }
        self.files.retain(|f| !f.path.is_empty() || !f.note.is_empty());
        for l in self.lists() {
            normalize_list(l);
        }
        normalize_steps(&mut self.steps);
    }

    /// The fixed template.
    pub fn render(&self) -> String {
        let mut t = self.clone();
        t.normalize();
        let mut o = format!("# {}: {}\n\nParent: task-{}\nLog: {DIR}/tasks/task-{}/log.md\n\n{MISSING_INPUT_LINE}\n\n{CHECK_LINE}\n\n## Goal\n\n", t.name(), t.title, t.task, t.task);
        o += if t.goal.is_empty() { "(none)" } else { &t.goal };
        o += "\n";
        o += &render_list("Files", &t.files.iter().map(FileRange::render).collect::<Vec<_>>());
        let lists = [&t.signatures, &t.tests, &t.out_of_scope, &t.depends_on];
        for (h, l) in SUB_LISTS.iter().zip(lists) {
            o += &render_list(h, l);
        }
        o += &render_steps(&t.steps);
        o
    }

    /// Read a file written by `render`.
    pub fn parse(text: &str) -> Result<SubtaskFile, String> {
        let mut t = SubtaskFile::default();
        let mut lines = text.lines();
        let head = lines.next().ok_or("empty subtask file")?;
        let (name, title) = head.strip_prefix("# task-").and_then(|h| h.split_once(": ")).ok_or("not a subtask file (bad title line)")?;
        (t.task, t.n) = parse_sub_name(&format!("task-{name}"))?;
        t.title = title.to_string();
        let mut section = String::new();
        let mut goal = vec![];
        for l in lines {
            if let Some(s) = l.strip_prefix("## ") {
                section = s.to_string();
                continue;
            }
            let item = l.strip_prefix("- ");
            match section.as_str() {
                "Goal" => goal.push(l),
                "Files" => if let Some(f) = item { t.files.push(FileRange::parse(f)?) },
                "Steps" => parse_step_line(&mut t.steps, l),
                s => if let (Some(i), Some(k)) = (item, SUB_LISTS.iter().position(|h| *h == s)) {
                    t.lists()[k].push(i.to_string());
                },
            }
        }
        let goal = goal.join("\n");
        t.goal = if goal.trim() == "(none)" { String::new() } else { goal.trim().to_string() };
        Ok(t)
    }
}

/// `task-N-S` (or `N-S`) as (N, S).
pub fn parse_sub_name(s: &str) -> Result<(u32, u32), String> {
    let bad = || format!("{s:?} is not a subtask id (use task-N-S)");
    let rest = s.trim().strip_prefix("task-").unwrap_or(s.trim());
    let (n, k) = rest.split_once('-').ok_or_else(bad)?;
    match (n.parse::<u32>(), k.parse::<u32>()) {
        (Ok(n), Ok(k)) if n > 0 && k > 0 => Ok((n, k)),
        _ => Err(bad()),
    }
}

fn sub_rel(task: u32, n: u32) -> String {
    format!("tasks/task-{task}-{n}.md")
}

pub fn load_subtask(root: &Path, task: u32, n: u32) -> Result<SubtaskFile, String> {
    let p = confined(root, &sub_rel(task, n))?;
    no_links(root, &p)?;
    let text = std::fs::read_to_string(&p).map_err(|_| format!("no task-{task}-{n}"))?;
    SubtaskFile::parse(&text)
}

/// Split open task `task` into subtask files `task-N-S.md`, numbered after any it already
/// has. Each is added to the task's subtask list. Returns them as written.
pub fn split(root: &Path, task: u32, subs: Vec<SubtaskFile>) -> Result<Vec<SubtaskFile>, String> {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut parent = load(root, task)?;
    if !is_open(&parent) {
        return Err(format!("task-{task} is {}: only an open task can be split", parent.state));
    }
    if subs.is_empty() {
        return Err("give at least one subtask".into());
    }
    let mut n = 1;
    let mut out = vec![];
    for mut s in subs {
        s.normalize();
        if s.title.is_empty() {
            return Err("every subtask needs a title".into());
        }
        if s.title.chars().count() > MAX_LINE {
            return Err(format!("subtask title is over {MAX_LINE} characters"));
        }
        // A number already used (by a file that didn't parse, or a link, broken ones too) stays used.
        while std::fs::symlink_metadata(confined(root, &sub_rel(task, n))?).is_ok() {
            n += 1;
        }
        (s.task, s.n) = (task, n);
        out.push(s);
        n += 1;
    }
    // Every file written is listed on the parent, even if a later write is refused.
    let mut names = vec![];
    let mut failed = None;
    for s in &out {
        if let Err(e) = write(root, &sub_rel(task, s.n), &s.render()) {
            failed = Some(e);
            break;
        }
        parent.subtasks.push(Subtask { done: false, text: format!("{}: {}", s.name(), s.title) });
        names.push(s.name());
    }
    if !names.is_empty() {
        parent.normalize();
        save(root, &parent, &format!("split into {}", names.join(", ")))?;
    }
    match failed {
        Some(e) if names.is_empty() => Err(e),
        Some(e) => Err(format!("{e} (written and listed on task-{task} before that: {})", names.join(", "))),
        None => Ok(out),
    }
}

/// The paths two file sets both declare, as `FileRange::key` compares them (a folder covers
/// its files; two entries that are both read-only don't count).
pub fn overlap(a: &[FileRange], b: &[FileRange]) -> Vec<String> {
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    a.iter().filter(|fa| {
        // A pair counts unless both entries are only read. Free text never matches (covers is false).
        let hit = b.iter().any(|fb| (fa.covers(&fb.key()) || fb.covers(&fa.key())) && !(fa.read_only() && fb.read_only()));
        hit && seen.insert(fa.key())
    }).map(|f| f.path.clone()).collect()
}

/// The `[context]` lines for open tasks; empty when there are none (so the block doesn't
/// change until a task's state or Status does).
pub fn context_lines(root: &Path) -> String {
    let open = open(root);
    if open.is_empty() {
        return String::new();
    }
    let mut o = format!("\n# Open tasks ({DIR}/queue.md; read a task's file in {DIR}/tasks/ before resuming it)\n");
    for t in open.iter().take(MAX_CONTEXT_TASKS) {
        o += &format!("{} ({}): {}. Status: {}\n", t.name(), t.state, t.title, if t.status.is_empty() { "(not set)" } else { &t.status });
    }
    if open.len() > MAX_CONTEXT_TASKS {
        o += &format!("+{} more in {DIR}/queue.md\n", open.len() - MAX_CONTEXT_TASKS);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The task log's writer redacts before it makes a line one line: a secret holding a run
    /// of spaces or a newline no longer matches once joined, so `append_text`'s own redact
    /// would miss it (scrub plan K3).
    #[test]
    fn task_log_line_redacts_before_one_line() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let spaced = format!("tlx-{:08x}  {:08x}\n{:04x}", rand::random::<u32>(), rand::random::<u32>(), rand::random::<u16>());
        crate::vault::tests::add_secret("TASK_LOG_SPACED", &spaced);
        let root = scratch("log-line-redact");
        log_line(&root, &format!("status: {spaced} end")).unwrap();
        let text = std::fs::read_to_string(root.join(DIR).join("log.md")).unwrap();
        assert_eq!(crate::vault::tests::leak(&text, &one_line(&spaced)), None, "{text}");
        assert!(text.ends_with(" status: [secret:TASK_LOG_SPACED] end\n"), "{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Vault values holding a run of spaces, a newline, and one plain space (each random).
    fn shaped_secrets(tag: &str) -> Vec<(String, String)> {
        let r = || format!("{:08x}", rand::random::<u32>());
        let vals = [format!("tsp-{}  {}", r(), r()), format!("tnl-{}\n{}", r(), r()), format!("tsg-{} {}", r(), r())];
        vals.into_iter().enumerate().map(|(i, v)| {
            let name = format!("{tag}_{i}");
            crate::vault::tests::add_secret(&name, &v);
            (name, v)
        }).collect()
    }

    /// Neither the value nor its flattened form appears in `text`.
    fn no_leak(text: &str, value: &str) {
        for form in [value.to_string(), one_line(value)] {
            assert_eq!(crate::vault::tests::leak(text, &form), None, "{form:?} in {text}");
        }
    }

    /// Scrub K4b (K3 follow-up): `update` logs the status and `normalize` flattens every text
    /// field before the task file and the log are written. Flattening first splits a value
    /// holding a run of spaces or a newline, so it escapes redaction; redact comes first.
    #[test]
    fn task_file_and_log_redact_before_flattening() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let secrets = shaped_secrets("TASK_SHAPED");
        let root = scratch("shaped-redact");
        let t = create(&root, Task { title: format!("t {}", secrets[0].1), goal: format!("g\n{}\nend", secrets[1].1), ..Default::default() }).unwrap();
        for (name, v) in &secrets {
            update(&root, t.id, Update { status: Some(format!("now {v} next")), add_decisions: vec![format!("d {v}")], ..Default::default() }).unwrap();
            let file = std::fs::read_to_string(root.join(DIR).join(task_rel(t.id))).unwrap();
            let log = std::fs::read_to_string(root.join(DIR).join("log.md")).unwrap();
            for text in [&file, &log] {
                for (_, v) in &secrets {
                    no_leak(text, v);
                }
            }
            assert!(file.contains(&format!("Status: now [secret:{name}] next")), "{file}");
            assert!(log.contains(&format!("status: now [secret:{name}] next")), "{log}");
        }
        let file = std::fs::read_to_string(root.join(DIR).join(task_rel(t.id))).unwrap();
        assert!(file.contains(&format!("t [secret:{}]", secrets[0].0)) && file.contains(&format!("[secret:{}]", secrets[1].0)), "{file}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Every text field of a task and a subtask file is redacted before it is flattened.
    #[test]
    fn normalize_redacts_every_field_before_flattening() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (name, v) in shaped_secrets("NORM_SHAPED") {
            let s = format!("a {v} b");
            let tag = format!("a [secret:{name}] b");
            let step = Step { text: s.clone(), acceptance: s.clone(), verify: s.clone() };
            let mut t = Task { title: s.clone(), state: s.clone(), status: s.clone(), goal: s.clone(), decisions: vec![s.clone()], subtasks: vec![Subtask { done: false, text: s.clone() }], steps: vec![step.clone()], ..Default::default() };
            t.normalize();
            let fields = [&t.title, &t.state, &t.status, &t.decisions[0], &t.subtasks[0].text, &t.steps[0].text, &t.steps[0].acceptance, &t.steps[0].verify];
            assert!(fields.iter().all(|f| **f == tag), "{t:?}");
            assert!(t.goal.contains(&format!("[secret:{name}]")), "{t:?}");
            no_leak(&t.render(), &v);
            let mut sf = SubtaskFile { title: s.clone(), goal: s.clone(), files: vec![FileRange { path: s.clone(), lines: s.clone(), note: s.clone() }], signatures: vec![s.clone()], tests: vec![s.clone()], out_of_scope: vec![s.clone()], depends_on: vec![s.clone()], steps: vec![step], ..Default::default() };
            sf.normalize();
            let fields = [&sf.title, &sf.files[0].path, &sf.files[0].lines, &sf.files[0].note, &sf.signatures[0], &sf.tests[0], &sf.out_of_scope[0], &sf.depends_on[0], &sf.steps[0].text];
            assert!(fields.iter().all(|f| **f == tag), "{sf:?}");
            assert!(sf.goal.contains(&format!("[secret:{name}]")), "{sf:?}");
            no_leak(&sf.render(), &v);
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orch-tasks-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn sample() -> Task {
        Task {
            id: 7,
            title: "Add the parser".into(),
            state: "open".into(),
            status: "step 2 of 3; builder running".into(),
            goal: "Parse the file.\nKeep the format fixed.".into(),
            decisions: vec!["Use a fixed template (user approved)".into()],
            subtasks: vec![Subtask { done: true, text: "write tests".into() }, Subtask { done: false, text: "write code".into() }],
            steps: vec![
                Step { text: "Add fn parse at src/tasks.rs:120".into(), acceptance: "round-trip test passes".into(), verify: "cargo test -q tasks::".into() },
                Step { text: "Wire the tool".into(), acceptance: "tool listed".into(), verify: "rg -n task_create src/mcp.rs".into() },
            ],
        }
    }

    fn complete_sub() -> SubtaskFile {
        SubtaskFile { task: 1, n: 1, title: "t".into(), goal: "g".into(), tests: vec!["a test".into()], ..Default::default() }
    }

    #[test]
    fn lint_task_warns_only_for_open_without_status() {
        let mut t = sample();
        assert!(lint_task(&t).is_empty(), "complete task: no warning");
        t.status.clear();
        assert_eq!(lint_task(&t).len(), 1);
        t.state = "done".into();
        assert!(lint_task(&t).is_empty(), "a closed task needs no resume point");
        // create still succeeds (never blocking) and the result lints.
        let root = scratch("lint-task");
        let c = create(&root, Task { title: "x".into(), ..Default::default() }).unwrap();
        assert_eq!(lint_task(&c).len(), 1);
    }

    #[test]
    fn lint_subtask_warns_for_goal_tests_steps() {
        assert!(lint_subtask(&complete_sub()).is_empty(), "complete subtask: no warning");
        let no_goal = SubtaskFile { goal: " ".into(), ..complete_sub() };
        assert_eq!(lint_subtask(&no_goal).len(), 1);
        let no_tests = SubtaskFile { tests: vec![], ..complete_sub() };
        assert_eq!(lint_subtask(&no_tests).len(), 1);
        let steps = SubtaskFile { tests: vec![], steps: vec![Step { text: "x".into(), ..Default::default() }], ..complete_sub() };
        assert!(lint_subtask(&steps).is_empty(), "steps stand in for tests");
        assert_eq!(lint_subtask(&SubtaskFile::default()).len(), 2);
        assert!(warnings_suffix(&[]).is_empty());
        assert_eq!(warnings_suffix(&["a".into()]), "\nWARNING: a");
    }

    #[test]
    fn subtask_template_has_missing_input_line_and_round_trips() {
        let s = complete_sub();
        assert!(s.render().contains(MISSING_INPUT_LINE));
        assert_eq!(SubtaskFile::parse(&s.render()).unwrap(), s);
    }

    #[test]
    fn handoff_links_follow_the_read_vs_create_rule() {
        let root = scratch("links");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/a.rs"), "x").unwrap();
        let t = create(&root, Task { title: "x".into(), status: "s".into(), ..Default::default() }).unwrap();
        let ok = format!("Read `src/a.rs:10-20`, then create src/new.rs. See {DIR}/tasks/{0}.md and {0}.", t.name());
        assert!(handoff_links(&ok, &root).is_empty(), "existing file, new file with existing parent, existing task");
        let bad = handoff_links("Edit src/gone.rs, `nodir/x.rs`, .orchestrator/tasks/task-99.md and task-98. https://x.io/a.html, ../out/b.rs, 3.5 ok.", &root);
        assert_eq!(bad, vec!["nodir/x.rs", ".orchestrator/tasks/task-99.md", "task-98"], "{bad:?}");
        // An .orchestrator file must exist even when its folder does.
        assert_eq!(handoff_links(&format!("{DIR}/queue2.md"), &root), vec![format!("{DIR}/queue2.md")]);
        // Absolute, drive-letter and UNC paths are outside the workspace: never checked.
        for outside in ["/etc/x.rs", "C:/w/x.rs", "C:\\w\\x.rs", "\\\\srv\\s\\x.rs", "//srv/s/x.rs"] {
            assert!(handoff_links(&format!("see {outside} now"), &root).is_empty(), "{outside}");
        }
        // A date reads as a date, and a scheme-less URL isn't a workspace file.
        assert!(handoff_links("on task-2026-12 see host.com/a.html", &root).is_empty());
        // Past ten, the warning says how many more.
        let many: String = (0..13).map(|i| format!("nodir/f{i}.rs ")).collect();
        let w = handoff_warning(&many, &root).unwrap();
        assert!(w.starts_with("WARNING:") && w.contains("nodir/f9.rs") && !w.contains("nodir/f10.rs") && w.contains("and 3 more"), "{w}");
        assert!(handoff_warning("all fine src/a.rs", &root).is_none());
    }

    #[test]
    fn template_round_trips() {
        let t = sample();
        assert_eq!(Task::parse(&t.render()).unwrap(), t);
        let empty = Task { id: 1, title: "x".into(), state: "open".into(), ..Default::default() };
        assert_eq!(Task::parse(&empty.render()).unwrap(), empty, "empty sections read back empty");
    }

    #[test]
    fn hostile_fields_cannot_break_the_template() {
        let mut t = sample();
        t.title = "two\nlines".into();
        t.status = "## Decisions\n- forged".into();
        t.goal = "## Steps\n1. forged".into();
        t.decisions = vec!["a\n## Subtasks\n- [x] forged".into()];
        t.steps[0].verify = "echo `x`".into();
        let back = Task::parse(&t.render()).unwrap();
        let mut want = t.clone();
        want.normalize();
        assert_eq!(back, want);
        assert_eq!(back.decisions.len(), 1);
        assert_eq!(back.subtasks.len(), 2);
        assert_eq!(back.steps.len(), 2);
    }

    #[test]
    fn create_update_keep_the_format_and_upkeep_queue_and_log() {
        let root = scratch("upd");
        let a = create(&root, Task { title: "first".into(), ..Default::default() }).unwrap();
        let b = create(&root, Task { title: "second".into(), status: "planning".into(), ..Default::default() }).unwrap();
        assert_eq!((a.id, b.id), (1, 2));
        let t = update(&root, 1, Update {
            status: Some("done: shipped".into()), add_decisions: vec!["keep it small".into()],
            steps: Some(sample().steps), ..Default::default()
        }).unwrap();
        let disk = std::fs::read_to_string(root.join(".orchestrator/tasks/task-1.md")).unwrap();
        assert_eq!(disk, t.render(), "the file is exactly the template");
        assert_eq!(Task::parse(&disk).unwrap(), t);
        update(&root, 1, Update { state: Some("done".into()), ..Default::default() }).unwrap();
        let queue = std::fs::read_to_string(root.join(".orchestrator/queue.md")).unwrap();
        assert!(!queue.contains("task-1") && queue.contains("task-2 (open): second. Status: planning"), "{queue}");
        let log = std::fs::read_to_string(root.join(".orchestrator/log.md")).unwrap();
        assert_eq!(log.lines().count(), 4, "{log}");
        assert!(log.contains("task-1 updated: state done"), "{log}");
        assert!(update(&root, 1, Update { state: Some("finished".into()), ..Default::default() }).is_err());
        assert!(update(&root, 9, Update { status: Some("x".into()), ..Default::default() }).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn paths_stay_inside_the_orchestrator_dir() {
        let root = Path::new("C:\\ws");
        assert_eq!(confined(root, "tasks/task-1.md").unwrap(), root.join(".orchestrator").join("tasks/task-1.md"));
        for bad in ["../x.md", "tasks/../../x.md", "..", "", "/etc/passwd", "\\x", "C:\\Windows\\x", "C:x", "\\\\server\\share\\x", "tasks\\..\\..\\x"] {
            assert!(confined(root, bad).is_err(), "{bad:?} must be refused");
        }
        for bad in ["../1", "task-../1", "/1", "0", "-1", "task-1/../2"] {
            assert!(parse_id(bad).is_err(), "{bad:?} is not an id");
        }
        assert_eq!(parse_id("task-12").unwrap(), 12);
    }

    #[test]
    fn context_lines_list_only_open_tasks() {
        let root = scratch("ctx");
        assert_eq!(context_lines(&root), "");
        create(&root, Task { title: "a".into(), status: "s1".into(), ..Default::default() }).unwrap();
        create(&root, Task { title: "b".into(), state: "done".into(), ..Default::default() }).unwrap();
        let c = context_lines(&root);
        assert!(c.contains("task-1 (open): a. Status: s1") && !c.contains("task-2"), "{c}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn long_titles_and_statuses_are_refused() {
        let root = scratch("len");
        let long = "x".repeat(MAX_LINE + 1);
        assert!(create(&root, Task { title: long.clone(), ..Default::default() }).unwrap_err().contains("limit"));
        assert!(create(&root, Task { title: "t".into(), status: long.clone(), ..Default::default() }).is_err());
        assert!(!root.join(".orchestrator/tasks/task-1.md").exists(), "nothing written");
        create(&root, Task { title: "x".repeat(MAX_LINE), ..Default::default() }).unwrap();
        assert!(update(&root, 1, Update { status: Some(long), ..Default::default() }).is_err());
        assert!(load(&root, 1).unwrap().status.is_empty(), "a refused update changes nothing");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn context_lists_at_most_the_cap_then_points_to_the_queue() {
        let root = scratch("cap");
        for i in 0..MAX_CONTEXT_TASKS + 3 {
            create(&root, Task { title: format!("t{i}"), ..Default::default() }).unwrap();
        }
        let c = context_lines(&root);
        assert_eq!(c.lines().filter(|l| l.starts_with("task-")).count(), MAX_CONTEXT_TASKS, "{c}");
        assert!(c.contains("+3 more in .orchestrator/queue.md"), "{c}");
        let q = std::fs::read_to_string(root.join(".orchestrator/queue.md")).unwrap();
        assert!(q.contains(&format!("task-{}", MAX_CONTEXT_TASKS + 3)), "the queue has them all");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_folder_gets_a_gitignore_of_everything() {
        let root = scratch("ignore");
        create(&root, Task { title: "a".into(), ..Default::default() }).unwrap();
        assert_eq!(std::fs::read_to_string(root.join(".orchestrator/.gitignore")).unwrap(), "*\n");
        assert!(!root.join(".gitignore").exists(), "the repo's own .gitignore is left alone");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_goal_of_none_reads_back_empty() {
        let t = Task { id: 1, title: "x".into(), state: "open".into(), goal: "(none)".into(), ..Default::default() };
        let mut want = t.clone();
        want.normalize();
        assert_eq!(want.goal, "");
        assert_eq!(Task::parse(&t.render()).unwrap(), want);
    }

    /// A junction (needs no admin rights on Windows) stands in for a symlink.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) {
        use std::os::windows::process::CommandExt;
        let ok = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target)
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
            .status().unwrap().success();
        assert!(ok, "mklink /J failed");
    }

    #[cfg(windows)]
    #[test]
    fn links_inside_the_folder_are_refused() {
        let outside = scratch("link-target");
        // .orchestrator itself is a junction to a folder elsewhere.
        let a = scratch("link-a");
        junction(&a.join(DIR), &outside);
        assert!(create(&a, Task { title: "x".into(), ..Default::default() }).unwrap_err().contains("link"));
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "nothing written through the link");
        // tasks/ is a junction.
        let b = scratch("link-b");
        std::fs::create_dir_all(b.join(DIR)).unwrap();
        junction(&b.join(DIR).join("tasks"), &outside);
        assert!(create(&b, Task { title: "x".into(), ..Default::default() }).is_err());
        assert!(all(&b).is_empty(), "a linked tasks/ isn't read");
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none(), "nothing written through the link");
        assert!(no_links(&b, &b.join(DIR).join("queue.md")).is_ok(), "a plain path is fine");
        assert!(no_links(&b, &b.join(DIR).join("tasks").join("task-1.md")).is_err());
        for d in [&a.join(DIR), &b.join(DIR).join("tasks")] {
            let _ = std::fs::remove_dir(d); // removes the junction, not its target
        }
        for d in [a, b, outside] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    fn sample_sub() -> SubtaskFile {
        SubtaskFile {
            task: 4,
            n: 2,
            title: "Add the overlap check".into(),
            goal: "Warn at spawn.\n## not a heading".into(),
            files: vec![FileRange::parse("src/app.rs:120-180").unwrap(), FileRange::parse("src/tasks.rs").unwrap()],
            signatures: vec!["pub fn overlap(a: &[FileRange], b: &[FileRange]) -> Vec<String>".into()],
            tests: vec!["tasks::tests::overlap_is_by_path".into()],
            out_of_scope: vec!["src/runner.rs".into()],
            depends_on: vec!["task-4-1".into()],
            steps: vec![Step { text: "Add fn overlap at src/tasks.rs:600".into(), acceptance: "test passes".into(), verify: "cargo test -q overlap".into() }],
        }
    }

    /// W3c: every template field (efficiency design W3c + local AI design §5.3) is written and
    /// reads back; hostile text can't add a section.
    #[test]
    fn subtask_template_has_every_field_and_round_trips() {
        let s = sample_sub();
        let text = s.render();
        for h in ["# task-4-2: Add the overlap check", "Parent: task-4", "## Goal", "## Files", "- src/app.rs:120-180", "## Signatures",
            "## Tests", "## Out of scope", "## Depends on", "## Steps", "1. Add fn overlap", "   - acceptance: test passes", "   - verify: `cargo test -q overlap`"] {
            assert!(text.contains(h), "missing {h:?} in:\n{text}");
        }
        let mut want = s.clone();
        want.normalize();
        assert_eq!(SubtaskFile::parse(&text).unwrap(), want);
        assert_eq!(want.goal, "Warn at spawn.\nnot a heading");
        let empty = SubtaskFile { task: 1, n: 1, title: "t".into(), ..Default::default() };
        assert_eq!(SubtaskFile::parse(&empty.render()).unwrap(), empty);
    }

    #[test]
    fn declared_files_stay_relative_and_compare_by_path() {
        for bad in ["", "/etc/x", "C:\\x\\y.rs", "C:x.rs", "\\\\server\\share\\a.rs", "../a.rs", "src/../../a.rs"] {
            assert!(FileRange::parse(bad).is_err(), "{bad:?}");
        }
        let f = FileRange::parse("./Src\\App.rs:10-20,30").unwrap();
        assert_eq!((f.key().as_str(), f.lines.as_str()), ("src/app.rs", "10-20,30"));
        let a = vec![f, FileRange::parse("src/x.rs").unwrap()];
        let b = vec![FileRange::parse("src/app.rs:500-510").unwrap(), FileRange::parse("src/y.rs").unwrap()];
        assert_eq!(overlap(&a, &b), vec!["./Src\\App.rs".to_string()]);
        assert!(overlap(&a, &[FileRange::parse("src/y.rs").unwrap()]).is_empty());
        // The same file named twice, not next to each other, is reported once.
        let twice = ["src/a.rs:1-5", "src/z.rs", "./SRC/a.rs:90"].map(|f| FileRange::parse(f).unwrap());
        assert_eq!(overlap(&twice, &[FileRange::parse("src/a.rs").unwrap()]), vec!["src/a.rs".to_string()]);
    }

    fn fr(s: &str) -> FileRange {
        FileRange::parse(s).unwrap()
    }

    #[test]
    fn annotated_entries_parse_to_their_path() {
        assert_eq!(overlap(&[fr("src/a.rs (parse only)")], &[fr("src/a.rs:10-20")]), vec!["src/a.rs".to_string()]);
        assert_eq!(fr("a.rs:1-9,").path, "a.rs");
        assert_eq!(fr("a.rs:1-9,").lines, "1-9");
        for p in ["Makefile", "LICENSE (read-only)", "Dockerfile"] {
            assert!(!fr(p).is_free_text(), "{p}");
        }
        let f = fr("src/needs.rs:21-30, :308-319 (read-only: kind_label lacks two labels)");
        assert_eq!((f.path.as_str(), f.lines.as_str()), ("src/needs.rs", "21-30"));
        assert!(f.read_only());
        assert!(!fr("src/a.rs (not read-only)").read_only());
        assert!(fr("src/a.rs (Read Only)").read_only() && fr("src/a.rs (reads only the types)").read_only());
        let t = fr("the permission-answer handler, in the share module");
        assert!(t.is_free_text() && t.path.is_empty() && t.note == "the permission-answer handler, in the share module");
        let q = fr("`docs/my notes.md`:3-4 (read-only)");
        assert_eq!((q.path.as_str(), q.lines.as_str()), ("docs/my notes.md", "3-4"));
        assert!(q.read_only());
        for bad in ["../x.rs (note)", "C:\\x\\y.rs (note)"] {
            assert!(FileRange::parse(bad).is_err(), "{bad:?}");
        }
        let n = fr("src/a.rs (see C:\\x and ../y)");
        assert_eq!((n.path.as_str(), n.note.as_str()), ("src/a.rs", "(see C:\\x and ../y)"));
    }

    #[test]
    fn read_only_pairs_and_folders_in_overlap() {
        let ro = |p: &str| fr(&format!("{p} (read-only)"));
        assert!(overlap(&[ro("src/a.rs")], &[ro("src/a.rs:5-9")]).is_empty(), "two reads");
        assert_eq!(overlap(&[ro("src/a.rs")], &[fr("src/a.rs")]).len(), 1, "read against write");
        assert_eq!(overlap(&[fr("src/a.rs")], &[ro("src/a.rs")]).len(), 1, "write against read");
        // Listed twice on one side, once read-only and once not.
        assert_eq!(overlap(&[ro("src/a.rs"), fr("src/a.rs:9")], &[ro("src/a.rs")]).len(), 1);
        for folder in ["src/share/", "src\\share\\"] {
            assert_eq!(overlap(&[fr(folder)], &[fr("src/share/mod.rs")]).len(), 1, "{folder}");
            assert_eq!(overlap(&[fr("src/share/mod.rs")], &[fr(folder)]).len(), 1, "{folder}");
        }
        assert!(overlap(&[fr("src/share")], &[fr("src/share/mod.rs")]).is_empty(), "no slash: just a file named share");
        assert!(overlap(&[fr("see the handler, here")], &[fr("see the handler, here")]).is_empty(), "free text never matches");
    }

    #[test]
    fn entries_round_trip_and_plain_ones_render_as_before() {
        for e in ["src/a.rs", "src/a.rs:1-9", "src/a.rs (parse only)", "src/a.rs:1-9 (read-only: why)", "src/share/", "Makefile",
            "`docs/my notes.md`:3-4 (read-only)", "the handler in the share module"] {
            assert_eq!(fr(e).render(), e);
        }
        let sf = SubtaskFile { task: 1, n: 1, title: "t".into(), files: vec![fr("src/a.rs (x)"), fr("src/b.rs:1-2"), fr("free text here")], ..Default::default() };
        assert_eq!(SubtaskFile::parse(&sf.render()).unwrap(), sf);
    }

    #[test]
    fn free_text_entry_survives_split_with_a_lint_warning() {
        let d = scratch("freetext");
        let t = create(&d, Task { title: "T".into(), ..Default::default() }).unwrap();
        let sub = SubtaskFile { title: "s".into(), goal: "g".into(), tests: vec!["t".into()], files: vec![fr("the handler in the share module"), fr("src/a.rs")], ..Default::default() };
        let out = split(&d, t.id, vec![sub]).unwrap();
        assert_eq!(out[0].files.len(), 2);
        assert_eq!(load_subtask(&d, t.id, 1).unwrap().files[0].note, "the handler in the share module");
        let w = lint_subtask(&out[0]);
        assert!(w.iter().any(|m| m.contains("overlap check can't use it")), "{w:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn parse_check_reads_only_the_first_line() {
        assert_eq!(parse_check("CHECK: pass\nrest"), BuilderCheck::Pass);
        assert_eq!(parse_check("\n  check: PASS  \n"), BuilderCheck::Pass);
        assert_eq!(parse_check("CHECK: fail: step 2 broke\nmore"), BuilderCheck::Fail("step 2 broke".into()));
        assert_eq!(parse_check("check: fail: lower"), BuilderCheck::Fail("lower".into()));
        for bad in ["CHECK: passed", "**CHECK: pass**", "CHECK:pass"] {
            assert_eq!(parse_check(bad), BuilderCheck::Malformed, "{bad}");
        }
        assert_eq!(parse_check("Done.\n\nCHECK: pass\n"), BuilderCheck::Missing);
        assert_eq!(parse_check("line 1\nline 2\nCHECK: pass"), BuilderCheck::Missing);
        assert_eq!(parse_check(""), BuilderCheck::Missing);
        let long = parse_check(&format!("CHECK: fail: {}", "x".repeat(500)));
        assert!(matches!(&long, BuilderCheck::Fail(w) if w.chars().count() == 200), "{long:?}");
    }

    #[test]
    fn check_notice_and_log_line_wording() {
        assert_eq!(check_notice(&BuilderCheck::Pass), "Check: pass.");
        assert_eq!(check_notice(&BuilderCheck::Fail("w".into())), "Check: fail: w. Fix before spawning a reviewer.");
        assert_eq!(check_notice(&BuilderCheck::Fail(String::new())), "Check: fail. Fix before spawning a reviewer.");
        assert_eq!(parse_check("CHECK: fail:"), BuilderCheck::Fail(String::new()));
        assert_eq!(check_notice(&BuilderCheck::Malformed), "CHECK line malformed.");
        assert_eq!(check_notice(&BuilderCheck::Missing), "No CHECK line.");
        assert_eq!(check_log_line("task-1-2", &BuilderCheck::Pass, "b"), "task-1-2 check (builder's claim): pass (thread b)");
        assert_eq!(check_log_line("task-1-2", &BuilderCheck::Missing, "b"), "task-1-2 check (builder's claim): none (thread b)");
    }

    /// A vault value in the builder's `CHECK: fail:` reason reaches neither the notice nor the log line.
    #[test]
    fn a_secret_in_a_check_reason_is_redacted() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (name, v) in shaped_secrets("CHECK_SHAPED") {
            let c = parse_check(&format!("CHECK: fail: step 2 used {v} here"));
            let notice = check_notice(&c);
            let log = check_log_line("task-1-1", &c, "b1");
            assert!(notice.contains(&format!("[secret:{name}]")) && log.contains(&format!("[secret:{name}]")), "{notice} / {log}");
            no_leak(&notice, &v);
            no_leak(&log, &v);
        }
    }

    #[test]
    fn the_template_carries_the_check_line_and_old_files_still_parse() {
        let sf = SubtaskFile { task: 1, n: 1, title: "t".into(), ..Default::default() };
        assert!(sf.render().contains(CHECK_LINE));
        let old = sf.render().replace(&format!("{CHECK_LINE}\n\n"), "");
        assert!(!old.contains("CHECK"));
        assert_eq!(SubtaskFile::parse(&old).unwrap(), sf);
    }

    /// W3c: split writes task-N-S.md inside `.orchestrator/tasks/` only, numbers after the
    /// ones already there, lists them on the parent, and refuses closed or missing tasks.
    #[test]
    fn split_writes_subtask_files_inside_the_folder_only() {
        let root = scratch("split");
        let t = create(&root, Task { title: "Big".into(), ..Default::default() }).unwrap();
        let sub = |title: &str| SubtaskFile { title: title.into(), files: vec![FileRange::parse("src/a.rs").unwrap()], ..Default::default() };
        let out = split(&root, t.id, vec![sub("one"), sub("two")]).unwrap();
        assert_eq!(out.iter().map(SubtaskFile::name).collect::<Vec<_>>(), ["task-1-1", "task-1-2"]);
        let tasks = root.join(DIR).join("tasks");
        assert!(tasks.join("task-1-1.md").is_file() && tasks.join("task-1-2.md").is_file());
        let mut top: Vec<_> = std::fs::read_dir(&root).unwrap().flatten().map(|e| e.file_name()).collect();
        top.sort();
        assert_eq!(top, [std::ffi::OsString::from(DIR)], "nothing written outside {DIR}/");
        assert_eq!(load_subtask(&root, 1, 2).unwrap().title, "two");
        assert_eq!(split(&root, 1, vec![sub("three")]).unwrap()[0].n, 3, "numbered after the existing ones");
        let parent = load(&root, 1).unwrap();
        assert_eq!(parent.subtasks.iter().map(|s| s.text.as_str()).collect::<Vec<_>>(), ["task-1-1: one", "task-1-2: two", "task-1-3: three"]);
        assert_eq!(all(&root).len(), 1, "subtask files aren't tasks");
        assert!(split(&root, 1, vec![]).is_err());
        assert!(split(&root, 1, vec![SubtaskFile::default()]).unwrap_err().contains("title"));
        assert!(split(&root, 9, vec![sub("x")]).is_err());
        update(&root, 1, Update { state: Some("done".into()), ..Default::default() }).unwrap();
        assert!(split(&root, 1, vec![sub("x")]).unwrap_err().contains("only an open task"));
        assert!(parse_sub_name("task-1-0").is_err() && parse_sub_name("../1-1").is_err() && parse_sub_name("task-3").is_err());
        assert_eq!(parse_sub_name("task-12-3"), Ok((12, 3)));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A broken link where task-1-1.md would go keeps its number: split skips it, never writes through it.
    #[cfg(windows)]
    #[test]
    fn split_skips_a_number_held_by_a_broken_link() {
        let root = scratch("split-link");
        create(&root, Task { title: "Big".into(), ..Default::default() }).unwrap();
        let gone = root.join("gone");
        std::fs::create_dir_all(&gone).unwrap();
        let link = root.join(DIR).join("tasks").join("task-1-1.md");
        junction(&link, &gone);
        std::fs::remove_dir(&gone).unwrap();
        let sub = SubtaskFile { title: "one".into(), ..Default::default() };
        assert_eq!(split(&root, 1, vec![sub]).unwrap()[0].n, 2);
        assert!(!gone.exists(), "nothing written through the link");
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// `.orchestrator/.gitignore` is a link whose target is gone: it must not be written through.
    #[cfg(windows)]
    #[test]
    fn a_broken_gitignore_link_is_refused() {
        let root = scratch("link-ignore");
        let target = root.join("gone");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(root.join(DIR)).unwrap();
        let link = root.join(DIR).join(".gitignore");
        junction(&link, &target);
        std::fs::remove_dir(&target).unwrap();
        assert!(std::fs::symlink_metadata(&link).is_ok() && !link.exists(), "the link is broken");
        let err = create(&root, Task { title: "x".into(), ..Default::default() }).unwrap_err();
        assert!(err.contains("is a link"), "{err}");
        assert!(!target.exists(), "nothing was created through the link");
        assert!(!root.join(DIR).join("tasks").exists(), "nothing else was written either");
        let _ = std::fs::remove_dir(&link);
        let _ = std::fs::remove_dir_all(&root);
    }
}
