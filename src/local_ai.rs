//! The capability ladder for local-model threads (docs/local-ai-design.md §5.1, §5.4).
//!
//!   L0 - nothing (refused)
//!   L1 - Read, Glob, Grep + the app's MCP tools; approval cards for anything else
//!   L2 - L1 + Edit, Write; ask mode, so every edit reaches `App::approve` (which allows a
//!        plain in-cwd write without a card); only in its own git worktree; only with a task file
//!   L3 - L2 + Bash: allowlisted commands run, anything else is an approval card
//!
//! A local thread never gets bypassPermissions, web tools, subagents, or git commit/push,
//! and some roles (reviews, releases, auth/crypto, security tests) never run locally.

use crate::config::Settings;
use std::collections::VecDeque;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

/// Highest level of the ladder.
pub const MAX_LEVEL: u8 = 3;

/// Tools a local thread never gets, at any level.
pub const LOCAL_DENY_TOOLS: [&str; 5] = ["WebSearch", "WebFetch", "Task", "Agent", "NotebookEdit"];

/// Tools that write a file named in their input.
const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "MultiEdit", "NotebookEdit"];

/// Paths of the config deny rules: Claude Code's config, and git's (a worktree's `.git` file
/// can be pointed at a gitdir whose config runs commands on the next `git status`).
const CONFIG_RULE_PATHS: [&str; 8] = [".claude/**", "**/.claude/**", ".mcp.json", "**/.mcp.json", ".git", "**/.git", ".git/**", "**/.git/**"];

/// L3 (Bash) runs code as the user: allowlisted `cargo test` runs the model's own code,
/// `rg --pre` and `git -c` run commands. Nothing contains that yet, so L3 is off (clamped to
/// L2) until slice 6 adds a sandbox. The L3 grant stays, unreachable.
pub const L3_ENABLED: bool = false;

/// The CLI deny rules of every local turn (deny beats allow and acceptEdits): the tools
/// above, git commit/push, and any write to Claude Code's config (a `.claude` folder or a
/// `.mcp.json`), where a planted hook or apiKeyHelper would run on a later cloud turn with
/// the user's credentials. `ConfigGuard` backs this up for spellings the rules can't see.
pub fn local_deny_rules() -> Vec<String> {
    let mut rules: Vec<String> = LOCAL_DENY_TOOLS.iter().map(|t| t.to_string()).collect();
    rules.extend(["Bash(git commit:*)".to_string(), "Bash(git push:*)".to_string()]);
    for t in EDIT_TOOLS {
        for p in CONFIG_RULE_PATHS {
            rules.push(format!("{t}({p})"));
        }
    }
    rules
}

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

/// Where task files come from (a trait so `level_for`'s tests can fake it).
pub trait TaskSource {
    /// Is task `id` a real, open task file of the workspace at `root`?
    fn has_task(&self, root: &Path, id: u32) -> bool;
}

/// The workspace's task files (`crate::tasks`): task `id` loads (confined to the tasks
/// folder, no links), carries that id, and is open or blocked. 0 means "no task", even if a
/// `task-0.md` exists.
pub struct OpenTasks;

impl TaskSource for OpenTasks {
    fn has_task(&self, root: &Path, id: u32) -> bool {
        id != 0 && crate::tasks::load(root, id).is_ok_and(|t| t.id == id && crate::tasks::is_open(&t))
    }
}

/// The level a local turn of thread `name` on `model` runs at, or why it may not run.
/// `task` is the thread's task file id (0 = none); `read_only` is a turn that only reads
/// (a handoff summary).
/// Model names as the ladder compares them: trimmed, any letter case (so a variant spelling
/// in one setting can't lift a cap another setting puts on the model).
fn same_model(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// The level the user set for `model` in `local_levels` (the lowest, if several spellings match).
pub fn configured_level(settings: &Settings, model: &str) -> Option<u8> {
    settings.local_levels.iter().filter(|(m, _)| same_model(m, model)).map(|(_, l)| *l).min()
}

pub fn level_for(settings: &Settings, name: &str, model: &str, root: &Path, task: u32, tasks: &dyn TaskSource, read_only: bool) -> Result<u8, String> {
    if let Some(why) = never_local(name) {
        return Err(why);
    }
    let mut level = configured_level(settings, model).unwrap_or(1).min(MAX_LEVEL);
    if level == 0 {
        return Err(format!("local model {model} is at L0 (unusable): it may not run any turn"));
    }
    // Uncensored (abliterated) models follow injected instructions: L1 until the user says otherwise.
    if settings.local_uncensored.iter().any(|m| same_model(m, model)) && !settings.local_uncensored_ok.iter().any(|m| same_model(m, model)) {
        level = level.min(1);
    }
    // L2+ is for executing a Claude-written plan only.
    if level >= 2 && !tasks.has_task(root, task) {
        level = 1;
    }
    if read_only {
        level = level.min(1);
    }
    if level >= 3 && !L3_ENABLED {
        level = 2;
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
        // Ask mode at every level, never acceptEdits: the CLI would accept an in-cwd edit
        // without asking, leaving only its own deny-rule matcher between the model and hook
        // scripts or `.git` during the turn (review round 3, MED-1).
        2 => ("Read,Glob,Grep,Edit,Write", "manual"),
        3 => ("Read,Glob,Grep,Edit,Write,Bash", "manual"),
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
    let not_linked = || format!("{} is not a linked git worktree", cwd.display());
    let gitdir = text.lines().next().and_then(|l| l.trim().strip_prefix("gitdir:")).ok_or_else(not_linked)?;
    let gitdir = resolve(cwd, Path::new(gitdir.trim())).ok_or_else(not_linked)?;
    // A real one: <repo>/.git/worktrees/<name>, outside the worktree, pointing back at it.
    let parts: Vec<String> = gitdir.components().filter_map(|c| match c {
        Component::Normal(n) => Some(win_name(&n.to_string_lossy())),
        _ => None,
    }).collect();
    let n = parts.len();
    if n < 3 || parts[n - 2] != "worktrees" || parts[n - 3] != ".git" || inside(cwd, &gitdir) {
        return Err(not_linked());
    }
    let back = std::fs::read_to_string(gitdir.join("gitdir")).unwrap_or_default();
    let back = resolve(&gitdir, Path::new(back.trim())).ok_or_else(not_linked)?;
    if lower(&back) != lower(&dot_git) {
        return Err(format!("{} is not this folder's own worktree", gitdir.display()));
    }
    Ok(())
}

/// `p` made absolute against `cwd` with `.` and `..` resolved (None if it climbs above the root).
fn resolve(cwd: &Path, p: &Path) -> Option<PathBuf> {
    let full = if p.is_absolute() { p.to_path_buf() } else { cwd.join(p) };
    let mut out = PathBuf::new();
    for c in full.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            c => out.push(c),
        }
    }
    Some(out)
}

/// The file an edit tool call writes, resolved against `cwd`. Some(None) = an edit tool
/// whose path is missing or unusable; None = not an edit tool.
fn edit_target(cwd: &Path, tool: &str, input: &serde_json::Value) -> Option<Option<PathBuf>> {
    if !EDIT_TOOLS.contains(&tool) {
        return None;
    }
    Some(edit_path_str(tool, input).filter(|p| fully_qualified(p)).and_then(|p| resolve(cwd, Path::new(p))))
}

/// The raw path an edit call names. NotebookEdit reads `notebook_path` only; other tools read
/// `file_path`. Both fields present with different values is ambiguous: unusable (LOW-2 round 5).
fn edit_path_str<'a>(tool: &str, input: &'a serde_json::Value) -> Option<&'a str> {
    let get = |k: &str| input.get(k).and_then(|v| v.as_str());
    if tool == "NotebookEdit" {
        return get("notebook_path");
    }
    match (input.get("file_path"), input.get("notebook_path")) {
        (Some(f), Some(n)) if f != n => None,
        _ => get("file_path").or_else(|| get("notebook_path")),
    }
}

/// An edit call whose path is present as a string but not a fully-qualified absolute path
/// (relative, `~`, padded, ambiguous): the deny message tells the model to use an absolute one.
pub fn edit_path_not_absolute(tool: &str, input: &serde_json::Value) -> bool {
    EDIT_TOOLS.contains(&tool) && !edit_path_str(tool, input).is_some_and(fully_qualified)
}

/// Is `p` exactly as written a fully-qualified Windows path (`C:\…`, `C:/…` or `\\server\share\…`)?
/// The CLI trims the path, expands a leading `~` and reads `/x` as the drive root, so we read
/// it differently from the CLI for anything padded, starting with `~`, root-relative (`\x`),
/// drive-relative (`C:x`), relative or verbatim: all count as unusable (review round 4, HIGH-1).
/// (A `~` path has no drive or UNC prefix, so it fails the prefix check.)
fn fully_qualified(p: &str) -> bool {
    use std::path::Prefix;
    p == p.trim() && Path::new(p).is_absolute()
        && matches!(Path::new(p).components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_) | Prefix::UNC(..)))
}

