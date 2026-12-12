//! The `PreToolUse` hook of a shared session and its app-owned settings (plan
//! docs/plan-shared-workspaces-v2.md §2.7, ported from the 0.9.0 hook).
//!
//! Every session of a shared workspace runs with `--setting-sources=` and one settings file
//! the app writes in its own data dir: deny rules, an `ask` rule for every built-in file
//! tool (the floor), and one hook (matcher `*`, this exe with `--policy-hook <scope file>`).
//! The hook is a tool-name allowlist (`TOOLS`): file tools are allowed only when every path
//! passes `shared_path`; shell and web tools are sent to a prompt (`ask`); the app's own MCP
//! tools get no decision (the app's MCP table decides); every other name is blocked. Any
//! failure (bad input, an error, a panic, a hang) exits 2, which blocks. The hook never opens
//! a window: it reads stdin, writes stdout/stderr and exits within `WATCHDOG`.
//!
//! B1: the write-deny on the import closure (`policy::imports`): every file the scan reached is
//! listed in a second per-session file (`--policy-hook <scope file> <closure file>`); Edit,
//! Write, MultiEdit and NotebookEdit on any of them are blocked. A missing or unreadable
//! closure file blocks every call (exit 2). Shell commands that make a link to a network or
//! device path are blocked too (A3 gap: resolving such a link makes Windows connect out).

use super::pathrule::{self, Access, Resolve, Scope, PATH_ARGS};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The argument that runs this exe as the hook (main.rs dispatches it before anything else).
pub const HOOK_ARG: &str = "--policy-hook";

/// The hook's `timeout` in the settings file, in seconds.
pub const HOOK_TIMEOUT_S: u64 = 10;

/// The hook gives up and blocks (exit 2) after this, well before the CLI's timeout.
pub const WATCHDOG: Duration = Duration::from_secs(4);

/// The most hook input read (a Write's content can be large; more is refused).
const MAX_INPUT: u64 = 32 << 20;

/// What the hook does with one allowed tool name.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Rule {
    /// A built-in file tool: allowed when every path passes the path rule, else blocked.
    Path,
    /// A tool with no path (no path-like field allowed): no decision, the CLI's rules decide.
    NoPath,
    /// A shell or web tool: always a prompt (the app's cards).
    Ask,
}

/// The tool-name allowlist (plan §2.7, I2). A name not here and not `mcp__app__*` is blocked.
/// Not here on purpose: `Agent`/`Task`, `BashOutput`, `KillShell`, `ExitPlanMode`, `Skill`.
const TOOLS: [(&str, Rule); 13] = [
    ("Read", Rule::Path),
    ("Glob", Rule::Path),
    ("Grep", Rule::Path),
    ("Edit", Rule::Path),
    ("Write", Rule::Path),
    ("MultiEdit", Rule::Path),
    ("NotebookEdit", Rule::Path),
    ("TodoWrite", Rule::NoPath),
    // Loads tool schemas only (deferred `mcp__app__*` tools); which of them a shared session
    // may call is the app's MCP table's decision.
    ("ToolSearch", Rule::NoPath),
    ("Bash", Rule::Ask),
    ("PowerShell", Rule::Ask),
    ("WebFetch", Rule::Ask),
    ("WebSearch", Rule::Ask),
];

/// The app's own MCP tools: no decision here, the app's MCP table checks each call.
const APP_MCP: &str = "mcp__app__";

/// Write tools: the path rule's write-deny applies.
const WRITE_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];

/// Built-in file tools: each gets an `ask` rule (the floor) in the settings file.
pub const FILE_TOOLS: [&str; 7] = ["Read", "Edit", "Write", "MultiEdit", "NotebookEdit", "Glob", "Grep"];

/// Tools the CLI's read-deny rules name.
const READ_RULE_TOOLS: [&str; 3] = ["Read", "Grep", "Glob"];

