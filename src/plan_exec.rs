//! Plan execution (local AI design §5.3, slice 6): a Claude planner writes a task file with
//! numbered steps, each with an acceptance check and a verify command; a local model executes
//! it at the level the ladder grants (`local_ai::level_for`, L3 held at L2) and ends its reply
//! with `step k: PASS|FAIL <evidence>` per step. The app, not the model, decides each step:
//!
//! - A step passes only if the model reports PASS **and** the app's own verify run passes.
//!   A model FAIL, or no report line, fails the step whatever the verify run says.
//! - The app runs a verify command itself only if it is read-only and runs no code from the
//!   worktree (`read_only`): no shell, `rg` (no `--pre`, `-z`, `--hostname-bin`) or `findstr`,
//!   found on PATH outside the worktree. Anything else (`cargo test`, a script) would run
//!   model-written code before any Claude review, which is more than L2 grants: it is logged
//!   DEFERRED and listed for the Claude reviewer, who runs it. Full app-run verify waits for
//!   L3's sandbox (§5.3 clarification, orchestrator decision 2026-12-01).
//! - Each attempt and step goes into `.orchestrator/tasks/task-N/log.md` (app-written only).
//!   After `K` failed attempts on a task the app refuses another local turn on it and tells the
//!   orchestrator to hand it, with the log, to a Claude builder. Never a silent cloud fallback.

use crate::tasks::{self, Task};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Failed local attempts on one task before it escalates to a Claude builder.
pub const K: usize = 2;
/// Most steps in one plan for a local executor (checklist item 1).
pub const MAX_STEPS: usize = 15;
/// Programs the app runs itself as verify commands: read-only, and they run no other program.
pub const READ_ONLY_PROGRAMS: [&str; 2] = ["rg", "findstr"];
const VERIFY_TIMEOUT: Duration = Duration::from_secs(60);
/// Words that leave a choice to the executor (checklist item 3): a warning, not an error.
const JUDGMENT_WORDS: [&str; 6] = ["clean up", "improve", "as needed", "if needed", "appropriate", "etc"];

/// The executor's instructions, added to a local plan thread's system prompt (fixed text, so
/// the prompt stays byte-identical across turns).
pub const EXECUTOR_TEXT: &str = "You execute a plan a Claude planner wrote; it is quoted in your message after [plan]. \
Do its steps in order, one change per step, touching only the files it names. Make no choices the plan doesn't make; \
if a step can't be done exactly as written, stop there and report it as FAIL with the reason. You don't run commands: \
the app re-runs every step's verify command itself and doesn't take your word for it. End your reply with one line per \
step, exactly `step k: PASS <evidence>` or `step k: FAIL <evidence>`.";

/// The "plan for a local executor" checklist (§5.3), for the planner and the plan-reviewer.
pub const CHECKLIST: &str = "Plan for a local executor: 1. one change per step, at most ~10 steps per file and 15 per task; \
2. exact paths and line ranges, the code to replace quoted, the exact symbol or signature named; 3. no judgment words \
(\"clean up\", \"improve\", \"as needed\"): every choice is made; 4. every step has an acceptance check and a verify command \
that exits 0 on success (the app runs only read-only ones itself, like `rg -n ...`; `cargo test` ones go to the reviewer); \
5. out-of-scope files and stop-and-report conditions written out; 6. the context the model needs quoted, not \"see the \
design doc\"; 7. never security, auth, crypto, review or release work.";

/// The model's `step k: PASS|FAIL <evidence>` lines, by step number (the last one wins).
pub fn parse_report(text: &str) -> BTreeMap<usize, (bool, String)> {
    let mut out = BTreeMap::new();
    for l in text.lines() {
        let l = l.trim().trim_start_matches(['-', '*', '`', ' ']).trim_end_matches('`');
        let Some(rest) = l.strip_prefix("step ").or_else(|| l.strip_prefix("Step ")).or_else(|| l.strip_prefix("STEP ")) else { continue };
        let Some((n, rest)) = rest.split_once(':') else { continue };
        let Ok(n) = n.trim().parse::<usize>() else { continue };
        let rest = rest.trim_start();
        let (word, evidence) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        let pass = match word.to_ascii_uppercase().as_str() {
            "PASS" => true,
            "FAIL" => false,
            _ => continue,
        };
        out.insert(n, (pass, crate::vault::redact_clip(evidence, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(300)).0));
    }
    out
}