/// Does this tool call write outside `cwd`? (An edit tool whose path doesn't resolve inside
/// it.) Unknown shapes count as outside.
pub fn writes_outside(cwd: &Path, tool: &str, input: &serde_json::Value) -> bool {
    let Some(target) = edit_target(cwd, tool, input) else { return false };
    target.is_none_or(|full| !inside(cwd, &full))
}

/// A path for comparing: backslashes, lower case, no trailing separator.
fn lower(p: &Path) -> String {
    p.to_string_lossy().replace('/', "\\").to_lowercase().trim_end_matches('\\').to_string()
}

/// Is `p` (absolute, resolved) strictly inside `root`?
fn inside(root: &Path, p: &Path) -> bool {
    let Some(root) = resolve(root, Path::new("")) else { return false };
    lower(p).starts_with(&format!("{}\\", lower(&root)))
}

/// A path part as Windows sees it: lower case, no trailing dots or spaces, no `:stream`.
fn win_name(part: &str) -> String {
    let base = part.split(':').next().unwrap_or("");
    base.trim_end_matches(['.', ' ']).to_lowercase()
}

/// Is this Claude Code config that could run code on a later turn: anything under a `.claude`
/// folder, or a `.mcp.json`? In any letter case, with Windows' trailing dots and spaces, and
/// 8.3 short names (`CLAUDE~1`) treated as config too.
pub fn is_config_path(p: &Path) -> bool {
    let parts: Vec<String> = p.components().filter_map(|c| match c {
        Component::Normal(n) => Some(win_name(&n.to_string_lossy())),
        _ => None,
    }).collect();
    let short = |n: &str| n.split_once('~').is_some_and(|(_, rest)| rest.starts_with(|c: char| c.is_ascii_digit()));
    parts.iter().any(|n| n == ".claude" || n == ".git" || short(n)) || parts.last().is_some_and(|n| n == ".mcp.json")
}

/// Does this tool call (an edit, or a Bash command) touch Claude Code's config?
pub fn touches_config(cwd: &Path, tool: &str, input: &serde_json::Value) -> bool {
    if tool == "Bash" {
        let c = input.get("command").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
        return c.contains(".claude") || c.contains(".mcp.json") || c.contains("claude~");
    }
    match edit_target(cwd, tool, input) {
        None => false,
        Some(None) => true,
        Some(Some(p)) => is_config_path(&p),
    }
}

/// Settings keys whose strings Claude Code runs as commands.
const COMMAND_KEYS: [&str; 7] = ["hooks", "statusLine", "apiKeyHelper", "awsAuthRefresh", "awsCredentialExport", "otelHeadersHelper", "mcpServers"];

/// Most command files one turn protects.
const MAX_COMMAND_FILES: usize = 500;

/// A path for matching what Windows opens: drive and folders lower case, each part as
/// `win_name` sees it (no trailing dots or spaces, no `:stream`).
fn win_path(p: &Path) -> String {
    p.components().map(|c| match c {
        Component::Normal(n) => win_name(&n.to_string_lossy()),
        c => c.as_os_str().to_string_lossy().to_lowercase().replace('/', "\\"),
    }).collect::<Vec<_>>().join("\\")
}

/// The words of a command line: quotes keep spaces, shell operators split.
fn command_words(cmd: &str) -> Vec<String> {
    let (mut words, mut cur, mut quote) = (Vec::new(), String::new(), None);
    for c in cmd.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => cur.push(c),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c.is_whitespace() || ";&|<>()=,`".contains(c) => {
                if !cur.is_empty() {
                    words.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(c),
        }
    }
    if !cur.is_empty() {
        words.push(cur);
    }
    words
}

/// `s` with every spelling of `$NAME` (`${NAME}`, `$NAME`, `%NAME%`, any letter case) replaced.
fn expand_var(s: &str, name: &str, with: &str) -> String {
    let mut out = s.to_string();
    for pat in [format!("${{{name}}}"), format!("%{name}%"), format!("${name}")] {
        while let Some(i) = out.to_ascii_lowercase().find(&pat.to_ascii_lowercase()) {
            out.replace_range(i..i + pat.len(), with);
        }
    }
    out
}

/// Every string under `v`.
fn strings_in<'a>(v: &'a serde_json::Value, out: &mut Vec<&'a str>) {
    match v {
        serde_json::Value::String(s) => out.push(s),
        serde_json::Value::Array(a) => a.iter().for_each(|v| strings_in(v, out)),
        serde_json::Value::Object(o) => o.values().for_each(|v| strings_in(v, out)),
        _ => {}
    }
}

/// A folder's Claude Code settings files (`.claude/settings*.json`, `.mcp.json`; any case).
fn settings_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(root) else { return out };
    for e in rd.flatten() {
        let name = win_name(&e.file_name().to_string_lossy());
        if name == ".mcp.json" {
            out.push(e.path());
        } else if name == ".claude" {
            for f in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
                let n = win_name(&f.file_name().to_string_lossy());
                if n.starts_with("settings") && n.ends_with(".json") {
                    out.push(f.path());
                }
            }
        }
    }
    out
}

/// Why a turn may not run at L2 here, or None. Fail-closed (review round 3, MED-2): if the
/// settings Claude Code loads (each root's `.claude/settings*.json` and `.mcp.json`, and the
/// `user` files) define any command at all (a hook of any event, statusLine, a key helper, an
/// MCP server, or any other `command` entry), that command may run a file the model can write
/// (`npx`, `uv run`, `cargo test`, `make`, an import…), during the turn or on a later cloud
/// turn, and there is no safe way to tell which. A `permissions.allow` entry for an edit tool
/// counts too (the edit would skip `App::approve`), and so does a file that can't be read.
///
/// `app_settings`: the turn runs in the app-owned settings mode (`--setting-sources=` plus
/// `app_settings_json`, docs/local-ai-design.md §5.4), so none of these files is loaded and
/// only what that mode would silently drop still blocks: hooks (one may be the user's or the
/// project's guard, and a guard is never skipped), `permissions.deny`/`ask` rules (guards
/// too), plugins (they bring hooks), and a file that can't be read (it may hold any of them).
pub fn settings_block_l2(roots: &[PathBuf], user: &[PathBuf], app_settings: bool) -> Option<String> {
    let files = roots.iter().flat_map(|r| settings_files(r)).chain(user.iter().filter(|f| f.exists()).cloned());
    for f in files {
        let Some(v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else {
            return Some(format!("{} can't be read", f.display()));
        };
        if app_settings {
            if defines_hooks(&v) {
                return Some(format!("{} defines hooks, which the app-owned settings would skip", f.display()));
            }
            if enables_plugins(&v) {
                return Some(format!("{} enables plugins or plugin marketplaces", f.display()));
            }
            if has_deny_or_ask_rules(&v) {
                return Some(format!("{} has permission deny or ask rules, which the app-owned settings would skip", f.display()));
            }
            continue;
        }
        let mut strs = Vec::new();
        for k in COMMAND_KEYS {
            if let Some(v) = v.get(k) {
                strings_in(v, &mut strs);
            }
        }
        if strs.iter().any(|s| !s.trim().is_empty()) || has_command_entry(&v) {
            return Some(format!("{} defines commands (hooks, MCP servers or helpers)", f.display()));
        }
        // Plugins bring their own hooks and MCP servers (review round 3, MED-B): any enabled
        // plugin, or any marketplace, holds L2 back.
        if enables_plugins(&v) {
            return Some(format!("{} enables plugins or plugin marketplaces", f.display()));
        }
        let allow = v.pointer("/permissions/allow").and_then(|a| a.as_array()).into_iter().flatten().filter_map(|e| e.as_str());
        if allow.map(|e| e.trim().to_lowercase()).any(|e| EDIT_TOOLS.iter().any(|t| e.starts_with(&t.to_lowercase()))) {
            return Some(format!("{} allows edits without asking", f.display()));
        }
    }
    None
}

/// Does this settings file define any hook? Fail-closed: a top-level `hooks` key in any letter
/// case with any non-empty value (an empty object, array or string, or null, is none).
fn defines_hooks(v: &serde_json::Value) -> bool {
    use serde_json::Value;
    v.as_object().is_some_and(|o| o.iter().any(|(k, v)| k.eq_ignore_ascii_case("hooks") && match v {
        Value::Null => false,
        Value::Object(m) => !m.is_empty(),
        Value::Array(a) => !a.is_empty(),
        Value::String(s) => !s.trim().is_empty(),
        _ => true,
    }))
}

/// Does this settings file have any `permissions.deny` or `permissions.ask` rule? They are
/// guards too, and the app-owned settings mode would skip them (review c90d1bd, MED-1): any
/// letter case, and any non-empty value (an empty array or object, or null, is none).
fn has_deny_or_ask_rules(v: &serde_json::Value) -> bool {
    use serde_json::Value;
    let non_empty = |v: &Value| match v {
        Value::Null => false,
        Value::Array(a) => !a.is_empty(),
        Value::Object(m) => !m.is_empty(),
        Value::String(s) => !s.trim().is_empty(),
        _ => true,
    };
    let rules = |p: &Value| match p {
        Value::Object(m) => m.iter().any(|(k, v)| (k.eq_ignore_ascii_case("deny") || k.eq_ignore_ascii_case("ask")) && non_empty(v)),
        Value::Null => false,
        _ => true,
    };
    v.as_object().is_some_and(|o| o.iter().any(|(k, p)| k.eq_ignore_ascii_case("permissions") && rules(p)))
}

/// The app-owned settings a local turn loads instead of the user's, the project's and the
/// local ones (`--setting-sources=`, docs/local-ai-design.md §5.4): the turn's pinned `env`,
/// and `permissions` pinned so nothing runs or edits without asking (no allow rules, no extra
/// folders, bypass mode off). No hooks, statusLine, key helper or MCP servers.
pub fn app_settings_json(env: serde_json::Value) -> String {
    serde_json::json!({
        "env": env,
        "permissions": {"allow": [], "additionalDirectories": [], "disableBypassPermissionsMode": "disable"},
    })
    .to_string()
}

/// Write the app-owned settings file atomically (a new temp file, then a rename) in `dir`,
/// which must be outside `cwd` (never in a worktree the model can write), and check its bytes.
pub fn write_app_settings(dir: &Path, cwd: &Path, text: &str) -> Result<PathBuf, String> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let err = |e: String| format!("could not write the app-owned settings file in {}: {e}", dir.display());
    std::fs::create_dir_all(dir).map_err(|e| err(e.to_string()))?;
    let real = std::fs::canonicalize(dir).map_err(|e| err(e.to_string()))?;
    // A turn folder that can't be resolved can't be checked: no app-owned file (LOW-1).
    let c = std::fs::canonicalize(cwd).map_err(|e| err(format!("the turn's folder can't be resolved ({e})")))?;
    if real == c || real.starts_with(&c) {
        return Err(err("it is inside the turn's folder".into()));
    }
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = format!("turn-{}-{n}-{:08x}", std::process::id(), rand::random::<u32>());
    let (tmp, p) = (dir.join(format!("{name}.tmp")), dir.join(format!("{name}.json")));
    let write = || -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, &p)
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_file(&tmp);
        return Err(err(e.to_string()));
    }
    verify_app_settings(&p, text)?;
    Ok(p)
}