/// What the hook answers.
#[derive(Debug, PartialEq)]
pub enum Decision {
    /// Exit 0 with an explicit allow.
    Allow,
    /// Exit 0 with an explicit ask: the user is prompted (the app's cards).
    Ask,
    /// Exit 0, no output: the CLI's own rules decide.
    None,
    /// Exit 2: blocked, the reason on stderr.
    Block(String),
}

/// Decide one hook call with an empty import closure (tests of the path and tool rules).
#[cfg(test)]
pub fn decide(scope: &Scope, input: &Value, os: &dyn Resolve) -> Decision {
    decide_with(scope, &[], input, os)
}

/// Decide one hook call. `input` is the CLI's PreToolUse JSON; `closure` the import closure
/// (resolved paths) writes may not touch.
pub fn decide_with(scope: &Scope, closure: &[PathBuf], input: &Value, os: &dyn Resolve) -> Decision {
    let Some(tool) = input.get("tool_name").and_then(Value::as_str) else { return Decision::Block("the hook input has no tool name".into()) };
    let Some(args) = input.get("tool_input").and_then(Value::as_object) else { return Decision::Block("the hook input has no tool input".into()) };
    if tool.starts_with(APP_MCP) {
        return Decision::None;
    }
    let Some(rule) = TOOLS.iter().find(|(t, _)| *t == tool).map(|(_, r)| *r) else {
        return Decision::Block(format!("{tool} is not a tool a shared session may use"));
    };
    match rule {
        Rule::Ask => match links_to_network(args) {
            Some(t) => Decision::Block(format!("a shared session may not make a link to a network or device path ({t})")),
            None => Decision::Ask,
        },
        Rule::NoPath => match args.keys().find(|k| pathrule::path_like(k)) {
            Some(k) => Decision::Block(format!("{tool} has a path field ({k})")),
            None => Decision::None,
        },
        Rule::Path => {
            let fields = PATH_ARGS.iter().find(|(t, _)| *t == tool).map(|(_, f)| *f).unwrap_or(&[]);
            if let Some(k) = args.keys().find(|k| pathrule::path_like(k) && !fields.contains(&k.as_str())) {
                return Decision::Block(format!("{tool} has an unexpected path field ({k})"));
            }
            match check_file_tool(scope, closure, tool, fields, args, input.get("cwd").and_then(Value::as_str), os) {
                Ok(()) => Decision::Allow,
                Err(e) => Decision::Block(e),
            }
        }
    }
}

/// A shell command that makes a link (`mklink`, `New-Item -ItemType SymbolicLink|Junction|
/// HardLink`, `ln`, `fsutil hardlink`, .NET `CreateSymbolicLink`/`CreateJunction`) and names a
/// network or device path anywhere: that path, else None. Over-matching only refuses.
fn links_to_network(args: &serde_json::Map<String, Value>) -> Option<String> {
    let cmd = args.get("command").and_then(Value::as_str)?;
    let low = cmd.to_ascii_lowercase();
    let words: Vec<&str> = low.split(|c: char| c.is_whitespace() || matches!(c, ';' | '&' | '|' | '(' | ')')).filter(|w| !w.is_empty()).collect();
    let makes_link = low.contains("mklink")
        || low.contains("symboliclink")
        || low.contains("junction")
        || low.contains("hardlink")
        || low.contains("createsymbolic")
        || words.iter().any(|w| *w == "ln" || w.ends_with("/ln") || w.ends_with("\\ln"));
    if !makes_link {
        return None;
    }
    cmd.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '=' | ',' | '(' | ')' | ';' | '&' | '|' | '`'))
        .map(|t| t.trim_start_matches(':'))
        .find(|t| crate::plan_exec::is_unc_or_device(t))
        .map(str::to_string)
}