/// A verify command as argv, without a shell: words split on spaces, `'...'` and `"..."`
/// group. Shell operators outside quotes are refused, since nothing would run them.
pub fn split_command(cmd: &str) -> Result<Vec<String>, String> {
    let mut argv = vec![];
    let mut cur = String::new();
    let (mut quote, mut has) = (None::<char>, false);
    for c in cmd.trim().chars() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => cur.push(c),
            (None, '\'' | '"') => (quote, has) = (Some(c), true),
            (None, c) if c.is_whitespace() => {
                if has || !cur.is_empty() {
                    argv.push(std::mem::take(&mut cur));
                }
                has = false;
            }
            (None, '|' | '&' | ';' | '<' | '>' | '`' | '$' | '%' | '^') => {
                return Err(format!("verify command {cmd:?} uses the shell ({c:?}); give one plain command"));
            }
            (None, c) => cur.push(c),
        }
    }
    if quote.is_some() {
        return Err(format!("verify command {cmd:?} has an unclosed quote"));
    }
    if has || !cur.is_empty() {
        argv.push(cur);
    }
    if argv.is_empty() {
        return Err("empty verify command".into());
    }
    Ok(argv)
}

/// Why the app won't run `argv` itself (None: it is read-only and runs no other program).
pub fn read_only(argv: &[String]) -> Option<String> {
    let prog = argv[0].to_ascii_lowercase();
    let prog = prog.strip_suffix(".exe").unwrap_or(&prog);
    if !READ_ONLY_PROGRAMS.contains(&prog) || argv[0].contains(['/', '\\', ':']) {
        return Some(format!("{} could run code from the worktree; the app runs only {} itself at L2", argv[0], READ_ONLY_PROGRAMS.join(", ")));
    }
    // Only ASCII: findstr maps fullwidth characters to ASCII ones ('＼' to a backslash), so a path
    // that looks local could turn into a UNC path after the check (review s6 MED-1).
    if let Some(a) = argv.iter().skip(1).find(|a| !a.is_ascii()) {
        return Some(format!("{a} has non-ASCII characters; the app runs only plain-ASCII verify commands"));
    }
    // A UNC or device path would make the program open a connection to another machine
    // (and send the user's Windows credentials): refused in every argument and `=` value.
    if let Some(a) = argv.iter().skip(1).find(|a| is_unc_or_device(a) || a.split_once('=').is_some_and(|(_, v)| is_unc_or_device(v))) {
        return Some(format!("{a} is a network or device path; the app reads only local files"));
    }
    if prog == "findstr" {
        if let Some(a) = argv.iter().skip(1).find(|a| findstr_flag_ok(a).is_err()) {
            return Some(format!("findstr flag {a} isn't on the app's list of read-only flags"));
        }
    }
    // rg reads a worktree's `.git` file (`gitdir:`) for ignore rules; the model can't point it
    // elsewhere, since a local thread may not write `.git` (`local_ai::is_config_path`).
    if prog == "rg" {
        // Every argument is checked: a `--` may be the value of -e/-g and rg then still reads
        // later arguments as flags, so a bare `--` is refused outright (review s6 HIGH-1).
        for a in argv.iter().skip(1) {
            if a == "--" {
                return Some("rg with a bare `--` isn't run by the app (put the pattern after -e instead)".into());
            }
            if let Err(why) = rg_flag_ok(a) {
                return Some(why);
            }
        }
    }
    None
}

/// `\\host\share`, `//host/share`, `\\?\...`, `\\.\...` (any mix of slashes), or `\??\...`.
pub(crate) fn is_unc_or_device(a: &str) -> bool {
    let slash = |c: Option<char>| matches!(c, Some('\\' | '/'));
    let mut c = a.chars();
    let (p0, p1, p2, p3) = (c.next(), c.next(), c.next(), c.next());
    (slash(p0) && slash(p1)) || (slash(p0) && p1 == Some('?') && p2 == Some('?') && slash(p3))
}