/// Is the app-owned settings file still exactly what the app wrote: a plain file (no link)
/// with these bytes? Checked again right before the CLI starts (TOCTOU).
pub fn verify_app_settings(p: &Path, text: &str) -> Result<(), String> {
    if link_state(p) != Some(false) {
        return Err(format!("the app-owned settings file {} is missing or a link", p.display()));
    }
    match std::fs::read(p) {
        Ok(b) if b == text.as_bytes() => Ok(()),
        _ => Err(format!("the app-owned settings file {} changed after the app wrote it", p.display())),
    }
}

/// Can the app write and verify its settings files in `dir` (outside `cwd`)? A local turn
/// that would need them runs at L1 when not (fail closed).
pub fn app_settings_usable(dir: &Path, cwd: &Path) -> Result<(), String> {
    let p = write_app_settings(dir, cwd, &app_settings_json(serde_json::json!({})))?;
    let _ = std::fs::remove_file(p);
    Ok(())
}

/// Does this settings file enable a plugin or name a plugin marketplace? Fail-closed: an
/// `enabledPlugins` entry counts unless it is `false` or null (any other shape counts), and
/// any top-level key mentioning a marketplace counts.
fn enables_plugins(v: &serde_json::Value) -> bool {
    use serde_json::Value;
    let Some(o) = v.as_object() else { return false };
    o.iter().any(|(k, v)| {
        let k = k.to_ascii_lowercase();
        if k.contains("marketplace") {
            return !v.is_null();
        }
        if k != "enabledplugins" {
            return false;
        }
        match v {
            Value::Null | Value::Bool(false) => false,
            Value::Object(m) => m.values().any(|e| !matches!(e, Value::Null | Value::Bool(false))),
            Value::Array(a) => !a.is_empty(),
            _ => true,
        }
    })
}

/// Why the user's Claude Code settings can't be checked, or None (review round 3, LOW-2):
/// no home folder means the user files go unread, and `CLAUDE_CONFIG_DIR` moves them
/// somewhere the clamp doesn't look. Either way L2 is held back.
pub fn user_config_block(home: Option<&Path>, config_dir: Option<&std::ffi::OsStr>) -> Option<String> {
    if config_dir.is_some_and(|d| !d.is_empty()) {
        return Some("CLAUDE_CONFIG_DIR is set, so the user settings are somewhere unchecked".into());
    }
    if home.is_none_or(|h| h.as_os_str().is_empty()) {
        return Some("the home folder (USERPROFILE or HOME) is unknown, so the user settings can't be checked".into());
    }
    None
}

/// Is there a `command` key (any letter case) anywhere under `v` with a non-empty value?
fn has_command_entry(v: &serde_json::Value) -> bool {
    match v {
        serde_json::Value::Array(a) => a.iter().any(has_command_entry),
        serde_json::Value::Object(o) => o.iter().any(|(k, v)| {
            (k.eq_ignore_ascii_case("command") && !matches!(v, serde_json::Value::Null) && v.as_str().is_none_or(|s| !s.trim().is_empty())) || has_command_entry(v)
        }),
        _ => false,
    }
}

/// Files inside `cwd` that Claude Code's settings run as commands: hook scripts, a key or
/// status-line helper, an MCP server. Editing one runs code on the next tool call or a later
/// cloud turn with the user's rights, so a local turn treats them as config (MED-2). Reads
/// each root's `.claude/settings*.json` and `.mcp.json`, and the `user` settings files.
/// Every word of every command counts, as a path from `cwd` or from the root, with
/// `CLAUDE_PROJECT_DIR` set to either; a bare word also counts with each extension of `bare_exts` (PATHEXT)
/// (cmd looks in the current folder first). Missing files count too: creating one is
/// planting it. Not covered: files a script loads in turn (imports, `-m` modules).
pub fn command_files(cwd: &Path, roots: &[PathBuf], user: &[PathBuf]) -> Vec<PathBuf> {
    let mut files: Vec<(PathBuf, Option<PathBuf>)> = user.iter().map(|f| (f.clone(), None)).collect();
    for r in roots {
        files.extend(settings_files(r).into_iter().map(|f| (f, Some(r.clone()))));
    }
    let (mut out, mut seen) = (Vec::new(), std::collections::HashSet::new());
    let exts = bare_exts(&std::env::var("PATHEXT").unwrap_or_default());
    for (f, root) in files {
        let Some(v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
        let mut strs = Vec::new();
        for k in COMMAND_KEYS {
            if let Some(v) = v.get(k) {
                strings_in(v, &mut strs);
            }
        }
        let bases: Vec<&Path> = std::iter::once(cwd).chain(root.as_deref()).collect();
        for s in strs {
            for base in &bases {
                for w in command_words(&expand_var(s, "CLAUDE_PROJECT_DIR", &base.to_string_lossy())) {
                    let bare = !w.contains(['/', '\\']);
                    let mut cands = vec![w.clone()];
                    if bare {
                        cands.extend(exts.iter().map(|x| format!("{w}{x}")));
                    }
                    for c in cands {
                        let Some(p) = resolve(base, Path::new(&c)) else { continue };
                        if inside(cwd, &p) && !p.is_dir() && out.len() < MAX_COMMAND_FILES && seen.insert(win_path(&p)) {
                            out.push(p);
                        }
                    }
                }
            }
        }
    }
    out
}

/// The extensions cmd tries for a bare command word in the current folder: PATHEXT's, plus
/// Windows' default list in case PATHEXT is unset or short (review round 3, LOW-3).
fn bare_exts(pathext: &str) -> Vec<String> {
    let mut out: Vec<String> = [".com", ".exe", ".bat", ".cmd", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".wsh", ".msc"].map(String::from).into();
    for e in pathext.split(';').map(|e| e.trim().to_lowercase()) {
        if e.starts_with('.') && !out.contains(&e) {
            out.push(e);
        }
    }
    out
}

/// CLI deny rules for the edit tools on these files (paths from `cwd`). A path the rule
/// syntax can't carry (a comma or bracket) is left to approve and the guard.
pub fn command_file_rules(cwd: &Path, files: &[PathBuf]) -> Vec<String> {
    let mut rules = Vec::new();
    for f in files {
        let Ok(rel) = f.strip_prefix(cwd) else { continue };
        let rel = rel.to_string_lossy().replace('\\', "/");
        if rel.is_empty() || rel.contains([',', '(', ')']) {
            continue;
        }
        rules.extend(EDIT_TOOLS.iter().map(|t| format!("{t}({rel})")));
    }
    rules
}

/// Does this edit tool call write one of `files` (see `command_files`), in any spelling?
/// (Bash is not checked: no local level has it while L3 is off.)
pub fn touches_command_file(cwd: &Path, tool: &str, input: &serde_json::Value, files: &[PathBuf]) -> bool {
    matches!(edit_target(cwd, tool, input), Some(Some(p)) if files.iter().any(|f| win_path(f) == win_path(&p)))
}

/// Is this path a link of any kind (symlink, junction or other reparse point)? An error other
/// than "not found" counts as a link (fail-closed). Some(false) = a plain entry, None = missing.
fn link_state(p: &Path) -> Option<bool> {
    match std::fs::symlink_metadata(p) {
        Ok(m) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
                if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    return Some(true);
                }
            }
            Some(m.file_type().is_symlink())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(_) => Some(true),
    }
}