fn check_file_tool(scope: &Scope, closure: &[PathBuf], tool: &str, fields: &[&str], args: &serde_json::Map<String, Value>, cwd: Option<&str>, os: &dyn Resolve) -> Result<(), String> {
    let access = if WRITE_TOOLS.contains(&tool) { Access::Write } else { Access::Read };
    let text = |k: &str| -> Result<Option<&str>, String> {
        match args.get(k) {
            None => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.as_str())),
            Some(_) => Err(format!("{tool}'s {k} is not text")),
        }
    };
    // The CLI takes absolute paths; anything else (relative, `~`, `/x`) it may read another
    // way than we do, so it is refused.
    let abs = |p: &str| -> Result<PathBuf, String> {
        let b = p.as_bytes();
        if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') {
            let resolved = pathrule::shared_path_with(scope, p, access, os)?;
            if access == Access::Write && closure.iter().any(|c| same_file(c, &resolved)) {
                return Err(format!("{p} is read by the shared folder's CLAUDE.md (its import closure): not writable in a shared session"));
            }
            Ok(resolved)
        } else {
            Err(format!("{p}: a shared session uses full paths (C:\\...)"))
        }
    };
    match tool {
        "Glob" | "Grep" => {
            let base = match text("path")? {
                Some(p) => abs(p)?,
                None => abs(cwd.ok_or("no path and no working folder")?)?,
            };
            let pat = if tool == "Glob" { Some(text("pattern")?.ok_or("Glob has no pattern")?) } else { text("glob")? };
            if let Some(p) = pat {
                pathrule::shared_pattern_with(scope, &base, p, os)?;
            }
            Ok(())
        }
        _ => {
            let mut any = false;
            for f in fields {
                if let Some(p) = text(f)? {
                    abs(p)?;
                    any = true;
                }
            }
            if any { Ok(()) } else { Err(format!("{tool} has no path")) }
        }
    }
}

/// Two resolved paths name the same file (Windows: case-blind, either slash).
pub(super) fn same_file(a: &Path, b: &Path) -> bool {
    let n = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    n(a) == n(b)
}

/// The hook's stdout for an allow or an ask.
fn decision_json(decision: &str, why: &str) -> String {
    json!({"hookSpecificOutput": {"hookEventName": "PreToolUse", "permissionDecision": decision, "permissionDecisionReason": why}}).to_string()
}

/// Read the input, decide, write the answer; the exit code. Every failure is 2.
pub fn answer(scope_file: Option<&Path>, closure_file: Option<&Path>, input: &mut dyn Read, out: &mut dyn std::io::Write, err: &mut dyn std::io::Write, os: &dyn Resolve) -> i32 {
    let block = |err: &mut dyn std::io::Write, why: &str| {
        let _ = writeln!(err, "Blocked in a shared workspace: {why}");
        2
    };
    let scope: Scope = match scope_file.map(std::fs::read).map(|r| r.map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))) {
        Some(Ok(s)) => s,
        Some(Err(e)) => return block(err, &format!("the scope file can't be read ({e})")),
        None => return block(err, "no scope file"),
    };
    // The import closure: a missing or unreadable file blocks (never read as empty).
    let closure: Vec<PathBuf> = match closure_file.map(std::fs::read).map(|r| r.map_err(|e| e.to_string()).and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()))) {
        Some(Ok(c)) => c,
        Some(Err(e)) => return block(err, &format!("the import closure file can't be read ({e})")),
        None => return block(err, "no import closure file"),
    };
    let mut buf = Vec::new();
    if input.take(MAX_INPUT + 1).read_to_end(&mut buf).is_err() || buf.len() as u64 > MAX_INPUT {
        return block(err, "the hook input can't be read");
    }
    let Ok(v) = serde_json::from_slice::<Value>(&buf) else { return block(err, "the hook input isn't JSON") };
    let line = match decide_with(&scope, &closure, &v, os) {
        Decision::Allow => decision_json("allow", "inside the shared workspace"),
        Decision::Ask => decision_json("ask", "a shared workspace asks before shell and web tools"),
        Decision::None => return 0,
        Decision::Block(why) => return block(err, &why),
    };
    if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
        return block(err, "the answer can't be written");
    }
    0
}