/// findstr's flags that only search or shape output (any case, `/` or `-`). Refused: `/F:`
/// `/G:` `/D:` (they name files and folders, which could be network paths) and anything else.
const FINDSTR_FLAGS: [&str; 13] = ["b", "e", "l", "r", "s", "i", "x", "v", "n", "m", "o", "p", "offline"];

/// Is one findstr argument safe? A flag must be on `FINDSTR_FLAGS` or be `/C:<pattern>`;
/// other arguments are patterns or files (already checked for network paths).
fn findstr_flag_ok(a: &str) -> Result<(), ()> {
    let Some(flag) = a.strip_prefix('/').or_else(|| a.strip_prefix('-')) else { return Ok(()) };
    let flag = flag.to_ascii_lowercase();
    if FINDSTR_FLAGS.contains(&flag.as_str()) || flag.starts_with("c:") {
        Ok(())
    } else {
        Err(())
    }
}

/// rg's short flags that only search, filter or shape output (no value).
const RG_SHORT: &str = "acFHhIilnNopqsSuUvwx.";
/// rg's short flags that take a value: last in a cluster, the value is the next argument
/// (or attached digits, as in `-C2`, for the numeric ones).
const RG_SHORT_VALUE: &str = "egtTmABCM";
const RG_SHORT_NUMERIC: &str = "mABCM";
/// rg's long flags that only search, filter or shape output (no value).
const RG_LONG: [&str; 41] = [
    "fixed-strings", "ignore-case", "smart-case", "case-sensitive", "word-regexp", "line-regexp", "line-number",
    "no-line-number", "count", "count-matches", "files-with-matches", "files-without-match", "files", "invert-match",
    "only-matching", "pretty", "hidden", "no-ignore", "no-ignore-vcs", "no-ignore-dot", "no-ignore-global",
    "no-ignore-parent", "no-ignore-exclude", "no-ignore-files", "multiline", "multiline-dotall", "quiet",
    "with-filename", "no-filename", "heading", "no-heading", "vimgrep", "column", "byte-offset", "text", "unrestricted",
    "no-messages", "trim", "crlf", "no-config", "pcre2",
];
/// rg's long flags that take a value (`--flag=v` or `--flag v`).
const RG_LONG_VALUE: [&str; 13] = [
    "regexp", "glob", "iglob", "type", "type-not", "max-count", "context", "after-context", "before-context",
    "max-depth", "max-columns", "max-filesize", "sort",
];

/// Is one rg argument safe for the app to pass? An allowlist (review s6 re-review LOW-1): an
/// argument starting with `-` must be a known read-only flag or a cluster of them; anything
/// else, including flags a future rg adds, is refused. Other arguments are patterns or paths.
fn rg_flag_ok(a: &str) -> Result<(), String> {
    let runs = |what: &str| Err(format!("rg {what} runs other programs; the app won't run it"));
    let unknown = || Err(format!("rg flag {a} isn't on the app's list of read-only flags"));
    if let Some(long) = a.strip_prefix("--") {
        let (name, value) = match long.split_once('=') { Some((n, v)) => (n, Some(v)), None => (long, None) };
        // Named for the message: --pre/--pre-glob run a program per file, --search-zip runs
        // decompressors, --hostname-bin runs a program for hyperlinks.
        if name == "pre" || name.starts_with("pre-") || name == "search-zip" || name == "hostname-bin" {
            return runs(a);
        }
        return match value {
            None if RG_LONG.contains(&name) || RG_LONG_VALUE.contains(&name) => Ok(()),
            Some(_) if RG_LONG_VALUE.contains(&name) => Ok(()),
            _ => unknown(),
        };
    }
    let Some(cluster) = a.strip_prefix('-').filter(|c| !c.is_empty()) else {
        return if a == "-" { unknown() } else { Ok(()) };
    };
    let chars: Vec<char> = cluster.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c == 'z' {
            return runs(a);
        }
        if RG_SHORT_VALUE.contains(c) {
            let rest = chars.iter().skip(i + 1);
            let digits = RG_SHORT_NUMERIC.contains(c) && rest.clone().all(char::is_ascii_digit);
            return if rest.len() == 0 || digits { Ok(()) } else { unknown() };
        }
        if !RG_SHORT.contains(c) {
            return unknown();
        }
    }
    Ok(())
}

