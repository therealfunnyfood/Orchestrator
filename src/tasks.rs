//! Task files (efficiency design, Wave 3): `.orchestrator/` in the workspace holds
//! `tasks/task-N.md` (one per task, the resume point), `queue.md` (open tasks in order) and
//! `log.md` (one line per change). Only the app writes them, from one fixed template, so the
//! format can't drift; agents change them through the task_create / task_update MCP tools.
//! The steps/acceptance/verify fields are there for a local executor (local AI design §5.3).

use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

pub const DIR: &str = ".orchestrator";
pub const STATES: [&str; 4] = ["open", "blocked", "done", "dropped"];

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

/// A goal may span lines, but none may look like a section heading of the template.
fn block(s: &str) -> String {
    let lines: Vec<String> = s.trim().lines().map(|l| {
        let l = l.trim_end();
        if l.trim_start().starts_with('#') { l.trim_start().trim_start_matches('#').trim_start().to_string() } else { l.to_string() }
    }).collect();
    lines.join("\n").trim().to_string()
}

impl Task {
    pub fn name(&self) -> String {
        format!("task-{}", self.id)
    }

    /// Put every field in the shape the template can hold, so `parse(render(t)) == t`.
    pub fn normalize(&mut self) {
        self.title = one_line(&self.title);
        self.state = one_line(&self.state);
        self.status = one_line(&self.status);
        self.goal = block(&self.goal);
        self.decisions = self.decisions.iter().map(|d| one_line(d)).filter(|d| !d.is_empty()).collect();
        for s in &mut self.subtasks {
            s.text = one_line(&s.text);
        }
        self.subtasks.retain(|s| !s.text.is_empty());
        for s in &mut self.steps {
            s.text = one_line(&s.text);
            s.acceptance = one_line(&s.acceptance);
            s.verify = one_line(&s.verify).replace('`', "'");
        }
        self.steps.retain(|s| !s.text.is_empty());
    }

    /// The fixed template.
    pub fn render(&self) -> String {
        let mut t = self.clone();
        t.normalize();
        let none = |v: bool| if v { "(none)\n" } else { "" };
        let mut o = format!("# {}: {}\n\nState: {}\nStatus: {}\nLog: {DIR}/tasks/{}/log.md\n\n## Goal\n\n", t.name(), t.title, t.state, t.status, t.name());
        o += if t.goal.is_empty() { "(none)" } else { &t.goal };
        o += "\n\n## Decisions\n\n";
        o += none(t.decisions.is_empty());
        for d in &t.decisions {
            o += &format!("- {d}\n");
        }
        o += "\n## Subtasks\n\n";
        o += none(t.subtasks.is_empty());
        for s in &t.subtasks {
            o += &format!("- [{}] {}\n", if s.done { "x" } else { " " }, s.text);
        }
        o += "\n## Steps\n\n";
        o += none(t.steps.is_empty());
        for (i, s) in t.steps.iter().enumerate() {
            o += &format!("{}. {}\n   - acceptance: {}\n   - verify: `{}`\n", i + 1, s.text, s.acceptance, s.verify);
        }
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
                "steps" => {
                    if let Some(v) = l.strip_prefix("   - acceptance: ") {
                        if let Some(s) = t.steps.last_mut() { s.acceptance = v.to_string() }
                    } else if let Some(v) = l.strip_prefix("   - verify: ") {
                        if let Some(s) = t.steps.last_mut() { s.verify = v.trim_start_matches('`').trim_end_matches('`').to_string() }
                    } else if let Some((n, rest)) = l.split_once(". ") {
                        if !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) {
                            t.steps.push(Step { text: rest.to_string(), ..Default::default() });
                        }
                    }
                }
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
    let p = Path::new(rel);
    if rel.is_empty() || p.is_absolute() || p.has_root() {
        return Err(format!("{rel:?} must be a relative path inside {DIR}/"));
    }
    for c in p.components() {
        match c {
            Component::Normal(_) | Component::CurDir => {}
            _ => return Err(format!("{rel:?} must stay inside {DIR}/")),
        }
    }
    Ok(root.join(DIR).join(p))
}

/// A task name or number from an agent: `task-3` or `3`.
pub fn parse_id(s: &str) -> Result<u32, String> {
    let n = s.trim().strip_prefix("task-").unwrap_or(s.trim());
    n.parse::<u32>().ok().filter(|n| *n > 0).ok_or_else(|| format!("{s:?} is not a task id (use task-N)"))
}

fn task_rel(id: u32) -> String {
    format!("tasks/task-{id}.md")
}

fn write(root: &Path, rel: &str, text: &str) -> Result<(), String> {
    let p = confined(root, rel)?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    std::fs::write(&p, text).map_err(|e| format!("can't write {rel}: {e}"))
}

pub fn load(root: &Path, id: u32) -> Result<Task, String> {
    let p = confined(root, &task_rel(id))?;
    let text = std::fs::read_to_string(&p).map_err(|_| format!("no task-{id}"))?;
    Task::parse(&text)
}

/// Every task file, by id.
pub fn all(root: &Path) -> Vec<Task> {
    let Ok(dir) = confined(root, "tasks").and_then(|d| std::fs::read_dir(d).map_err(|e| e.to_string())) else { return vec![] };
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
    use std::io::Write;
    let p = confined(root, "log.md")?;
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&p).map_err(|e| e.to_string())?;
    let ts = chrono::Local::now().format("%Y-%m-%d %H:%M");
    writeln!(f, "{ts} {}", one_line(line)).map_err(|e| e.to_string())
}

/// Write a task, then the queue and a log line.
fn save(root: &Path, t: &Task, what: &str) -> Result<(), String> {
    write(root, &task_rel(t.id), &t.render())?;
    write(root, "queue.md", &queue_text(&open(root)))?;
    log_line(root, &format!("{} {what}", t.name()))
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
        what.push(format!("status: {}", one_line(&s)));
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
    save(root, &t, &format!("updated: {}", what.join("; ")))?;
    Ok(t)
}

/// The `[context]` lines for open tasks; empty when there are none (so the block doesn't
/// change until a task's state or Status does).
pub fn context_lines(root: &Path) -> String {
    let open = open(root);
    if open.is_empty() {
        return String::new();
    }
    let mut o = format!("\n# Open tasks ({DIR}/queue.md; read a task's file in {DIR}/tasks/ before resuming it)\n");
    for t in open {
        o += &format!("{} ({}): {}. Status: {}\n", t.name(), t.state, t.title, if t.status.is_empty() { "(not set)" } else { &t.status });
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