/// Run `work` on its own thread; 2 if it panics or takes longer than `limit` (a hang blocks).
pub fn with_watchdog(limit: Duration, work: impl FnOnce() -> i32 + Send + 'static) -> i32 {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let code = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or(2);
        let _ = tx.send(code);
    });
    match rx.recv_timeout(limit) {
        Ok(0) => 0,
        // Only 0 and 2 ever leave the hook: 1 would be a non-blocking error to the CLI.
        Ok(_) | Err(_) => 2,
    }
}

/// `orchestrator.exe --policy-hook <scope file> <closure file>`: the hook process. Returns the
/// exit code.
pub fn run(args: &[std::ffi::OsString]) -> i32 {
    let at = args.iter().position(|a| a == HOOK_ARG);
    let scope_file = at.and_then(|i| args.get(i + 1)).map(PathBuf::from);
    let closure_file = at.and_then(|i| args.get(i + 2)).map(PathBuf::from);
    with_watchdog(WATCHDOG, move || {
        let (mut i, mut o, mut e) = (std::io::stdin().lock(), std::io::stdout().lock(), std::io::stderr().lock());
        answer(scope_file.as_deref(), closure_file.as_deref(), &mut i, &mut o, &mut e, &pathrule::Os)
    })
}

/// A path as a Claude Code permission rule wants it: POSIX form from the filesystem root
/// (`C:\a\b` is `//c/a/b`).
fn rule_path(p: &Path) -> Option<String> {
    let s = p.to_str()?.replace('\\', "/");
    let b = s.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/').then(|| format!("//{}{}", (b[0] as char).to_ascii_lowercase(), s[2..].trim_end_matches('/')))
}

/// The deny rules of a shared session (§2.7): the second layer behind the hook.
pub fn deny_rules(scope: &Scope) -> Vec<String> {
    use super::pathrule::DENY_PATTERNS;
    let mut names: Vec<String> = DENY_PATTERNS.iter().flat_map(|p| [format!("**/{p}"), format!("**/{p}/**")]).collect();
    let abs: Vec<String> = scope.read_deny.iter().filter_map(|d| rule_path(d)).flat_map(|d| [d.clone(), format!("{d}/**")]).collect();
    names.extend(abs);
    let mut out: Vec<String> = READ_RULE_TOOLS.iter().flat_map(|t| names.iter().map(move |n| format!("{t}({n})"))).collect();
    let mut write: Vec<String> = ["**/.*", "**/.*/**", "**/HEAD", "**/*.code-workspace", "**/*.sublime-project", "**/CLAUDE.md", "**/CLAUDE.local.md"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    write.extend(names);
    out.extend(WRITE_TOOLS.iter().flat_map(|t| write.iter().map(move |n| format!("{t}({n})"))));
    out
}

/// The hook's command line: this exe, the scope file and the closure file, quoted, forward
/// slashes (read the same by the shells the CLI may use).
pub fn hook_command(exe: &Path, scope_file: &Path, closure_file: &Path) -> String {
    let q = |p: &Path| format!("\"{}\"", p.to_string_lossy().replace('\\', "/"));
    format!("{} {HOOK_ARG} {} {}", q(exe), q(scope_file), q(closure_file))
}

/// The app-owned settings file of a shared session: `env` (the turn's pinned routing), no
/// allow rules, the deny rules, an `ask` floor on every file tool, and the hook.
pub fn settings_json(env: Value, scope: &Scope, hook_command: &str) -> String {
    json!({
        "env": env,
        "permissions": {
            "allow": [],
            "additionalDirectories": [],
            "disableBypassPermissionsMode": "disable",
            "deny": deny_rules(scope),
            "ask": FILE_TOOLS,
        },
        "hooks": {"PreToolUse": [{"matcher": "*", "hooks": [{
            "type": "command", "command": hook_command, "timeout": HOOK_TIMEOUT_S, "onFailure": "block",
        }]}]},
    })
    .to_string()
}

#[cfg(test)]
#[path = "hook_tests.rs"]
mod tests;