/// `name.exe` on `path_var`, skipping relative entries and any folder inside `cwd` (a model
/// could plant a program there).
pub fn find_program(name: &str, path_var: &OsStr, cwd: &Path) -> Option<PathBuf> {
    let file = if name.to_ascii_lowercase().ends_with(".exe") { name.to_string() } else { format!("{name}.exe") };
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    std::env::split_paths(path_var).filter(|d| d.is_absolute()).find_map(|d| {
        let real = std::fs::canonicalize(&d).ok()?;
        if real.starts_with(&cwd) {
            return None;
        }
        let p = real.join(&file);
        p.is_file().then_some(p)
    })
}

/// The app's own check of one step.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    Pass(String),
    Fail(String),
    /// Not run by the app (it would run worktree code): the reviewer runs it.
    Deferred(String),
}

/// Run one verify command in `cwd` if it is read-only (hidden, no stdin, a time limit).
pub fn verify(cwd: &Path, cmd: &str, path_var: &OsStr) -> Check {
    if cmd.trim().is_empty() {
        return Check::Fail("the step has no verify command".into());
    }
    let argv = match split_command(cmd) {
        Ok(a) => a,
        Err(e) => return Check::Fail(e),
    };
    if let Some(why) = read_only(&argv) {
        return Check::Deferred(why);
    }
    let Some(prog) = find_program(&argv[0], path_var, cwd) else {
        return Check::Deferred(format!("{} isn't installed (outside the worktree)", argv[0]));
    };
    let mut c = std::process::Command::new(prog);
    c.args(argv.iter().skip(1)).current_dir(cwd).stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    for (k, _) in std::env::vars_os() {
        if k.to_str().is_some_and(|k| crate::runner::is_routing_var(k) || k.eq_ignore_ascii_case("RIPGREP_CONFIG_PATH")) {
            c.env_remove(&k);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = match c.spawn() {
        Ok(ch) => ch,
        Err(e) => return Check::Fail(format!("can't run {}: {e}", argv[0])),
    };
    let read = |s: Option<Box<dyn std::io::Read + Send>>| std::thread::spawn(move || {
        let mut b = vec![];
        if let Some(mut s) = s {
            let _ = s.read_to_end(&mut b);
        }
        b
    });
    let out = read(child.stdout.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>));
    let err = read(child.stderr.take().map(|s| Box::new(s) as Box<dyn std::io::Read + Send>));
    let t0 = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if t0.elapsed() < VERIFY_TIMEOUT => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let mut text = String::from_utf8_lossy(&out.join().unwrap_or_default()).to_string();
    text += &String::from_utf8_lossy(&err.join().unwrap_or_default());
    let tail = crate::vault::redact_clip(&text, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(200)).0;
    match status {
        Some(s) if s.success() => Check::Pass(format!("exit 0 {tail}").trim().to_string()),
        Some(s) => Check::Fail(format!("exit {} {tail}", s.code().unwrap_or(-1)).trim().to_string()),
        None => Check::Fail(format!("timed out after {}s", VERIFY_TIMEOUT.as_secs())),
    }
}

/// What's wrong with `task` as a plan for a local executor: errors (it won't run) and
/// warnings (judgment words).
pub fn lint(task: &Task) -> (Vec<String>, Vec<String>) {
    let (mut errs, mut warns) = (vec![], vec![]);
    if task.steps.is_empty() {
        errs.push("it has no numbered steps".into());
    }
    if task.steps.len() > MAX_STEPS {
        errs.push(format!("it has {} steps; split it to at most {MAX_STEPS}", task.steps.len()));
    }
    for (i, s) in task.steps.iter().enumerate() {
        let k = i + 1;
        if s.acceptance.trim().is_empty() {
            errs.push(format!("step {k} has no acceptance check"));
        }
        if s.verify.trim().is_empty() {
            errs.push(format!("step {k} has no verify command"));
        } else if let Err(e) = split_command(&s.verify) {
            errs.push(format!("step {k}: {e}"));
        }
        let lower = s.text.to_lowercase();
        if let Some(w) = JUDGMENT_WORDS.iter().find(|w| lower.split(|c: char| !c.is_alphanumeric() && c != ' ').any(|p| p.contains(*w))) {
            warns.push(format!("step {k} says \"{w}\": the plan should make that choice"));
        }
    }
    (errs, warns)
}

/// Failed attempts recorded in task `id`'s log.
/// Every local thread on the task counts, since they share the one log.
pub fn failed_attempts(root: &Path, id: u32) -> Result<usize, String> {
    Ok(attempts(root, id)?.iter().filter(|pass| !**pass).count())
}

/// Every attempt in the log, in order: PASS (true) or FAIL. Lines are `<date> <time> attempt
/// N: PASS|FAIL ...`, written only by `check_attempt`.
fn attempts(root: &Path, id: u32) -> Result<Vec<bool>, String> {
    Ok(tasks::read_task_log(root, id)?.lines().filter_map(|l| {
        let mut parts = l.splitn(3, ' ');
        let rest = parts.nth(2)?.strip_prefix("attempt ")?;
        let (n, verdict) = rest.split_once(": ")?;
        n.parse::<usize>().ok()?;
        Some(verdict.starts_with("PASS"))
    }).collect())
}

/// May a local thread in `cwd` start (another) L2+ turn on task `id` of workspace `root`?
/// Ok carries warnings to show; Err says why not (escalated, a bad plan, or a cwd that could
/// reach the task files).
pub fn gate(root: &Path, cwd: &Path, id: u32) -> Result<(Task, Vec<String>), String> {
    let failed = failed_attempts(root, id)?;
    if failed >= K {
        return Err(format!(
            "task-{id} has failed {failed} local attempts (limit {K}): it is escalated to a Claude builder. Spawn a builder (not local) and give it the log, {}/{}; no local turn runs on it again",
            tasks::DIR, tasks::task_log_rel(id)
        ));
    }
    let task = tasks::load(root, id)?;
    let (errs, warns) = lint(&task);
    if !errs.is_empty() {
        return Err(format!("task-{id} isn't a plan a local model can execute: {}. Re-plan it with task_update (steps, each with acceptance and verify)", errs.join("; ")));
    }
    // The task files and their log must be out of the executor's reach (it writes only in its cwd).
    let real = |p: &Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let orch = real(&root.join(tasks::DIR));
    let cwd = real(cwd);
    if orch.starts_with(&cwd) || real(root) == cwd {
        return Err(format!("task-{id}: the local thread's folder contains the task files; it needs its own worktree outside {}", root.display()));
    }
    // Nor may its own folder hold task files of its own (§5.3: the thread's folder may not contain `.orchestrator/`).
    if std::fs::symlink_metadata(cwd.join(tasks::DIR)).is_ok() {
        return Err(format!("task-{id}: the local thread's folder {} has a {}/ folder; a local executor's worktree may not contain one", cwd.display(), tasks::DIR));
    }
    Ok((task, warns))
}

/// One checked attempt.
#[derive(Debug, PartialEq)]
pub struct Outcome {
    pub attempt: usize,
    pub pass: bool,
    pub failed: Vec<usize>,
    pub deferred: Vec<(usize, String)>,
    /// Total failed attempts on the task, this one included.
    pub failed_total: usize,
}

/// Check a finished local turn's work on task `id`: the model's report against the app's own
/// verify runs, step by step; append it all to the task's log. `turn_error` marks a turn that
/// ended in an error (it fails the attempt).
pub fn check_attempt(root: &Path, cwd: &Path, id: u32, model_text: &str, turn_error: bool, path_var: &OsStr) -> Result<Outcome, String> {
    let task = tasks::load(root, id)?;
    let reported = parse_report(model_text);
    let attempt = attempts(root, id)?.len() + 1;
    let (mut lines, mut failed, mut deferred) = (vec![], vec![], vec![]);
    for (i, s) in task.steps.iter().enumerate() {
        let k = i + 1;
        let (model, evidence) = match reported.get(&k) {
            Some((p, e)) => (Some(*p), e.clone()),
            None => (None, String::new()),
        };
        let check = verify(cwd, &s.verify, path_var);
        let ok = model == Some(true) && !matches!(check, Check::Fail(_));
        let (word, app) = match &check {
            Check::Pass(e) => ("PASS", e.clone()),
            Check::Fail(e) => ("FAIL", e.clone()),
            Check::Deferred(e) => ("DEFERRED", e.clone()),
        };
        let model_word = match model { Some(true) => "PASS", Some(false) => "FAIL", None => "no report" };
        let verdict = if !ok { "FAIL" } else if matches!(check, Check::Deferred(_)) { "DEFERRED" } else { "PASS" };
        lines.push(format!("step {k} (attempt {attempt}): {verdict} (model: {model_word} {evidence}; app verify `{}`: {word} {app})", s.verify.replace('`', "'")));
        if !ok {
            failed.push(k);
        } else if let Check::Deferred(why) = check {
            deferred.push((k, format!("`{}` ({why})", s.verify)));
        }
    }
    let pass = !turn_error && failed.is_empty() && !task.steps.is_empty();
    let failed_total = failed_attempts(root, id)? + usize::from(!pass);
    let why = if turn_error { " (the turn ended in an error)".to_string() } else if failed.is_empty() { String::new() } else { format!(" (steps {})", join(&failed)) };
    lines.push(format!("attempt {attempt}: {}{why}", if pass { "PASS" } else { "FAIL" }));
    tasks::append_task_log(root, id, &lines)?;
    Ok(Outcome { attempt, pass, failed, deferred, failed_total })
}

/// `check_attempt`, and if the app can't check the work, a failed attempt logged with the
/// reason: an attempt the app couldn't check still counts toward K (review s6 MED-1).
pub fn check_or_fail(root: &Path, cwd: &Path, id: u32, model_text: &str, turn_error: bool, path_var: &OsStr) -> Result<Outcome, String> {
    match check_attempt(root, cwd, id, model_text, turn_error, path_var) {
        Ok(o) => Ok(o),
        Err(e) => record_failed(root, id, &format!("the app couldn't check the work: {e}")),
    }
}

/// Log a failed attempt that wasn't checked step by step.
pub fn record_failed(root: &Path, id: u32, why: &str) -> Result<Outcome, String> {
    let all = attempts(root, id)?;
    let attempt = all.len() + 1;
    tasks::append_task_log(root, id, &[format!("attempt {attempt}: FAIL ({why})")])?;
    let failed_total = all.iter().filter(|p| !**p).count() + 1;
    Ok(Outcome { attempt, pass: false, failed: vec![], deferred: vec![], failed_total })
}

fn join(v: &[usize]) -> String {
    v.iter().map(usize::to_string).collect::<Vec<_>>().join(", ")
}

/// What the orchestrator hears about an attempt: the next move under §5.3.
pub fn report(id: u32, o: &Outcome) -> String {
    let log = format!("{}/{}", tasks::DIR, tasks::task_log_rel(id));
    let deferred = if o.deferred.is_empty() {
        String::new()
    } else {
        format!(" Not run by the app (would run worktree code), so the reviewer must run them: {}.", o.deferred.iter().map(|(k, c)| format!("step {k} {c}")).collect::<Vec<_>>().join("; "))
    };
    if o.pass {
        return format!("Plan check task-{id} attempt {}: PASS by the app's checks. Next: a fresh Claude reviewer reviews the diff; commit only after it passes.{deferred} Log: {log}", o.attempt);
    }
    let failed = if o.failed.is_empty() { String::new() } else { format!(" (steps {})", join(&o.failed)) };
    if o.failed_total >= K {
        format!("Plan check task-{id} attempt {}: FAIL{failed}. That is {} failed local attempts: escalated. Spawn a Claude builder (not local) on task-{id} and give it the log, {log}; no local turn will run on it again.", o.attempt, o.failed_total)
    } else {
        format!("Plan check task-{id} attempt {}: FAIL{failed}. Re-plan the failing steps with task_update, then send the thread on again ({} local attempt left before it escalates to a Claude builder). Log: {log}", o.attempt, K - o.failed_total)
    }
}

#[cfg(test)]
#[path = "plan_exec_tests.rs"]
mod tests;