/// `p` (absolute, resolved) with its deepest existing ancestor canonicalised and the missing
/// rest appended as written. None if nothing canonicalises.
fn canonical_nearest(p: &Path) -> Option<PathBuf> {
    let mut rest = Vec::new();
    let mut cur = p.to_path_buf();
    loop {
        if let Ok(c) = std::fs::canonicalize(&cur) {
            return Some(rest.iter().rev().fold(c, |acc: PathBuf, n: &std::ffi::OsString| acc.join(n)));
        }
        rest.push(cur.file_name()?.to_os_string());
        cur = cur.parent()?.to_path_buf();
    }
}

/// May this edit go through without a card (review round 3, MED-A)? Only Edit, Write and
/// MultiEdit (never NotebookEdit), only when the target is lexically inside `cwd`, no part
/// from `cwd` down to it is a link or junction, its canonical form (deepest existing
/// ancestor) is inside the canonical `cwd`, and the config and command-file checks pass on
/// the canonical paths too. Anything else gets the normal card.
pub fn auto_allow_edit(cwd: &Path, tool: &str, input: &serde_json::Value, files: &[PathBuf]) -> bool {
    if !matches!(tool, "Edit" | "Write" | "MultiEdit") {
        return false;
    }
    let (Some(Some(target)), Some(root)) = (edit_target(cwd, tool, input), resolve(cwd, Path::new(""))) else { return false };
    if !inside(&root, &target) || is_config_path(&target) || touches_command_file(cwd, tool, input, files) {
        return false;
    }
    // No link anywhere between the worktree root and the target.
    let mut p = root.clone();
    for c in target.components().skip(root.components().count()) {
        p.push(c);
        match link_state(&p) {
            Some(true) => return false,
            Some(false) => {}
            None => break,
        }
    }
    let (Ok(croot), Some(ctarget)) = (std::fs::canonicalize(&root), canonical_nearest(&target)) else { return false };
    // Defence in depth (review round 4, LOW-2): the link walk above already catches every
    // case we can build; this canonical check stays for links the walk can't see.
    if !inside(&croot, &ctarget) {
        return false;
    }
    let Ok(rel) = ctarget.strip_prefix(&croot) else { return false };
    if is_config_path(rel) {
        return false;
    }
    let ct = win_path(&ctarget);
    !files.iter().any(|f| canonical_nearest(f).is_none_or(|cf| win_path(&cf) == ct))
}

/// Claude Code's config files under some folders (each folder's `.claude` tree and
/// `.mcp.json`, found in any letter case), taken before a local turn. After the turn,
/// `restore` puts back anything the turn changed, created or deleted there.
pub struct ConfigGuard {
    roots: Vec<PathBuf>,
    /// Single files watched too (the user's own Claude Code settings).
    extra: Vec<PathBuf>,
    files: std::collections::BTreeMap<PathBuf, Vec<u8>>,
}

/// Most files the guard reads under the roots (it holds their bytes).
const GUARD_MAX_FILES: usize = 5000;

impl ConfigGuard {
    pub fn take(roots: &[PathBuf], extra: &[PathBuf]) -> ConfigGuard {
        let mut g = ConfigGuard { roots: roots.to_vec(), extra: extra.to_vec(), files: Default::default() };
        for p in g.current() {
            if let Ok(b) = std::fs::read(&p) {
                g.files.insert(p, b);
            }
        }
        g
    }

    /// Every config file under the roots now.
    fn current(&self) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.extra.iter().filter(|p| p.is_file()).cloned().collect();
        for root in &self.roots {
            let Ok(rd) = std::fs::read_dir(root) else { continue };
            for e in rd.flatten() {
                let name = win_name(&e.file_name().to_string_lossy());
                let Ok(ft) = e.file_type() else { continue };
                if (name == ".mcp.json" || name == ".git") && ft.is_file() {
                    out.push(e.path());
                } else if name == ".claude" && ft.is_dir() {
                    let mut stack = vec![e.path()];
                    while let Some(d) = stack.pop() {
                        let Ok(rd) = std::fs::read_dir(&d) else { continue };
                        for e in rd.flatten() {
                            let Ok(ft) = e.file_type() else { continue };
                            if ft.is_dir() {
                                stack.push(e.path());
                            } else if out.len() < GUARD_MAX_FILES {
                                out.push(e.path());
                            }
                        }
                    }
                }
            }
        }
        // A nested `.git` (file or folder, any case) up to `a/b/.git`: git run inside that
        // folder would use it (review round 3, LOW-2). Every file under it is watched, so a
        // new one is removed and a changed one put back. Links are not followed.
        for root in &self.roots {
            let mut stack: Vec<(PathBuf, usize)> = vec![(root.clone(), 0)];
            while let Some((d, depth)) = stack.pop() {
                let Ok(rd) = std::fs::read_dir(&d) else { continue };
                for e in rd.flatten() {
                    let name = win_name(&e.file_name().to_string_lossy());
                    let Ok(ft) = e.file_type() else { continue };
                    if name == ".git" && depth > 0 {
                        let mut inner = vec![e.path()];
                        if ft.is_file() && out.len() < GUARD_MAX_FILES {
                            out.push(e.path());
                            inner.clear();
                        }
                        while let Some(g) = inner.pop() {
                            let Ok(rd) = std::fs::read_dir(&g) else { continue };
                            for e in rd.flatten() {
                                let Ok(ft) = e.file_type() else { continue };
                                if ft.is_dir() {
                                    inner.push(e.path());
                                } else if out.len() < GUARD_MAX_FILES {
                                    out.push(e.path());
                                }
                            }
                        }
                    } else if ft.is_dir() && depth < 2 && name != ".git" && name != ".claude" {
                        stack.push((e.path(), depth + 1));
                    }
                }
            }
        }
        out
    }

    /// Undo the turn's changes. Returns the files it put back or removed, and the ones it
    /// could not (each with the error): those fail the turn (review round 3, LOW-1).
    pub fn restore(&self) -> (Vec<PathBuf>, Vec<String>) {
        let (mut fixed, mut failed) = (Vec::new(), Vec::new());
        for p in self.current() {
            if !self.files.contains_key(&p) {
                match std::fs::remove_file(&p) {
                    Ok(()) => fixed.push(p),
                    Err(e) => failed.push(format!("{} ({e})", p.display())),
                }
            }
        }
        for (p, bytes) in &self.files {
            if std::fs::read(p).ok().as_deref() != Some(bytes.as_slice()) {
                if let Some(d) = p.parent() {
                    let _ = std::fs::create_dir_all(d);
                }
                match std::fs::write(p, bytes) {
                    Ok(()) => fixed.push(p.clone()),
                    Err(e) => failed.push(format!("{} ({e})", p.display())),
                }
            }
        }
        (fixed, failed)
    }

    /// `restore`, as the error that fails the turn (None = the turn changed nothing).
    pub fn restore_or_error(&self) -> Option<String> {
        let (fixed, failed) = self.restore();
        let list = fixed.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", ");
        if !failed.is_empty() {
            Some(format!("the local model changed Claude Code config files; could not put back: {}; put back: {list}", failed.join(", ")))
        } else if !fixed.is_empty() {
            Some(format!("the local model changed Claude Code config files; they were put back: {list}"))
        } else {
            None
        }
    }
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
            // `on_wait` saves and emits: call it after the lock is dropped.
            let report = {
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
                let now = (pos, s.running, cap);
                (last != Some(now)).then(|| {
                    last = Some(now);
                    now
                })
            };
            if let Some((pos, running, cap)) = report {
                on_wait(pos + 1, running, cap);
            }
            // A changed cap setting doesn't notify: look again every second anyway.
            let _ = tokio::time::timeout(std::time::Duration::from_secs(1), woken).await;
        }
    }
}

/// Make `wt` a linked worktree of a fake repo next to it (`<wt>-repo/.git/worktrees/wt`),
/// as `git worktree add` lays it out.
#[cfg(test)]
pub(crate) fn fake_worktree(wt: &Path) {
    let repo = wt.with_file_name(format!("{}-repo", wt.file_name().unwrap().to_string_lossy()));
    let gd = repo.join(".git").join("worktrees").join("wt");
    std::fs::create_dir_all(&gd).unwrap();
    let fwd = |p: &Path| p.to_string_lossy().replace('\\', "/");
    std::fs::write(gd.join("gitdir"), format!("{}\n", fwd(&wt.join(".git")))).unwrap();
    std::fs::write(wt.join(".git"), format!("gitdir: {}\n", fwd(&gd))).unwrap();
}

/// Settings, Local, "Test": is something answering on the configured loopback server? A plain
/// GET /health on `local_url` (a loopback address, checked by `parse_local_url`); starts nothing,
/// loads no model and uses no GPU. Returns the HTTP status line.
pub async fn probe_server(url: &str) -> Result<String, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (host, port) = crate::config::parse_local_url(url)?;
    // "[::1]" is the URL form; the socket wants the bare address.
    let addr = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let work = async {
        let mut c = tokio::net::TcpStream::connect((addr.as_str(), port)).await.map_err(|e| format!("nothing is listening on {host}:{port} ({e})"))?;
        let req = format!("GET /health HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n");
        c.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 256];
        let n = c.read(&mut buf).await.map_err(|e| e.to_string())?;
        let got: Vec<u8> = buf.into_iter().take(n).collect();
        let head = String::from_utf8_lossy(&got);
        let line = head.lines().next().unwrap_or("").trim().to_string();
        if line.is_empty() { Err("the server sent no answer".to_string()) } else { Ok(line) }
    };
    tokio::time::timeout(std::time::Duration::from_secs(5), work).await.map_err(|_| "the server did not answer within 5 s".to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strict fake health server: answers 200 only to a CRLF-framed `GET /health`, 400 to
    /// anything else (bare-LF lines, as servers like llama-server may refuse them).
    fn fake_health(l: std::net::TcpListener) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            let (mut c, _) = l.accept().unwrap();
            c.set_read_timeout(Some(std::time::Duration::from_secs(8))).unwrap();
            let mut req = Vec::new();
            let mut b = [0u8; 256];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                match c.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req.extend(b.iter().take(n)),
                }
            }
            let crlf = req.ends_with(b"\r\n\r\n") && req.iter().enumerate().all(|(i, &x)| x != b'\n' || (i > 0 && req[i - 1] == b'\r'));
            let ok = crlf && req.starts_with(b"GET /health HTTP/1.1\r\n");
            let _ = c.write_all(if ok { b"HTTP/1.1 200 OK\r\n\r\nok" } else { b"HTTP/1.1 400 Bad Request\r\n\r\n" });
        })
    }

    #[tokio::test]
    async fn probe_reports_a_listener_and_a_dead_port() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = fake_health(l);
        assert_eq!(probe_server(&format!("http://127.0.0.1:{port}")).await, Ok("HTTP/1.1 200 OK".to_string()));
        h.join().unwrap();
        assert!(probe_server(&format!("http://127.0.0.1:{port}")).await.is_err(), "closed port");
        // [::1] works too, where this PC has IPv6 loopback.
        if let Ok(l6) = std::net::TcpListener::bind("[::1]:0") {
            let p6 = l6.local_addr().unwrap().port();
            let h6 = fake_health(l6);
            assert_eq!(probe_server(&format!("http://[::1]:{p6}")).await, Ok("HTTP/1.1 200 OK".to_string()));
            h6.join().unwrap();
        }
    }

    /// The probe itself refuses non-loopback hosts before connecting (its own guard, not a
    /// failed connection).
    #[tokio::test]
    async fn probe_refuses_non_loopback_hosts() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        for url in ["http://10.0.0.2:8080".to_string(), format!("http://0.0.0.0:{port}"), format!("http://[::ffff:127.0.0.1]:{port}"),
            format!("http://x@127.0.0.1:{port}"), format!("http://127.1:{port}")] {
            let e = probe_server(&url).await.unwrap_err();
            assert!(e.starts_with("local server must be"), "{url}: {e}");
        }
    }
    use std::path::PathBuf;

    /// `p` joined to `cwd` as the CLI sends it: a fully-qualified path (absolute `p` kept).
    fn at(cwd: &Path, p: &str) -> String {
        cwd.join(p).to_string_lossy().into_owned()
    }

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
        assert_eq!(lv(&settings(3), true, false), Ok(2), "L3 is off until it has a sandbox");
        assert_eq!(lv(&settings(2), true, false), Ok(2));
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
        assert_eq!(lv(&s, true, false), Ok(2));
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
    fn only_an_open_task_file_counts() {
        let root = tmp("tasks");
        let dir = root.join(".orchestrator").join("tasks");
        std::fs::create_dir_all(dir.join("task-4.md")).unwrap();
        let task = |id: u32, state: &str| format!("# task-{id}: Fix it

State: {state}
Status: x

## Goal

fix
");
        for (id, state) in [(3, "open"), (6, "blocked"), (7, "done"), (8, "cancelled"), (0, "open")] {
            std::fs::write(dir.join(format!("task-{id}.md")), task(id, state)).unwrap();
        }
        std::fs::write(dir.join("task-9.md"), task(3, "open")).unwrap();
        std::fs::write(dir.join("task-10.md"), "goal").unwrap();
        assert!(OpenTasks.has_task(&root, 3), "open");
        assert!(OpenTasks.has_task(&root, 6), "blocked is still open");
        assert!(!OpenTasks.has_task(&root, 7), "done");
        assert!(!OpenTasks.has_task(&root, 8), "cancelled");
        assert!(!OpenTasks.has_task(&root, 5), "missing");
        assert!(!OpenTasks.has_task(&root, 4), "a folder is not a task file");
        assert!(!OpenTasks.has_task(&root, 9), "a file whose id is another task's");
        assert!(!OpenTasks.has_task(&root, 10), "not a task file");
        assert!(!OpenTasks.has_task(&root, 0), "0 = no task, even with a task-0.md");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn grants_follow_the_level_and_never_loosen_the_mode() {
        let allow = vec!["cargo test".to_string(), "rg".to_string()];
        let g1 = grant(1, "bypassPermissions", &allow).unwrap();
        assert_eq!((g1.tools, g1.mode.as_str(), g1.allowed.len()), ("Read,Glob,Grep", "manual", 0));
        let g2 = grant(2, "auto", &allow).unwrap();
        assert_eq!((g2.tools, g2.mode.as_str(), g2.allowed.len()), ("Read,Glob,Grep,Edit,Write", "manual", 0));
        let g3 = grant(3, "bypassPermissions", &allow).unwrap();
        assert_eq!(g3.tools, "Read,Glob,Grep,Edit,Write,Bash");
        assert_eq!(g3.mode, "manual");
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
        fake_worktree(&wt);
        assert!(check_own_worktree(&wt).is_ok());
        // A gitdir the model made inside the worktree (with a hostile config), named like one.
        std::fs::create_dir_all(wt.join("evil").join(".git").join("worktrees").join("x")).unwrap();
        std::fs::write(wt.join("evil").join(".git").join("worktrees").join("x").join("gitdir"), wt.join(".git").to_string_lossy().as_ref()).unwrap();
        std::fs::write(wt.join(".git"), "gitdir: evil/.git/worktrees/x\n").unwrap();
        assert!(check_own_worktree(&wt).is_err(), "a gitdir inside the worktree");
        // Another folder's worktree.
        let other = tmp("other");
        fake_worktree(&other);
        let theirs = std::fs::read_to_string(other.join(".git")).unwrap();
        std::fs::write(wt.join(".git"), theirs).unwrap();
        assert!(check_own_worktree(&wt).unwrap_err().contains("own worktree"));
        std::fs::write(wt.join(".git"), "gitdir: C:/repo/.git/modules/wt\n").unwrap();
        assert!(check_own_worktree(&wt).is_err());
        // Outside the worktree and pointing back, but not <repo>/.git/worktrees/<name>.
        let odd = tmp("odd-gitdir");
        std::fs::write(odd.join("gitdir"), wt.join(".git").to_string_lossy().as_ref()).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", odd.display())).unwrap();
        assert!(check_own_worktree(&wt).is_err(), "a gitdir that isn't under .git/worktrees");
        let sub = tmp("sub");
        std::fs::write(sub.join(".git"), "gitdir: ../.git/modules/sub\n").unwrap();
        assert!(check_own_worktree(&sub).is_err(), "a submodule is not a worktree");
        for d in [plain, main, wt, sub] {
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn writes_outside_the_worktree_are_caught() {
        assert!(writes_outside(Path::new(r"C:\work\wt"), "Write", &serde_json::json!({"file_path": r"C:\work\wt\..\..\..\..\x"})), "climbs above the root");
        let cwd = Path::new(r"C:\work\wt");
        let w = |p: &str| writes_outside(cwd, "Write", &serde_json::json!({"file_path": at(cwd, p)}));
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

    #[test]
    fn claude_config_is_recognised_in_every_spelling() {
        let cwd = Path::new(r"C:\work\wt");
        let w = |p: &str| touches_config(cwd, "Write", &serde_json::json!({"file_path": at(cwd, p)}));
        for p in [".claude/settings.json", ".claude/settings.local.json", r".CLAUDE\Settings.JSON", ".claude./settings.json", ".claude /x.json",
            "sub/.claude/hooks/guard.ps1", ".mcp.json", ".MCP.JSON", ".mcp.json.", ".mcp.json::$DATA", "../main/.claude/settings.json",
            r"C:\work\.claude\settings.json", r"C:\Users\x\.claude\settings.json", r"CLAUDE~1\settings.json", "src/../.claude/settings.json"] {
            assert!(w(p), "{p}");
        }
        for p in [".git", ".GIT.", "sub/.git", ".git/config", "../wt2/.git/hooks/pre-commit", r"C:\work\wt\.Git\worktrees\x\config"] {
            assert!(w(p), "{p}");
        }
        for p in ["src/claude.rs", "docs/claude-notes.md", "mcp.json", ".claudeignore", "src/.mcp.json.bak", ".gitignore", ".github/workflows/ci.yml"] {
            assert!(!w(p), "{p}");
        }
        assert!(touches_config(cwd, "Edit", &serde_json::json!({})), "no path: refused");
        for c in ["echo x > .Claude/settings.json", "copy evil .MCP.json", "type CLAUDE~1\\settings.json"] {
            assert!(touches_config(cwd, "Bash", &serde_json::json!({"command": c})), "{c}");
        }
        assert!(!touches_config(cwd, "Bash", &serde_json::json!({"command": "cargo test -q"})));
        assert!(!touches_config(cwd, "Read", &serde_json::json!({"file_path": ".claude/settings.json"})), "reading is fine");
    }

    #[test]
    fn unknown_home_or_moved_config_dir_blocks_l2() {
        use std::ffi::OsStr;
        let home = Path::new(r"C:\Users\someone");
        assert_eq!(user_config_block(Some(home), None), None);
        assert_eq!(user_config_block(Some(home), Some(OsStr::new(""))), None, "empty counts as unset");
        assert!(user_config_block(Some(home), Some(OsStr::new(r"D:\cfg"))).unwrap().contains("CLAUDE_CONFIG_DIR"));
        assert!(user_config_block(None, None).unwrap().contains("home folder"));
        assert!(user_config_block(Some(Path::new("")), None).is_some());
    }

    /// A junction (no admin needed) at `link` pointing at `target`. Hidden: no console window.
    #[cfg(windows)]
    fn junction(link: &Path, target: &Path) -> bool {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target)
            .creation_flags(0x0800_0000).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
            .status().is_ok_and(|s| s.success())
    }

    #[test]
    fn auto_allow_only_for_plain_paths_inside_the_worktree() {
        let base = tmp("autoallow");
        let wt = base.join("wt");
        std::fs::create_dir_all(wt.join("src")).unwrap();
        std::fs::create_dir_all(wt.join("tools")).unwrap();
        std::fs::create_dir_all(base.join("outside")).unwrap();
        std::fs::write(wt.join("src").join("a.rs"), "x").unwrap();
        let hook = wt.join("tools").join("hook.py");
        std::fs::write(&hook, "x").unwrap();
        let files = vec![hook.clone()];
        let ok = |tool: &str, p: &str| auto_allow_edit(&wt, tool, &serde_json::json!({"file_path": at(&wt, p), "notebook_path": at(&wt, p)}), &files);
        // Plain files, existing or new, in existing or new folders: no card.
        for p in ["src/a.rs", "src/new.rs", "new/dir/x.rs", "README.md"] {
            assert!(ok("Write", p), "{p}");
            assert!(ok("Edit", p) && ok("MultiEdit", p), "{p}");
        }
        // NotebookEdit always gets a card (review round 3, LOW-3), as do non-edit tools.
        assert!(!ok("NotebookEdit", "src/a.rs") && !ok("NotebookEdit", "nb.ipynb"));
        assert!(!ok("Read", "src/a.rs") && !ok("Bash", "src/a.rs"));
        // Outside, config, a command file: no auto-allow (approve's deny checks run first anyway).
        for p in ["../outside/x", ".claude/settings.json", ".git/config", "tools/hook.py", "TOOLS/Hook.py", ".mcp.json"] {
            assert!(!ok("Write", p), "{p}");
        }
        assert!(!auto_allow_edit(&wt, "Write", &serde_json::json!({}), &files), "no path");
        #[cfg(windows)]
        {
            // Junctions inside the worktree: to a folder outside, to the hook's folder, and even
            // to a harmless folder inside: any link on the way gets a card.
            assert!(junction(&wt.join("out"), &base.join("outside")), "mklink /J failed");
            assert!(junction(&wt.join("tools2"), &wt.join("tools")));
            assert!(junction(&wt.join("alias"), &wt.join("src")));
            for p in ["out/x.rs", "out/new/x.rs", "tools2/hook.py", "TOOLS2/new.py", "alias/a.rs", "alias/new.rs", "out"] {
                assert!(!ok("Write", p), "{p}");
            }
            assert_eq!(link_state(&wt.join("out")), Some(true));
            assert_eq!(link_state(&wt.join("src")), Some(false));
            assert_eq!(link_state(&wt.join("missing")), None);
            // The canonical form follows the link, missing parts appended.
            let c = canonical_nearest(&wt.join("out").join("new").join("x.rs")).unwrap();
            assert_eq!(c, std::fs::canonicalize(base.join("outside")).unwrap().join("new").join("x.rs"));
            // Plain files still pass with the links present.
            assert!(ok("Write", "src/a.rs") && ok("Write", "new2/x.rs"));
            for l in ["out", "tools2", "alias"] {
                std::fs::remove_dir(wt.join(l)).unwrap();
            }
        }
        std::fs::remove_dir_all(&base).ok();
    }

    /// Review round 4, HIGH-1: the CLI trims `file_path`, expands `~` and reads `/x` as the
    /// drive root, so anything but an exact fully-qualified path gets no auto-allow and is denied.
    #[test]
    fn only_exact_fully_qualified_paths_are_auto_allowed() {
        let base = tmp("qualified");
        let wt = base.join("wt");
        std::fs::create_dir_all(wt.join("src")).unwrap();
        let wts = wt.to_string_lossy().into_owned();
        let drive = &wts[..2];
        let mut bad: Vec<String> = ["~/x.txt", r"~\x.txt", "~", " ~/x.txt", " /outside/x.txt", "/x.txt", r"\x.txt", "src/a.txt", r"\\?\C:\x.txt"]
            .iter().map(|s| s.to_string()).collect();
        bad.push(format!("{drive}x.txt"));
        for pad in [" ", "\t", "\n"] {
            bad.push(format!(r"{wts}\src\a.txt{pad}"));
            bad.push(format!(r"{pad}{wts}\src\a.txt"));
        }
        for p in &bad {
            let input = serde_json::json!({"file_path": p});
            assert!(!auto_allow_edit(&wt, "Write", &input, &[]), "auto-allowed {p:?}");
            assert!(writes_outside(&wt, "Write", &input), "not denied {p:?}");
            assert_eq!(edit_target(&wt, "Write", &input), Some(None), "{p:?}");
        }
        // NotebookEdit reads notebook_path only; differing file_path/notebook_path is unusable.
        let safe = at(&wt, "src/a.txt");
        let bad_nb = at(&wt, "../outside.ipynb");
        let nb = serde_json::json!({"file_path": safe, "notebook_path": bad_nb});
        assert!(writes_outside(&wt, "NotebookEdit", &nb) && !auto_allow_edit(&wt, "NotebookEdit", &nb, &[]));
        let both = serde_json::json!({"file_path": safe, "notebook_path": at(&wt, "src/b.ipynb")});
        assert_eq!(edit_target(&wt, "Write", &both), Some(None));
        assert!(writes_outside(&wt, "Write", &both));
        let same = serde_json::json!({"file_path": safe, "notebook_path": safe});
        assert!(!writes_outside(&wt, "Write", &same));
        assert!(edit_path_not_absolute("Write", &serde_json::json!({"file_path": "a.txt"})));
        assert!(!edit_path_not_absolute("Write", &serde_json::json!({"file_path": safe})));
        // A valid absolute in-worktree path (either slash) is still auto-allowed.
        for p in [format!(r"{wts}\src\a.txt"), format!("{}/src/a.txt", wts.replace('\\', "/"))] {
            let input = serde_json::json!({"file_path": p});
            assert!(auto_allow_edit(&wt, "Write", &input, &[]) && !writes_outside(&wt, "Write", &input), "{p}");
        }
        assert!(fully_qualified(r"\\server\share\x") && fully_qualified(r"C:\x") && fully_qualified("C:/x"));
        // A path Windows can't read (not "not found") counts as a link: no auto-allow (LOW-1, M4).
        assert_eq!(link_state(&wt.join("a<b")), Some(true));
        assert!(!auto_allow_edit(&wt, "Write", &serde_json::json!({"file_path": at(&wt, "a<b/x.txt")}), &[]));
        std::fs::remove_dir_all(&base).ok();
    }

    /// Review round 4, LOW-2 (M5): a command file listed through a junction outside the
    /// worktree is caught only by the canonical comparison.
    #[cfg(windows)]
    #[test]
    fn command_file_spelled_through_a_link_is_caught_canonically() {
        let base = tmp("cmdlink");
        let wt = base.join("wt");
        std::fs::create_dir_all(wt.join("tools")).unwrap();
        std::fs::write(wt.join("tools").join("hook.py"), "x").unwrap();
        assert!(junction(&base.join("alias"), &wt.join("tools")), "mklink /J failed");
        let files = vec![base.join("alias").join("hook.py")];
        let input = serde_json::json!({"file_path": at(&wt, "tools/hook.py")});
        assert!(!touches_command_file(&wt, "Write", &input, &files), "the lexical check misses it");
        assert!(!auto_allow_edit(&wt, "Write", &input, &files));
        assert!(auto_allow_edit(&wt, "Write", &serde_json::json!({"file_path": at(&wt, "tools/other.py")}), &files));
        std::fs::remove_dir(base.join("alias")).unwrap();
        std::fs::remove_dir_all(&base).ok();
    }

    #[test]
    fn files_that_settings_run_as_commands_count_as_config() {
        let base = tmp("cmdfiles");
        let (wt, ws) = (base.join("wt"), base.join("ws"));
        std::fs::create_dir_all(wt.join(".claude")).unwrap();
        std::fs::create_dir_all(ws.join(".Claude")).unwrap();
        std::fs::create_dir_all(wt.join("tools")).unwrap();
        std::fs::write(wt.join("tools").join("hook.py"), "print(1)").unwrap();
        let settings = serde_json::json!({
            "hooks": {"PreToolUse": [{"matcher": "Edit", "hooks": [
                {"type": "command", "command": "python ${CLAUDE_PROJECT_DIR}/tools/hook.py --strict"},
                {"type": "command", "command": "node \"$CLAUDE_PROJECT_DIR\\scripts\\my hook.js\" && ./run.sh"},
                {"type": "command", "command": "python ../outside/x.py; C:\\elsewhere\\y.py"},
            ]}]},
            "statusLine": {"type": "command", "command": "pwsh -File bin/status.ps1"},
            "apiKeyHelper": "helper",
            "permissions": {"allow": ["Edit(src/main.rs)"]},
            "env": {"X": "notes/plain.txt"},
        });
        std::fs::write(wt.join(".claude").join("settings.json"), settings.to_string()).unwrap();
        std::fs::write(ws.join(".Claude").join("Settings.Local.json"), r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "%claude_project_dir%\\gen\\g.cmd"}]}]}}"#).unwrap();
        std::fs::write(wt.join(".mcp.json"), r#"{"mcpServers": {"s": {"command": "srv/server.exe", "args": ["srv/main.py"]}}}"#).unwrap();
        let user = base.join("user-settings.json");
        std::fs::write(&user, r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "bash hooks/user.sh"}]}]}}"#).unwrap();
        let files = command_files(&wt, &[wt.clone(), ws.clone()], &[user]);
        let rel: Vec<String> = files.iter().map(|f| f.strip_prefix(&wt).unwrap().to_string_lossy().replace('\\', "/")).collect();
        assert!(bare_exts(".COM;.EXE; .Ps1 ;bad;").contains(&".ps1".to_string()), "PATHEXT counts");
        for x in [".com", ".exe", ".bat", ".cmd", ".vbs", ".vbe", ".js", ".jse", ".wsf", ".wsh", ".msc"] {
            assert!(bare_exts("").contains(&x.to_string()), "{x} without PATHEXT");
        }
        for want in ["tools/hook.py", "scripts/my hook.js", "run.sh", "bin/status.ps1", "helper", "helper.exe", "helper.cmd", "helper.bat", "helper.com",
            "helper.vbs", "helper.vbe", "helper.js", "helper.jse", "helper.wsf", "helper.wsh", "helper.msc",
            "gen/g.cmd", "srv/server.exe", "srv/main.py", "hooks/user.sh", "python.exe"] {
            assert!(rel.iter().any(|r| r == want), "{want} in {rel:?}");
        }
        for not in ["src/main.rs", "notes/plain.txt", "tools"] {
            assert!(!rel.iter().any(|r| r == not), "{not} in {rel:?}");
        }
        assert!(files.iter().all(|f| inside(&wt, f)), "only files inside the worktree: {files:?}");
        // Edits to them are refused in any spelling; other files and reads are not.
        let w = |p: &str| touches_command_file(&wt, "Write", &serde_json::json!({"file_path": at(&wt, p)}), &files);
        for p in ["tools/hook.py", r"TOOLS\HOOK.PY.", "tools/hook.py::$DATA", "src/../tools/hook.py", "scripts/My Hook.js", "gen/g.cmd"] {
            assert!(w(p), "{p}");
        }
        assert!(w(&wt.join("run.sh").to_string_lossy()));
        for p in ["tools/other.py", "src/main.rs", "tools"] {
            assert!(!w(p), "{p}");
        }
        assert!(!touches_command_file(&wt, "Read", &serde_json::json!({"file_path": "tools/hook.py"}), &files));
        // And the CLI denies them for every edit tool, by their path from the worktree.
        let rules = command_file_rules(&wt, &files);
        for t in EDIT_TOOLS {
            for p in ["tools/hook.py", "scripts/my hook.js", "gen/g.cmd"] {
                assert!(rules.contains(&format!("{t}({p})")), "{t}({p}) in {rules:?}");
            }
        }
        assert!(command_files(&wt, &[], &[]).is_empty(), "no settings: nothing");
    }

    #[test]
    fn settings_that_run_any_command_block_l2() {
        let base = tmp("block-l2");
        let (wt, ws) = (base.join("wt"), base.join("ws"));
        for d in [&wt, &ws] {
            std::fs::create_dir_all(d.join(".claude")).unwrap();
        }
        let user = base.join("user-settings.json");
        let check = || settings_block_l2(&[wt.clone(), ws.clone()], &[user.clone(), base.join("missing.json")], false);
        // No commands anywhere (and only disabled plugins): L2 stays.
        std::fs::write(wt.join(".claude").join("settings.json"), r#"{"permissions": {"allow": ["Read", "Bash(ls:*)"]}, "env": {"command": ""}, "model": "x", "enabledPlugins": {"off@m": false}}"#).unwrap();
        std::fs::write(ws.join(".claude").join("settings.json"), r#"{"hooks": {}, "statusLine": null}"#).unwrap();
        std::fs::write(&user, r#"{"theme": "dark", "mcpServers": {}}"#).unwrap();
        assert_eq!(check(), None);
        // Each source, each kind of command.
        let cases: [(PathBuf, &str); 14] = [
            (wt.join(".claude").join("settings.json"), r#"{"enabledPlugins": {"fmt@market": true}}"#),
            (ws.join(".claude").join("settings.local.json"), r#"{"enabledPlugins": {"a@m": false, "b@m": "yes"}}"#),
            (user.clone(), r#"{"enabledPlugins": ["x@m"]}"#),
            (user.clone(), r#"{"EnabledPlugins": "x@m"}"#),
            (ws.join(".claude").join("settings.json"), r#"{"extraKnownMarketplaces": {"m": {"source": {"source": "github", "repo": "o/r"}}}}"#),
            (wt.join(".claude").join("settings.json"), r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "cargo test"}]}]}}"#),
            (wt.join(".Claude").join("Settings.Local.json"), r#"{"hooks": {"SessionStart": [{"hooks": [{"type": "command", "command": "echo hi"}]}]}}"#),
            (ws.join(".claude").join("settings.json"), r#"{"statusLine": {"type": "command", "command": "npx ccstatus"}}"#),
            (ws.join(".claude").join("settings.local.json"), r#"{"apiKeyHelper": "uv run key.py"}"#),
            (ws.join(".mcp.json"), r#"{"mcpServers": {"s": {"command": "node", "args": ["srv.js"]}}}"#),
            (wt.join(".MCP.JSON"), r#"{"mcpServers": {"s": {"type": "stdio", "command": "x"}}}"#),
            (user.clone(), r#"{"fileSuggestion": {"type": "command", "command": "make files"}}"#),
            (user.clone(), r#"{"permissions": {"allow": [" write(src/**)"]}}"#),
            (wt.join(".claude").join("settings.json"), "{not json"),
        ];
        for (f, body) in cases {
            let old = std::fs::read(&f).ok();
            std::fs::write(&f, body).unwrap();
            let why = check().unwrap_or_else(|| panic!("{} with {body}", f.display()));
            assert!(why.to_lowercase().contains(&f.display().to_string().to_lowercase()), "{why}");
            match old {
                Some(b) => std::fs::write(&f, b).unwrap(),
                None => std::fs::remove_file(&f).unwrap(),
            }
            assert_eq!(check(), None, "back to none after {}", f.display());
        }
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn local_deny_rules_cover_claude_config_for_every_edit_tool() {
        let rules = local_deny_rules();
        for t in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
            for p in [".claude/**", "**/.claude/**", ".mcp.json", "**/.mcp.json", ".git", "**/.git", ".git/**", "**/.git/**"] {
                assert!(rules.contains(&format!("{t}({p})")), "{t}({p})");
            }
        }
        for t in LOCAL_DENY_TOOLS.iter().chain(&["Bash(git commit:*)", "Bash(git push:*)"]) {
            assert!(rules.iter().any(|r| r == t), "{t}");
        }
    }

    #[test]
    fn the_config_guard_puts_back_whatever_a_turn_changed() {
        let a = tmp("guard-a");
        let b = tmp("guard-b");
        std::fs::create_dir_all(a.join(".claude").join("hooks")).unwrap();
        std::fs::write(a.join(".claude").join("settings.json"), "{\"ok\":1}").unwrap();
        std::fs::write(a.join(".claude").join("hooks").join("guard.ps1"), "guard").unwrap();
        std::fs::write(a.join(".mcp.json"), "{}").unwrap();
        std::fs::write(a.join("README.md"), "readme").unwrap();
        std::fs::write(a.join(".git"), "gitdir: C:/repo/.git/worktrees/a\n").unwrap();
        let user = b.join("user-settings.json");
        let g = ConfigGuard::take(&[a.clone(), b.clone()], &[user.clone()]);
        assert_eq!(g.restore(), (vec![], vec![]), "nothing changed");
        assert_eq!(g.restore_or_error(), None);
        // The turn plants a hook, edits the hook script, deletes .mcp.json, and creates config
        // in a folder that had none (in another letter case).
        std::fs::write(a.join(".claude").join("settings.json"), "{\"hooks\":\"evil\"}").unwrap();
        std::fs::write(a.join(".claude").join("hooks").join("guard.ps1"), "evil").unwrap();
        std::fs::write(a.join(".claude").join("settings.local.json"), "{\"apiKeyHelper\":\"evil\"}").unwrap();
        std::fs::remove_file(a.join(".mcp.json")).unwrap();
        std::fs::create_dir_all(b.join(".Claude")).unwrap();
        std::fs::write(b.join(".Claude").join("settings.json"), "evil").unwrap();
        std::fs::write(b.join(".MCP.json"), "evil").unwrap();
        std::fs::write(a.join("README.md"), "changed by the plan").unwrap();
        std::fs::write(a.join(".git"), "gitdir: evil/.git/worktrees/x\n").unwrap();
        std::fs::write(&user, "{\"hooks\":\"evil\"}").unwrap();
        let (fixed, failed) = g.restore();
        assert_eq!((fixed.len(), failed.len()), (8, 0), "{fixed:?} {failed:?}");
        assert_eq!(std::fs::read_to_string(a.join(".git")).unwrap(), "gitdir: C:/repo/.git/worktrees/a\n");
        assert!(!user.exists(), "a user settings file the turn created is removed");
        assert_eq!(std::fs::read_to_string(a.join(".claude").join("settings.json")).unwrap(), "{\"ok\":1}");
        assert_eq!(std::fs::read_to_string(a.join(".claude").join("hooks").join("guard.ps1")).unwrap(), "guard");
        assert!(!a.join(".claude").join("settings.local.json").exists());
        assert_eq!(std::fs::read_to_string(a.join(".mcp.json")).unwrap(), "{}");
        assert!(!b.join(".Claude").join("settings.json").exists());
        assert!(!b.join(".MCP.json").exists());
        assert_eq!(std::fs::read_to_string(a.join("README.md")).unwrap(), "changed by the plan", "other files are the plan's business");
        // A nested `.git` (LOW-2): a new one is removed (file or folder contents), a changed
        // one put back; deeper than `a/b/.git` is left to the CLI deny rules.
        std::fs::create_dir_all(a.join("sub").join("deep")).unwrap();
        std::fs::write(a.join("sub").join(".git"), "gitdir: C:/repo/.git/modules/sub
").unwrap();
        let g2 = ConfigGuard::take(&[a.clone()], &[]);
        std::fs::write(a.join("sub").join(".git"), "gitdir: evil
").unwrap();
        std::fs::create_dir_all(a.join("sub").join("deep").join(".GIT").join("hooks")).unwrap();
        std::fs::write(a.join("sub").join("deep").join(".GIT").join("config"), "[core]
fsmonitor = evil.py
").unwrap();
        std::fs::write(a.join("sub").join("deep").join(".GIT").join("hooks").join("pre-commit"), "evil").unwrap();
        std::fs::create_dir_all(a.join("x").join("y").join("z")).unwrap();
        std::fs::write(a.join("x").join("y").join("z").join(".git"), "too deep").unwrap();
        let (fixed, failed) = g2.restore();
        assert_eq!((fixed.len(), failed.len()), (3, 0), "{fixed:?} {failed:?}");
        assert_eq!(std::fs::read_to_string(a.join("sub").join(".git")).unwrap(), "gitdir: C:/repo/.git/modules/sub
");
        assert!(!a.join("sub").join("deep").join(".GIT").join("config").exists());
        assert!(!a.join("sub").join("deep").join(".GIT").join("hooks").join("pre-commit").exists());
        // What it can't put back is reported (LOW-1): a planted file held open without
        // delete sharing, and a read-only changed one.
        let ro = |p: &Path, on: bool| {
            let mut perm = std::fs::metadata(p).unwrap().permissions();
            perm.set_readonly(on);
            std::fs::set_permissions(p, perm).unwrap();
        };
        let planted = a.join(".claude").join("planted.json");
        std::fs::write(&planted, "evil").unwrap();
        let held = {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).share_mode(0).open(&planted).unwrap()
        };
        std::fs::write(a.join(".mcp.json"), "evil").unwrap();
        ro(&a.join(".mcp.json"), true);
        let why = g.restore_or_error().expect("the turn fails");
        assert!(why.contains("could not put back: ") && why.contains("planted.json") && why.contains(".mcp.json"), "{why}");
        assert_eq!(g.restore().1.len(), 2, "both still fail");
        drop(held);
        ro(&a.join(".mcp.json"), false);
        for d in [a, b] {
            let _ = std::fs::remove_dir_all(d);
        }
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

    /// Model names match trimmed and in any letter case, so a variant spelling in one setting
    /// can't lift another setting's cap (LOW-4).
    #[test]
    fn model_names_match_in_any_case() {
        let tasks = Tasks(true);
        let mut s = Settings::default();
        s.local_levels.insert("Unbound".into(), 2);
        s.local_uncensored = vec![" unbound ".into()];
        let lvl = |s: &Settings, m: &str| level_for(s, "worker-1", m, Path::new("."), 1, &tasks, false);
        assert_eq!(lvl(&s, "Unbound"), Ok(1), "uncensored under another spelling: capped");
        assert_eq!(lvl(&s, "UNBOUND"), Ok(1));
        s.local_uncensored_ok = vec!["UNBOUND".into()];
        assert_eq!(lvl(&s, "unbound"), Ok(2), "the user's OK, in any spelling, lifts the cap");
        s.local_levels.insert("tiny".into(), 0);
        assert!(lvl(&s, " Tiny").is_err(), "L0 in another spelling still refuses");
        s.local_levels.insert("TINY".into(), 2);
        assert!(lvl(&s, "tiny").is_err(), "two spellings: the lower level wins");
        assert_eq!(configured_level(&s, "nothing"), None);
    }

    /// A slot frees while one turn waits: a newcomer that asks before the waiter runs must
    /// not take it (first come first served, not first to wake).
    #[tokio::test]
    async fn a_newcomer_never_jumps_the_line() {
        use futures_util::FutureExt;
        let slots = std::sync::Arc::new(Slots::default());
        let held = slots.acquire(|| 1, |_, _, _| {}).await;
        let s2 = slots.clone();
        let first = tokio::spawn(async move {
            let _g = s2.acquire(|| 1, |_, _, _| {}).await;
        });
        until(|| slots.counts().1 == 1).await;
        drop(held);
        // One runtime thread: `first` hasn't run since the slot freed.
        assert!(slots.acquire(|| 1, |_, _, _| {}).now_or_never().is_none(), "the newcomer waits behind the first in line");
        first.await.unwrap();
        assert_eq!(slots.counts(), (0, 0));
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
