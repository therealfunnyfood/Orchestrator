//! Runs one turn of a Claude Code session by driving the `claude` CLI
//! (`-p --output-format stream-json`), with plan -> api fallback.
//!
//!   plan - the CLI's own claude.ai login (subscription); no API key is passed
//!   api  - ANTHROPIC_API_KEY from settings (API credits)
//!   auto - plan, rerun on api if the subscription is rate/usage limited
//!   local - the user's own loopback model server (ANTHROPIC_BASE_URL); never falls back

use crate::config::Settings;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, watch};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub use crate::policy::session::SessionPolicy;

pub struct TurnSpec {
    pub prompt: String,
    pub cwd: PathBuf,
    pub resume: Option<String>,
    pub model: String,
    pub effort: String,
    pub backend: String,
    /// The capability level a local turn runs at (docs/local-ai-design.md §5.1), or why it may
    /// not run locally. Ignored by cloud turns.
    pub local_level: Result<u8, String>,
    /// Files in the cwd that Claude Code's settings run as commands (hook scripts): a local
    /// turn may not edit them (`local_ai::command_files`). Ignored by cloud turns.
    pub local_protect: Vec<PathBuf>,
    pub append_system: String,
    /// Comma-separated built-in tool allowlist (None = all).
    pub tools: Option<String>,
    /// Extra `--disallowedTools` entries (a thread role's, plus the local AI setup thread's
    /// `local_setup::SETUP_DENY`), on top of the app's own; they only ever take tools away, so
    /// they apply to local turns too.
    pub disallowed: Vec<String>,
    pub mcp_config: Option<String>,
    pub long_tool_calls: bool,
    /// Attached images as (media type, base64 data).
    pub images: Vec<(String, String)>,
    /// Branch from this transcript entry (edit/retry): load the session only up
    /// to it, under a new session id.
    pub resume_at: Option<String>,
    /// Continue `resume` under a new session id, leaving the original untouched
    /// (used for conversations imported from Claude Code).
    pub fork_session: bool,
    /// How the session is contained (`policy::session`): its permission mode (anything but
    /// bypassPermissions routes approvals to the app's `approve` tool, which needs
    /// mcp_config), `--strict-mcp-config`, a local turn's app-owned settings dir, and a shared
    /// workspace's hook, scope and CLAUDE.md context.
    pub policy: SessionPolicy,
    /// Extra environment variables (business secrets scoped to all sessions).
    pub env: Vec<(String, String)>,
    /// Messages sent while the turn runs (stream-json user lines, see `user_line`).
    /// Claude Code reads them at its next step, like typing while Claude works.
    pub inject: Option<tokio::sync::Mutex<mpsc::UnboundedReceiver<String>>>,
    /// Claude Code's running cost total for the resumed session when it last finished
    /// (None = not known). Its reported total includes every earlier turn of the
    /// session (and of the session a fork came from), so a turn's own cost is the
    /// difference.
    pub prior_cost: Option<f64>,
    /// A slim role's turn (`roles::Role::slim`): no skills or commands, and only the app's MCP
    /// server, each only if this CLI has the flag (`supports_optional_flag`).
    pub slim: bool,
}

/// One stream-json user message for Claude Code's stdin.
pub fn user_line(prompt: &str, images: &[(String, String)]) -> String {
    let mut content = vec![serde_json::json!({"type": "text", "text": prompt})];
    for (mime, data) in images {
        content.push(serde_json::json!({"type": "image", "source": {"type": "base64", "media_type": mime, "data": data}}));
    }
    serde_json::json!({"type": "user", "message": {"role": "user", "content": content}}).to_string() + "\n"
}

#[derive(Default)]
pub struct TurnResult {
    pub session_id: Option<String>,
    pub text: String,
    pub is_error: bool,
    /// This turn's own API-rate cost.
    pub cost_usd: f64,
    /// Part of cost_usd that ran on the plan before an auto fallback to api.
    pub plan_cost: f64,
    /// Claude Code's running total for the session after this turn (next turn's prior_cost).
    pub session_total: f64,
    /// Agent steps (model round trips) and wall time of the turn.
    pub steps: u64,
    pub duration_ms: u64,
    pub backend_used: String,
    pub key_source: String,
    pub limited: bool,
    /// When the usage limit that stopped this turn resets (unix seconds), if reported.
    pub resets_at: Option<f64>,
    pub notes: Vec<String>,
    /// Context size at the turn's last API call (input + cache read + cache write tokens),
    /// from the last main-agent assistant message; 0 if none was seen.
    pub context_tokens: u64,
    /// How many `result` lines the CLI sent (a turn that waits on background commands gets
    /// one per wake-up). 0 on a turn stopped before its first.
    pub results: u32,
    /// Start-up timing of one of the turn's CLI processes, in ms after its spawn: its
    /// `system/init` line and its first `stream_event` (roughly the first API response).
    /// `None` if not seen. Both come from the same process: the first one, or on a plan→api
    /// retry the api one unless the plan one reached its first `stream_event`.
    pub init_ms: Option<u64>,
    pub first_event_ms: Option<u64>,
}

/// The context one API call used, from an `assistant` stream line's `message.usage`.
/// Subagent messages (with a `parent_tool_use_id`) don't count: they have their own context.
pub fn context_tokens(line: &Value) -> Option<u64> {
    if line.get("type").and_then(Value::as_str) != Some("assistant") || line.get("parent_tool_use_id").is_some_and(|p| !p.is_null()) {
        return None;
    }
    let u = line.pointer("/message/usage")?;
    let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
    Some(n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens"))
}

pub enum TurnError {
    /// Stopped before it ended. Carries what the turn had already done (its results so far,
    /// e.g. a reply given before it waited on a background command), so that is still counted.
    Stopped(Box<TurnResult>),
    Failed(String),
}

/// True when this process was started from inside a Claude Code session (the
/// desktop app's terminal, for example); its session plumbing must not leak
/// into our CLI subprocesses.
fn launched_inside_claude() -> bool {
    std::env::var_os("CLAUDECODE").is_some() || std::env::var_os("CLAUDE_CODE_HOST_SESSION_ID").is_some()
}

/// How long `claude --help` may take before the check gives up (the turn is then refused).
const HELP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Whether this Claude Code accepts `flag` (older versions refuse unknown flags), from
/// `claude --help`. Only a "yes" is remembered, per executable and flag, and only while the
/// file's size and modified time are unchanged (an update re-checks). A failed, empty or
/// timed-out `--help` is never remembered: that turn is refused and the next one asks again.
fn supports_flag(exe: &std::path::Path, flag: &str) -> bool {
    supports_flag_within(exe, flag, HELP_TIMEOUT)
}

fn supports_flag_within(exe: &std::path::Path, flag: &str, timeout: std::time::Duration) -> bool {
    let stamp = cli_stamp(exe);
    if cached_yes(exe, flag, &stamp) {
        return true;
    }
    let ok = run_help(exe, timeout).contains(flag);
    if ok {
        remember_yes(exe, flag, stamp);
    }
    ok
}

/// Like `supports_flag`, for the optional flags (slim and cache-friendly turns): a turn
/// works without them, so a "no" is remembered too (per executable, flag and file stamp; an
/// update re-checks), and an old CLI pays for `--help` once, not every turn. A failed, empty or
/// timed-out `--help` is still never remembered.
fn supports_optional_flag(exe: &std::path::Path, flag: &str) -> bool {
    supports_optional_flag_within(exe, flag, HELP_TIMEOUT)
}

fn supports_optional_flag_within(exe: &std::path::Path, flag: &str, timeout: std::time::Duration) -> bool {
    let stamp = cli_stamp(exe);
    if cached_yes(exe, flag, &stamp) {
        return true;
    }
    let key = (exe.to_path_buf(), flag.to_string());
    if stamp.is_some() && no_cache().lock().unwrap().get(&key) == Some(&stamp) {
        return false;
    }
    let help = run_help(exe, timeout);
    let ok = help.contains(flag);
    if ok {
        remember_yes(exe, flag, stamp);
    } else if !help.is_empty() && stamp.is_some() {
        no_cache().lock().unwrap().insert(key, stamp);
    }
    ok
}

/// The "no" answers of `supports_optional_flag`, with the file stamp they were seen at.
fn no_cache() -> &'static std::sync::Mutex<std::collections::HashMap<(PathBuf, String), Stamp>> {
    static NO: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<(PathBuf, String), Stamp>>> = std::sync::OnceLock::new();
    NO.get_or_init(Default::default)
}

/// The flags every turn checks with `supports_flag` (see `build_command`).
const PRECHECK_FLAGS: [&str; 2] = ["--system-prompt-snapshot", "--settings"];
/// The optional flags (`supports_optional_flag`): the startup check answers these too.
const PRECHECK_OPTIONAL: [&str; 3] = ["--disable-slash-commands", "--strict-mcp-config", "--exclude-dynamic-system-prompt-sections"];

/// The CLI file's size and modified time; `None` if it can't be read (then nothing is cached).
type Stamp = Option<(u64, std::time::SystemTime)>;

fn cli_stamp(exe: &std::path::Path) -> Stamp {
    std::fs::metadata(exe).ok().and_then(|m| Some((m.len(), m.modified().ok()?)))
}

/// The "yes" answers, per executable and flag, with the file stamp they were seen at.
fn yes_cache() -> &'static std::sync::Mutex<std::collections::HashMap<(PathBuf, String), Stamp>> {
    static YES: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<(PathBuf, String), Stamp>>> = std::sync::OnceLock::new();
    YES.get_or_init(Default::default)
}

fn cached_yes(exe: &std::path::Path, flag: &str, stamp: &Stamp) -> bool {
    stamp.is_some() && yes_cache().lock().unwrap().get(&(exe.to_path_buf(), flag.to_string())) == Some(stamp)
}

fn remember_yes(exe: &std::path::Path, flag: &str, stamp: Stamp) {
    if stamp.is_some() {
        yes_cache().lock().unwrap().insert((exe.to_path_buf(), flag.to_string()), stamp);
    }
}

/// Runs the turn's `--help` flag checks ahead of time (blocking: call it off the async
/// threads), so the first turn after launch or after a CLI update doesn't pay for them. One
/// `--help` covers every flag. Does nothing if this exact file (path, size, modified time)
/// was already checked. It only fills the same "yes" cache `supports_flag` uses: a failed or
/// timed-out `--help` records nothing, so a turn then checks again itself, as before.
pub fn precheck_cli(exe: &std::path::Path) {
    precheck_cli_within(exe, HELP_TIMEOUT);
}

fn precheck_cli_within(exe: &std::path::Path, timeout: std::time::Duration) -> bool {
    use std::sync::{Mutex, OnceLock};
    // The file each background check last ran on, so an unchanged CLI isn't re-run.
    static CHECKED: OnceLock<Mutex<std::collections::HashMap<PathBuf, Stamp>>> = OnceLock::new();
    let stamp = cli_stamp(exe);
    if stamp.is_none() {
        return false;
    }
    let checked = CHECKED.get_or_init(Default::default);
    if checked.lock().unwrap().get(exe) == Some(&stamp) {
        return false;
    }
    let help = run_help(exe, timeout);
    // Only a check that got an answer counts as done: a failed or timed-out --help (empty
    // output) is tried again on the next pass. Either way nothing but a yes is cached.
    if !help.is_empty() {
        checked.lock().unwrap().insert(exe.to_path_buf(), stamp);
    }
    for flag in PRECHECK_FLAGS {
        if help.contains(flag) {
            remember_yes(exe, flag, stamp);
        }
    }
    // A non-empty --help is a real answer for the optional flags, so a "no" is cached too.
    for flag in PRECHECK_OPTIONAL {
        if help.contains(flag) {
            remember_yes(exe, flag, stamp);
        } else if !help.is_empty() {
            no_cache().lock().unwrap().insert((exe.to_path_buf(), flag.to_string()), stamp);
        }
    }
    true
}

/// `exe --help`'s stdout; empty on any failure. The child and its descendants are killed after `timeout`.
/// Complete output from a process that lingers past the deadline is discarded (returns empty, so the flag counts as
/// unsupported): this fails closed.
fn run_help(exe: &std::path::Path, timeout: std::time::Duration) -> String {
    use std::io::Read;
    let mut c = std::process::Command::new(exe);
    c.arg("--help").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let deadline = std::time::Instant::now() + timeout;
    let Ok(mut child) = c.spawn() else { return String::new() };
    let Some(mut out) = child.stdout.take() else { return String::new() };
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out.read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    // On any timeout the whole tree dies (an npm shim's node, a script's children), which also
    // closes the pipe and ends the reader thread.
    let Ok(buf) = rx.recv_timeout(timeout) else {
        kill_tree(child.id());
        let _ = child.wait();
        return String::new();
    };
    // Output is complete; the process should exit now, within the same deadline.
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return String::from_utf8_lossy(&buf).into_owned(),
            Ok(None) if std::time::Instant::now() < deadline => std::thread::sleep(std::time::Duration::from_millis(20)),
            _ => {
                kill_tree(child.id());
                let _ = child.wait();
                return String::new();
            }
        }
    }
}

/// Deletes the files holding a turn's system prompt and MCP config when the turn is over. The
/// second list holds the files whose bytes must still be what the app wrote when the CLI
/// starts (the app-owned settings file).
#[derive(Default)]
struct TempFile(Vec<PathBuf>, Vec<(PathBuf, String)>);
impl Drop for TempFile {
    fn drop(&mut self) {
        for p in &self.0 {
            let _ = std::fs::remove_file(p);
        }
        let mut m = mcp_files().lock().unwrap();
        for v in m.values_mut() {
            v.retain(|p| !self.0.contains(p));
        }
        m.retain(|_, v| !v.is_empty());
    }
}

/// MCP config files not yet read by their CLI, by session key. Each holds the session's
/// secret, so it goes as soon as the CLI has read it (its first MCP `initialize`): Claude
/// Code reads --mcp-config once at startup and keeps the servers in memory (reconnects
/// don't read the file again; it only keeps the path on its list of protected config files).
fn mcp_files() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<PathBuf>>> {
    static M: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<String, Vec<PathBuf>>>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// Write a session's MCP config file (the session key is the last part of its URL).
pub(crate) fn write_mcp_config(json: &str) -> Result<PathBuf, String> {
    let key = serde_json::from_str::<Value>(json).ok()
        .and_then(|v| v.pointer("/mcpServers/app/url").and_then(Value::as_str).and_then(|u| u.rsplit('/').next().map(str::to_string)))
        .unwrap_or_default();
    let p = turn_file(json, "json", "MCP config")?;
    if !key.is_empty() {
        mcp_files().lock().unwrap().entry(key).or_default().push(p.clone());
    }
    Ok(p)
}

/// The session's CLI has connected (or its turn is over): delete its config files now.
pub(crate) fn mcp_config_consumed(key: &str) {
    if let Some(files) = mcp_files().lock().unwrap().remove(key) {
        for p in files {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// The appended system prompt goes through a file: it carries the project brief, notes,
/// lessons and history, and Windows refuses command lines over 32K characters
/// ("The filename or extension is too long").
fn system_prompt_file(text: &str) -> Result<PathBuf, String> {
    turn_file(text, "md", "system prompt")
}

/// A file for one turn, in the app's temp folder (`ext` "md" or "json").
fn turn_file(text: &str, ext: &str, what: &str) -> Result<PathBuf, String> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join("orchestrator-prompts");
    std::fs::create_dir_all(&dir).map_err(|e| format!("could not write the {what} file: {e}"))?;
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = dir.join(format!("{}-{n}-{:08x}.{ext}", std::process::id(), rand::random::<u32>()));
    std::fs::write(&p, text).map_err(|e| format!("could not write the {what} file: {e}"))?;
    Ok(p)
}

/// Start the CLI, if the files it must read unchanged are still what the app wrote (checked
/// right before the start: TOCTOU).
fn spawn_checked(cmd: &mut Command, files: &TempFile) -> Result<tokio::process::Child, String> {
    for (p, text) in &files.1 {
        crate::local_ai::verify_app_settings(p, text)?;
    }
    let exe = cmd.as_std().get_program().to_string_lossy().into_owned();
    spawn_in_app_job(cmd).map_err(|e| format!("could not start Claude Code ({exe}): {e}"))
}

/// Spawn `cmd` (hidden) inside the app's job (`local_supervisor::app_job`), suspended until it's
/// in, so it and everything it starts end with the app, even when the app crashes. If Windows
/// gives no job, the turn still runs (as before), just without that guarantee.
pub(crate) fn spawn_in_app_job(cmd: &mut Command) -> std::io::Result<tokio::process::Child> {
    #[cfg(windows)]
    {
        const CREATE_SUSPENDED: u32 = 0x0000_0004;
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = cmd.spawn()?;
        // Never hand back a child that may still be suspended: no handle or pid means it can't
        // be put in the job or resumed, so end it.
        let (Some(h), Some(pid)) = (child.raw_handle(), child.id()) else {
            let _ = child.start_kill();
            return Err(std::io::Error::other("the agent process ended before it could start"));
        };
        if let Some(job) = crate::local_supervisor::app_job() {
            if !job.assign(h) {
                eprintln!("could not put an agent process in the app's job: {}", std::io::Error::last_os_error());
            }
        }
        if !crate::local_supervisor::resume_threads(pid) {
            let e = std::io::Error::last_os_error();
            let _ = child.start_kill();
            return Err(e);
        }
        Ok(child)
    }
    #[cfg(not(windows))]
    cmd.spawn()
}

fn build_command(settings: &Settings, spec: &TurnSpec, backend: &str, resume: Option<&str>, prompt_file: &mut TempFile) -> Result<Command, String> {
    // A local turn's tools, mode and Bash allowlist come from its level alone.
    let local = if backend == "local" { Some(local_grant(settings, spec)?) } else { None };
    let policy = &spec.policy;
    let shared = policy.shared.as_ref();
    let mut cmd = Command::new(settings.claude_exe());
    cmd.args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"]);
    // A shared session is always asked (strictest wins over the thread, workspace and local
    // level); otherwise the mode is explicit, never an implicit bypass (W6).
    let mode = match (&local, shared) {
        (_, Some(_)) => crate::policy::session::SHARED_MODE,
        (Some(g), None) => g.mode.as_str(),
        (None, None) if policy.permission_mode.is_empty() => return Err("this turn has no permission mode (refused: there is no default)".into()),
        (None, None) => policy.permission_mode.as_str(),
    };
    cmd.args(["--include-partial-messages", "--permission-mode", mode]);
    if mode != "bypassPermissions" && spec.mcp_config.is_some() {
        // Approvals show up in the app as cards (see mcp.rs `approve`).
        cmd.args(["--permission-prompt-tool", "mcp__app__approve"]);
    }
    // The app-owned settings mode loads no user, project or local settings: nothing there can
    // run a command or allow an edit during a local turn (§5.4).
    // A shared session likewise: its one settings file is the app's (hook, deny rules, floor).
    let app_settings = policy.local_settings_dir.as_deref().filter(|_| local.is_some() && shared.is_none());
    cmd.arg(if app_settings.is_some() || shared.is_some() { "--setting-sources=" } else { "--setting-sources=user,project,local" });
    // Questions go through the app's own ask_user tool (rendered as clickable cards), and
    // sessions talk to each other only through the app (message_orchestrator,
    // send_to_thread): Claude Code's own cross-session tools would reach the user's other
    // Claude sessions instead.
    // Scheduled wake-ups keep the process alive with nothing to do, so the app would
    // think the turn is still running; waiting is done with background commands or
    // the app's own tools instead.
    let mut deny = "AskUserQuestion,SendMessage,ListAgents,ScheduleWakeup,CronCreate,CronDelete,CronList,RemoteTrigger".to_string();
    if let Some(g) = &local {
        // A local model never gets web tools, subagents or git commit/push, at any level.
        for d in crate::local_ai::local_deny_rules().into_iter().chain(crate::local_ai::command_file_rules(&spec.cwd, &spec.local_protect)) {
            deny = format!("{deny},{d}");
        }
        // A shared session gets none of the host's pre-approved commands: each is asked.
        if !g.allowed.is_empty() && shared.is_none() {
            cmd.args(["--allowedTools", &g.allowed.join(",")]);
        }
    }
    if local.is_some() || policy.strict_mcp || shared.is_some() {
        // Only the app's own MCP server: the user's and the project's servers (network tools
        // among them) are not loaded (§5.4).
        cmd.arg("--strict-mcp-config");
    } else if spec.slim && supports_optional_flag(&settings.claude_exe(), "--strict-mcp-config") {
        // A slim thread needs only the app's server. Hooks and settings still load
        // (--setting-sources is unchanged): the guard hooks must keep running.
        cmd.arg("--strict-mcp-config");
    }
    if spec.slim && supports_optional_flag(&settings.claude_exe(), "--disable-slash-commands") {
        // No skills or commands in the prompt. This leaves plugins, and their hooks, loaded.
        cmd.arg("--disable-slash-commands");
    }
    for d in &spec.disallowed {
        deny = format!("{deny},{d}");
    }
    cmd.args(["--disallowedTools", &deny]);
    if let Some(r) = resume {
        cmd.arg(format!("--resume={r}"));
        if let Some(at) = &spec.resume_at {
            cmd.arg(format!("--resume-session-at={at}"));
        }
        if spec.resume_at.is_some() || spec.fork_session {
            cmd.arg("--fork-session");
        }
    }
    if !spec.model.is_empty() {
        cmd.args(["--model", &spec.model]);
    }
    if !spec.effort.is_empty() {
        cmd.args(["--effort", &spec.effort]);
    }
    // A shared session's own CLAUDE.md text comes from the app (the CLI loads none).
    let system = match shared.map(|s| s.context.as_str()).filter(|c| !c.is_empty()) {
        Some(c) if spec.append_system.is_empty() => c.to_string(),
        Some(c) => format!("{}\n\n{c}", spec.append_system),
        None => spec.append_system.clone(),
    };
    if !system.is_empty() {
        let p = system_prompt_file(&system)?;
        cmd.arg("--append-system-prompt-file").arg(&p);
        prompt_file.0.push(p);
        // By default Claude Code records the system prompt on a conversation's first
        // request and reuses it on every resume, ignoring new text; the app's prompt
        // (notes, lessons, settings) can change between turns on a user action. Live stats
        // stay out of it (they go in the message), so it is byte-identical turn to turn.
        if supports_flag(&settings.claude_exe(), "--system-prompt-snapshot") {
            cmd.args(["--system-prompt-snapshot", "off"]);
        }
        // Cwd, git status and memory paths move out of the system prompt into the first
        // message, so threads in different worktrees share one cached prompt.
        if supports_optional_flag(&settings.claude_exe(), "--exclude-dynamic-system-prompt-sections") {
            cmd.arg("--exclude-dynamic-system-prompt-sections");
        }
    }
    if let Some(g) = &local {
        cmd.args(["--tools", g.tools]);
    } else if let Some(tools) = &spec.tools {
        cmd.args(["--tools", tools]);
    }
    if let Some(mcp) = &spec.mcp_config {
        // A file, not the command line: the config holds the session's own MCP secret, and
        // any process can list command lines.
        let p = write_mcp_config(mcp)?;
        cmd.arg("--mcp-config").arg(&p);
        prompt_file.0.push(p);
    }

    if launched_inside_claude() {
        for (k, _) in std::env::vars() {
            if k.starts_with("CLAUDE") || k == "ANTHROPIC_BASE_URL" || k == "BAGGAGE" {
                cmd.env_remove(k);
            }
        }
    }
    // Where a turn's requests go is its backend's choice alone: nothing inherited may point
    // a plan or API turn at another server or provider (the local one included), or carry
    // its key.
    for (k, _) in std::env::vars_os() {
        if is_routing_var(&k.to_string_lossy()) {
            cmd.env_remove(k);
        }
    }
    let routing: Vec<(&str, String)> = if backend == "local" { local_env(settings, &spec.model)? } else { vec![] };
    // The user's and the project's settings files can set env too (and any thread with Edit
    // can write the project's): a --settings file beats them all, so every turn pins where
    // its requests go. Checked on Claude Code 2.1.331 (docs/local-ai-design.md, "Pinning").
    if !supports_flag(&settings.claude_exe(), "--settings") {
        return Err(format!("{OLD_CLI} (it has no --settings, so a settings file could send this turn anywhere)"));
    }
    // A file, not the command line: a local turn's holds the server key.
    let p = match app_settings {
        _ if shared.is_some() => shared_settings(shared.unwrap(), &routing, prompt_file)?,
        Some(dir) => {
            let text = crate::local_ai::app_settings_json(Value::Object(pinned_env(&routing)));
            let p = crate::local_ai::write_app_settings(dir, &spec.cwd, &text)?;
            prompt_file.1.push((p.clone(), text));
            p
        }
        None => turn_file(&serde_json::json!({ "env": pinned_env(&routing) }).to_string(), "json", "turn settings")?,
    };
    cmd.arg("--settings").arg(&p);
    prompt_file.0.push(p);
    for (k, v) in &routing {
        cmd.env(k, v);
    }
    if backend == "api" {
        if settings.api_key.trim().is_empty() {
            return Err("the api backend needs an API key (Settings tab)".into());
        }
        cmd.env("ANTHROPIC_API_KEY", settings.api_key.trim());
        if !settings.api_workspace_id.trim().is_empty() {
            // Keys not scoped to a workspace must name one on every request.
            cmd.env("ANTHROPIC_CUSTOM_HEADERS", format!("anthropic-workspace-id: {}", settings.api_workspace_id.trim()));
        }
    }
    // ...and nothing from the business secrets either (they reach every session).
    for (k, v) in &spec.env {
        // A shared session takes no CLAUDE* variable from the business secrets (one could move
        // the config dir out of the read-deny or turn CLAUDE.md or memory loading back on).
        let claude = shared.is_some() && k.to_ascii_uppercase().starts_with("CLAUDE");
        if !claude && !is_routing_var(k) && !routing.iter().any(|(r, _)| r.eq_ignore_ascii_case(k)) {
            cmd.env(k, v);
        }
    }
    // Durable knowledge goes in the Brain: Claude Code's own auto-memory is off for this
    // session unless the user keeps it (config::Settings::auto_memory_off). Environment
    // only; Claude Code's settings files are never written. A value the user set in the
    // app's environment settings (`spec.env`) wins.
    let user_set = spec.env.iter().any(|(k, _)| k.eq_ignore_ascii_case(crate::config::AUTO_MEMORY_OFF_ENV));
    if shared.is_none() && !user_set && settings.auto_memory_off(&spec.cwd, &crate::config::claude_config_dir()) {
        cmd.env(crate::config::AUTO_MEMORY_OFF_ENV, "1");
    }
    // claude.ai account connectors add many tokens to every session: off unless the user turns
    // them on (Settings::claude_ai_connectors). Environment only; a `spec.env` value wins.
    let connectors_set = spec.env.iter().any(|(k, _)| k.eq_ignore_ascii_case(crate::config::CLAUDEAI_MCP_ENV));
    if !settings.claude_ai_connectors && !connectors_set {
        cmd.env(crate::config::CLAUDEAI_MCP_ENV, "false");
    }
    if spec.long_tool_calls {
        // wait_for_threads can legitimately block for many minutes.
        cmd.env("MCP_TOOL_TIMEOUT", "3600000");
    }
    if shared.is_some() {
        // Last, so nothing above can undo them: no CLAUDE.md and no auto-memory from the CLI.
        for (k, v) in crate::policy::session::SHARED_ENV {
            cmd.env(k, v);
        }
    }

    cmd.current_dir(&spec.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    Ok(cmd)
}

/// A shared session's three app-owned files (in the turn-files folder, outside every
/// workspace): the scope and the import closure the hook reads, and the settings file (the
/// turn's pinned routing env, deny rules, `ask` floor, the hook). All three are checked
/// byte-for-byte right before the CLI starts. Returns the settings file.
fn shared_settings(sh: &crate::policy::session::SharedSession, routing: &[(&str, String)], files: &mut TempFile) -> Result<PathBuf, String> {
    use crate::policy::hook;
    let exe = std::env::current_exe().map_err(|e| format!("the app can't name its own exe for the shared session's hook: {e}"))?;
    let scope_text = serde_json::to_string(&sh.scope).map_err(|e| e.to_string())?;
    let closure_text = serde_json::to_string(&sh.closure).map_err(|e| e.to_string())?;
    let scope = turn_file(&scope_text, "json", "shared scope")?;
    files.0.push(scope.clone());
    let closure = turn_file(&closure_text, "json", "import closure")?;
    files.0.push(closure.clone());
    let text = hook::settings_json(Value::Object(pinned_env(routing)), &sh.scope, &hook::hook_command(&exe, &scope, &closure));
    let p = turn_file(&text, "json", "shared settings")?;
    files.1.extend([(scope, scope_text), (closure, closure_text), (p.clone(), text)]);
    Ok(p)
}

/// What a local turn may do: its level's tools and mode, the Bash allowlist at L3, and at L2+
/// only inside its own git worktree.
fn local_grant(settings: &Settings, spec: &TurnSpec) -> Result<crate::local_ai::Grant, String> {
    let level = spec.local_level.clone()?;
    if level >= 2 {
        crate::local_ai::check_own_worktree(&spec.cwd)?;
    }
    crate::local_ai::grant(level, &spec.policy.permission_mode, &settings.local_bash_allow)
}

/// The start of the error when this Claude Code can't pin where a turn's requests go; the
/// app turns it into a Needs-you entry.
pub const OLD_CLI: &str = "Claude Code is too old to run turns safely: update it";

/// Where plan and API turns go.
const CLOUD_URL: &str = "https://api.anthropic.com";

/// The CLI's switches to a third-party provider. Each one the pin sets to "" (off for all of
/// them; "0" still counts as on for the gateway, which only checks that it is set).
/// Adding a flag here means adding it to `KNOWN_USE_FLAGS` in the tests (and the other way
/// round): a test fails if the two lists disagree. Unknown future flags are not pinned; they
/// are only stripped from the inherited env by `is_routing_var`.
const PROVIDER_FLAGS: [&str; 7] = [
    "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY", "CLAUDE_CODE_USE_GATEWAY",
    "CLAUDE_CODE_USE_MANTLE", "CLAUDE_CODE_USE_ANTHROPIC_AWS", "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
];

/// A name that picks where a turn's requests go or which key they carry, in any letter case:
/// every `ANTHROPIC_*` (base URLs, keys, provider URLs, headers), every `CLAUDE_CODE_USE_*`
/// (provider switches) and `CLAUDE_CODE_API_BASE_URL`. Only the turn's backend sets these;
/// they are dropped from the inherited env and from the business secrets.
pub(crate) fn is_routing_var(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    n.starts_with("ANTHROPIC_") || n.starts_with("CLAUDE_CODE_USE_") || n == "CLAUDE_CODE_API_BASE_URL"
}

/// The env of a turn's --settings file: the cloud URL and every provider off, then the
/// backend's own routing (a local turn's server, key and models) on top.
fn pinned_env(routing: &[(&str, String)]) -> serde_json::Map<String, Value> {
    let mut env = serde_json::Map::new();
    env.insert("ANTHROPIC_BASE_URL".into(), CLOUD_URL.into());
    for f in PROVIDER_FLAGS {
        env.insert(f.into(), "".into());
    }
    for (k, v) in routing {
        env.insert(k.to_string(), v.as_str().into());
    }
    env
}

/// A turn's context window and output cap. A local turn sets them from `local_context`, over
/// any parent value; plan and API turns keep the parent's (the user's own setting).
const CONTEXT_VARS: [&str; 3] = ["CLAUDE_CODE_MAX_CONTEXT_TOKENS", "CLAUDE_CODE_AUTO_COMPACT_WINDOW", "CLAUDE_CODE_MAX_OUTPUT_TOKENS"];

/// The environment of a local turn: the user's loopback server, its key (or a dummy one),
/// the model for every tier (so no background call goes to the cloud), no proxy for loopback,
/// no attribution header (it changes per request and would defeat the server's prefix
/// cache), and the model's context window (the CLI assumes ~200k; a smaller server slot
/// overflows with an error the CLI can't recover from).
fn local_env(settings: &Settings, model: &str) -> Result<Vec<(&'static str, String)>, String> {
    crate::config::parse_local_url(&settings.local_url)?;
    settings.check_local_model(model)?;
    let mut env = vec![
        ("ANTHROPIC_BASE_URL", settings.local_url.trim().trim_end_matches('/').to_string()),
        ("ANTHROPIC_AUTH_TOKEN", settings.local_token().to_string()),
        ("CLAUDE_CODE_ATTRIBUTION_HEADER", "0".to_string()),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1".to_string()),
        ("NO_PROXY", "127.0.0.1,localhost,::1".to_string()),
    ];
    for k in ["ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_HAIKU_MODEL", "ANTHROPIC_DEFAULT_SONNET_MODEL", "ANTHROPIC_DEFAULT_OPUS_MODEL", "ANTHROPIC_SMALL_FAST_MODEL"] {
        env.push((k, model.to_string()));
    }
    let ctx = settings.local_context_for(model);
    let [max_ctx, compact, max_out] = CONTEXT_VARS;
    env.extend([(max_ctx, ctx.to_string()), (compact, ctx.to_string()), (max_out, (ctx / 4).min(8192).to_string())]);
    Ok(env)
}

/// Is the local server up? `GET /health` (llama.cpp), else `GET /v1/models` (Ollama, LM
/// Studio), within 3 s in all. Any 2xx will do.
async fn local_preflight(settings: &Settings) -> Result<(), String> {
    let url = settings.local_url.trim().trim_end_matches('/');
    let (host, port) = crate::config::parse_local_url(url)?;
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let token = settings.local_token().to_string();
    let probe = async {
        let mut seen = vec![];
        for path in ["/health", "/v1/models"] {
            match http_status(&host, port, path, &token).await {
                Ok(code) if (200..300).contains(&code) => return Ok(()),
                Ok(code) => seen.push(format!("HTTP {code} on {path}")),
                Err(e) => return Err(format!("local server not reachable at {url} ({e})")),
            }
        }
        Err(format!("local server at {url} is not ready ({})", seen.join(", ")))
    };
    match tokio::time::timeout(std::time::Duration::from_secs(3), probe).await {
        Ok(r) => r,
        Err(_) => Err(format!("local server not reachable at {url} (no answer in 3 s)")),
    }
}

/// The status code of a plain HTTP/1.1 GET on loopback.
pub(crate) async fn http_status(host: &str, port: u16, path: &str, token: &str) -> std::io::Result<u16> {
    let mut s = tokio::net::TcpStream::connect((host, port)).await?;
    // An IPv6 address keeps its brackets in the Host header (`[::1]:8080`).
    let authority = if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let req = format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\nAuthorization: Bearer {token}\r\nConnection: close\r\n\r\n");
    s.write_all(req.as_bytes()).await?;
    let mut head = Vec::new();
    let mut buf = [0u8; 256];
    while !head.windows(2).any(|w| w == b"\r\n") && head.len() < 1024 {
        let n = s.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
    }
    let line = String::from_utf8_lossy(&head);
    line.strip_prefix("HTTP/1.")
        .and_then(|r| r.get(2..5))
        .and_then(|c| c.parse().ok())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "not an HTTP server"))
}

/// Kill a process and everything it started (shells, servers, ...).
/// Known residual: `taskkill /T` walks the tree once, so a grandchild spawned during the kill can survive (no Job object
/// for turns yet; the local model server runs in one, `local_supervisor::Job`).
pub fn kill_tree(pid: u32) {
    let mut k = std::process::Command::new("taskkill");
    k.args(["/PID", &pid.to_string(), "/T", "/F"]).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        k.creation_flags(CREATE_NO_WINDOW);
    }
    let _ = k.status();
}

/// Rough share of a session's running total that one run used, from token counts
/// weighted by price (cache writes 1.25x input, cache reads 0.1x, output 5x). Only
/// used when the session's earlier total isn't known.
fn estimate_turn_cost(line: &Value, total: f64) -> f64 {
    let n = |v: &Value, k: &str| v.get(k).and_then(Value::as_f64).unwrap_or(0.0);
    let turn = line.get("usage").map_or(0.0, |u| {
        n(u, "input_tokens") + 1.25 * n(u, "cache_creation_input_tokens") + 0.1 * n(u, "cache_read_input_tokens") + 5.0 * n(u, "output_tokens")
    });
    let all: f64 = line.get("modelUsage").and_then(Value::as_object).map_or(0.0, |m| {
        m.values()
            .map(|u| n(u, "inputTokens") + 1.25 * n(u, "cacheCreationInputTokens") + 0.1 * n(u, "cacheReadInputTokens") + 5.0 * n(u, "outputTokens"))
            .sum()
    });
    if all <= 0.0 { total } else { total * (turn / all).min(1.0) }
}

fn looks_limited(line: &Value) -> bool {
    if !line.get("is_error").and_then(Value::as_bool).unwrap_or(false) {
        return false;
    }
    if line.get("api_error_status").and_then(Value::as_i64) == Some(429) {
        return true;
    }
    let text = line.get("result").and_then(Value::as_str).unwrap_or("").to_lowercase();
    text.contains("limit") && (text.contains("usage") || text.contains("rate") || text.contains("reset"))
}

async fn run_once(
    settings: &Settings,
    spec: &TurnSpec,
    prompt: &str,
    backend: &str,
    resume: Option<&str>,
    cancel: &mut watch::Receiver<bool>,
    on_line: &mut (dyn FnMut(&Value) + Send),
) -> Result<TurnResult, TurnError> {
    // Lives until the turn ends (the CLI may read it after starting).
    let mut prompt_file = TempFile::default();
    let mut cmd = build_command(settings, spec, backend, resume, &mut prompt_file).map_err(TurnError::Failed)?;
    let mut child = spawn_checked(&mut cmd, &prompt_file).map_err(TurnError::Failed)?;
    let pid = child.id().unwrap_or(0);
    let spawned = std::time::Instant::now();

    // stdin stays open while the turn runs so messages can be added mid-turn; closing
    // it after the result lets Claude Code exit.
    let mut stdin = child.stdin.take().unwrap();
    let (writer_tx, mut writer_rx) = mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        while let Some(line) = writer_rx.recv().await {
            if stdin.write_all(line.as_bytes()).await.is_err() {
                break;
            }
        }
        let _ = stdin.shutdown().await;
    });
    let _ = writer_tx.send(user_line(prompt, &spec.images));
    let mut writer = Some(writer_tx);
    let mut inject = match &spec.inject {
        Some(rx) => Some(rx.lock().await),
        None => None,
    };
    let mut prior = if resume.is_none() { Some(0.0) } else { spec.prior_cost };
    let mut stderr = child.stderr.take().unwrap();
    let stderr_task = tokio::spawn(async move {
        let mut buf = Vec::new();
        let _ = stderr.read_to_end(&mut buf).await;
        stderr_tail(&buf)
    });

    let mut out = TurnResult { session_id: resume.map(str::to_string), backend_used: backend.into(), ..Default::default() };
    let mut got_result = false;
    // Background commands still running. Claude Code takes another turn when each one
    // finishes, so the turn isn't over until they are done.
    let mut background = 0usize;
    // After the last result Claude Code should exit; if it lingers with nothing running,
    // it is stuck on something the app can't see, so stop it.
    let mut linger: Option<tokio::time::Instant> = None;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    // A resume's empty result, held back (see is_resume_echo) until the turn shows it goes
    // on; if nothing follows it (the CLI exits, or is silent for the grace time), it was
    // the turn's result after all.
    let mut held: Option<Value> = None;
    let mut grace: Option<tokio::time::Instant> = None;
    let mut seen_assistant = false;
    loop {
        // `settled`: a held result taken as the real one; `last`: the CLI has exited.
        let (mut v, settled, last) = tokio::select! {
            line = lines.next_line() => match line {
                Ok(Some(line)) => match serde_json::from_str::<Value>(&line) {
                    Ok(v) => (v, false, false),
                    Err(_) => continue,
                },
                _ => match held.take() {
                    Some(v) => (v, true, true),
                    None => break,
                },
            },
            _ = async { tokio::time::sleep_until(grace.unwrap()).await }, if grace.is_some() => {
                grace = None;
                match held.take() {
                    Some(v) => (v, true, false),
                    None => continue,
                }
            }
            line = async { inject.as_mut().unwrap().recv().await }, if inject.is_some() => {
                match (line, &writer) {
                    (Some(line), Some(w)) => { let _ = w.send(line); }
                    (None, _) => inject = None,
                    _ => {}
                }
                continue;
            }
            _ = async { tokio::time::sleep_until(linger.unwrap()).await }, if linger.is_some() => {
                kill_tree(pid);
                let _ = child.kill().await;
                break;
            }
            _ = cancel.changed() => {
                if *cancel.borrow() {
                    kill_tree(pid);
                    let _ = child.kill().await;
                    return Err(TurnError::Stopped(Box::new(std::mem::take(&mut out))));
                }
                continue;
            }
        };
        if let Some(sid) = v.get("session_id").and_then(Value::as_str) {
            out.session_id = Some(sid.to_string());
        }
        note_startup(&mut out, &v, spawned.elapsed());
        if !settled && resume.is_some() && !prompt.trim_start().starts_with('/') && out.results == 0 && !seen_assistant && is_resume_echo(&v) {
            // Resuming a session whose last turn was cut off, Claude Code first settles that
            // turn and reports an empty result, then runs the new prompt. It is not this
            // turn's end: keep taking messages, don't count or show it. Its running total is
            // the starting point for this turn's cost only when the app has none.
            if prior.is_none() {
                prior = Some(v.get("total_cost_usd").and_then(Value::as_f64).unwrap_or(0.0));
            }
            held = Some(v);
            grace = Some(tokio::time::Instant::now() + std::time::Duration::from_secs(120));
            continue;
        }
        if !settled {
            // Anything after it means the turn goes on.
            held = None;
            grace = None;
        }
        match v.get("type").and_then(Value::as_str) {
            Some("system") if v.get("subtype").and_then(Value::as_str) == Some("init") => {
                let src = v.get("apiKeySource").and_then(Value::as_str).unwrap_or("");
                out.key_source = if src.is_empty() || src == "none" { "Claude subscription".into() } else { src.into() };
            }
            Some("system") if v.get("subtype").and_then(Value::as_str) == Some("background_tasks_changed") => {
                background = v.get("tasks").and_then(Value::as_array).map_or(0, Vec::len);
            }
            Some("rate_limit_event") => {
                if v.pointer("/rate_limit_info/status").and_then(Value::as_str) == Some("rejected") {
                    out.limited = true;
                    out.resets_at = v.pointer("/rate_limit_info/resetsAt").and_then(Value::as_f64);
                }
            }
            Some("assistant") => {
                seen_assistant = true;
                if let Some(n) = context_tokens(&v) {
                    out.context_tokens = n;
                }
            }
            Some("result") => {
                got_result = true;
                out.results += 1;
                // A message that came in as the turn ended gets one more result.
                out.text = v.get("result").and_then(Value::as_str).unwrap_or("").to_string();
                out.is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                let total = v.get("total_cost_usd").and_then(Value::as_f64).unwrap_or(0.0);
                let turn = match prior {
                    Some(p) => (total - p).max(0.0),
                    None => estimate_turn_cost(&v, total),
                };
                prior = Some(total);
                out.cost_usd += turn;
                out.session_total = total;
                v["turn_cost_usd"] = serde_json::json!(turn);
                out.steps += v.get("num_turns").and_then(Value::as_u64).unwrap_or(0);
                out.duration_ms += v.get("duration_ms").and_then(Value::as_u64).unwrap_or(0);
                out.limited |= looks_limited(&v);
                if out.is_error && out.text.is_empty() {
                    let errs = v.get("errors").map(Value::to_string).unwrap_or_default();
                    out.text = format!("[{}] {errs}", v.get("subtype").and_then(Value::as_str).unwrap_or("error"));
                }
            }
            _ => {}
        }
        linger = None;
        if v.get("type").and_then(Value::as_str) == Some("result") && background == 0 {
            // Stop taking messages (senders fall back to the queue), but pass on
            // any that already arrived; Claude Code answers them before exiting.
            // While background commands run, keep taking them: the turn goes on.
            let mut more = false;
            if let Some(rx) = inject.as_mut() {
                rx.close();
                while let Ok(line) = rx.try_recv() {
                    more |= writer.as_ref().is_some_and(|w| w.send(line).is_ok());
                }
            }
            if !more {
                writer = None;
                linger = Some(tokio::time::Instant::now() + std::time::Duration::from_secs(30));
            }
        }
        on_line(&v);
        if v.get("type").and_then(Value::as_str) == Some("result") && looks_limited(&v) {
            // Out of usage: end the turn now, even with background commands still
            // running (each would only start another turn that hits the limit).
            // The app then continues the conversation once the limit resets.
            kill_tree(pid);
            let _ = child.kill().await;
            break;
        }
        if last {
            break;
        }
    }
    let _ = child.wait().await;
    let err_tail = stderr_task.await.unwrap_or_default();
    if !got_result {
        let msg = err_tail.trim();
        return Err(TurnError::Failed(if msg.is_empty() { "Claude Code exited without a result".into() } else { msg.to_string() }));
    }
    Ok(out)
}

/// Records when the CLI's first `system/init` and first `stream_event` came, `since` spawn.
fn note_startup(out: &mut TurnResult, v: &Value, since: std::time::Duration) {
    let ms = since.as_millis() as u64;
    match v.get("type").and_then(Value::as_str) {
        Some("system") if v.get("subtype").and_then(Value::as_str) == Some("init") => {
            out.init_ms.get_or_insert(ms);
        }
        Some("stream_event") => {
            out.first_event_ms.get_or_insert(ms);
        }
        _ => {}
    }
}

/// The last 1500 chars of the CLI's stderr, for the "failed:" notice. Redacted before the
/// cut: a cut through a secret would leave its end in clear.
fn stderr_tail(buf: &[u8]) -> String {
    crate::vault::redact_clip(&String::from_utf8_lossy(buf), crate::vault::Shape::AsIs, crate::vault::Cut::LastChars(1500)).0
}

/// A local turn costs nothing: the CLI prices it from its own table by model name, so force 0.
pub(crate) fn zero_local_cost(r: &mut TurnResult, url: &str) {
    r.cost_usd = 0.0;
    r.plan_cost = 0.0;
    // session_total stays: it is the CLI's running total, the next turn's starting point.
    r.key_source = format!("local ({})", url.trim().trim_end_matches('/'));
}

pub async fn run_turn(
    settings: &Settings,
    spec: &TurnSpec,
    cancel: &mut watch::Receiver<bool>,
    on_line: &mut (dyn FnMut(&Value) + Send),
) -> Result<TurnResult, TurnError> {
    if spec.backend == "local" {
        // Down means the turn fails; the orchestrator decides where the work goes next.
        // Never a silent move to the plan or API.
        local_preflight(settings).await.map_err(TurnError::Failed)?;
    }
    let first = if spec.backend == "auto" { "plan" } else { spec.backend.as_str() };
    let mut result = match run_once(settings, spec, &spec.prompt, first, spec.resume.as_deref(), cancel, on_line).await {
        Err(TurnError::Stopped(mut part)) if spec.backend == "local" => {
            zero_local_cost(&mut part, &settings.local_url);
            return Err(TurnError::Stopped(part));
        }
        r => r?,
    };
    if spec.backend == "local" {
        zero_local_cost(&mut result, &settings.local_url);
    }

    if spec.backend == "auto" && result.limited && !settings.api_key.trim().is_empty() {
        let retry_prompt = format!(
            "Your previous turn was cut off by a usage limit. Pick up where you left off and finish this request:\n\n{}",
            spec.prompt
        );
        let plain = TurnSpec { resume_at: None, images: spec.images.clone(), tools: spec.tools.clone(), disallowed: spec.disallowed.clone(), mcp_config: spec.mcp_config.clone(),
            prompt: spec.prompt.clone(), cwd: spec.cwd.clone(), resume: None, model: spec.model.clone(), effort: spec.effort.clone(),
            backend: spec.backend.clone(), local_level: spec.local_level.clone(), local_protect: spec.local_protect.clone(), append_system: spec.append_system.clone(), long_tool_calls: spec.long_tool_calls, fork_session: false,
            policy: spec.policy.clone(), env: spec.env.clone(), inject: None, prior_cost: Some(result.session_total), slim: spec.slim };
        let mut retry = match run_once(settings, &plain, &retry_prompt, "api", result.session_id.as_deref(), cancel, on_line).await {
            Err(TurnError::Stopped(mut part)) => {
                add_plan_part(&mut part, &result);
                return Err(TurnError::Stopped(part));
            }
            r => r?,
        };
        add_plan_part(&mut retry, &result);
        retry.notes.push("plan was rate-limited; finished on api".into());
        // The turn's start-up: both values from one process (each is timed from its own
        // spawn). The plan run's if it reached its first stream_event, else the retry's.
        if result.first_event_ms.is_some() {
            (retry.init_ms, retry.first_event_ms) = (result.init_ms, result.first_event_ms);
        }
        return Ok(retry);
    }
    Ok(result)
}

/// The empty result Claude Code sends first when it resumes a session whose last turn was cut
/// off (a stop, a crash): success, no text, no model round trip. Only meaningful as the first
/// line of that kind on a resumed process, before any assistant message (see run_once).
fn is_resume_echo(v: &Value) -> bool {
    v.get("type").and_then(Value::as_str) == Some("result")
        && v.get("subtype").and_then(Value::as_str) == Some("success")
        && v.get("is_error").and_then(Value::as_bool) != Some(true)
        && v.get("num_turns").and_then(Value::as_u64) == Some(0)
        && v.get("result").and_then(Value::as_str).unwrap_or("").is_empty()
}

/// An auto turn that went on to the API after the plan was limited also counts its plan part.
fn add_plan_part(retry: &mut TurnResult, plan: &TurnResult) {
    retry.plan_cost = plan.cost_usd;
    retry.cost_usd += plan.cost_usd;
    retry.steps += plan.steps;
    retry.duration_ms += plan.duration_ms;
    retry.results += plan.results;
}

#[cfg(test)]
mod zero_tests {
    #[test]
    fn local_cost_is_forced_to_zero() {
        let mut r = super::TurnResult { cost_usd: 0.42, plan_cost: 0.1, session_total: 3.0, ..Default::default() };
        super::zero_local_cost(&mut r, "http://127.0.0.1:8080/");
        assert_eq!((r.cost_usd, r.plan_cost), (0.0, 0.0));
        assert_eq!(r.session_total, 3.0, "the CLI's running total is kept");
        assert_eq!(r.key_source, "local (http://127.0.0.1:8080)");
    }
}

#[cfg(test)]
mod cut_tests {
    use crate::vault::tests::{add_secret, leak};

    /// The stderr tail keeps the last 1500 chars, so the cut falls inside a secret near
    /// the front: it's redacted before the cut, and no part of it is left.
    #[test]
    fn the_stderr_tail_redacts_before_the_cut() {
        let secret = "cut_stderr_Rq4Vn8Kd2Hx6";
        add_secret("CUT_STDERR", secret);
        for k in [6, 12, secret.len() - 1] {
            // The last 1500 chars start k bytes into the secret.
            let text = format!("xxxx{secret}{}", "y".repeat(1500 - (secret.len() - k)));
            let tail = super::stderr_tail(text.as_bytes());
            assert_eq!(leak(&tail, secret), None, "cut {k} bytes in: {}", &tail[..40]);
        }
    }
}

/// The local backend's routing: only a local turn gets the local server, plan/API turns
/// never do (even when the parent env or a business secret names one), and a local server
/// that is down fails the turn without running anything else. A fake CLI (a hidden .cmd
/// that prints its own env as the turn's result) and a fake loopback server; no model,
/// no network beyond 127.0.0.1, nothing on screen.
#[cfg(test)]
mod local_tests {
    use super::*;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const PARENT_URL: &str = "http://127.0.0.1:9/parent-env";
    const SECRET_URL: &str = "http://127.0.0.1:9/business-secret";

    /// The test process looks like the user's shell had a local server configured, and not
    /// like it runs inside Claude Code (whose own strip would hide a missing guard).
    fn parent_env() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            std::env::remove_var("CLAUDECODE");
            std::env::remove_var("CLAUDE_CODE_HOST_SESSION_ID");
            std::env::set_var("ANTHROPIC_BASE_URL", PARENT_URL);
            std::env::set_var("ANTHROPIC_AUTH_TOKEN", "parent-token");
            std::env::set_var("ANTHROPIC_API_KEY", "parent-key");
            std::env::set_var("CLAUDE_CODE_USE_BEDROCK", "1");
            std::env::set_var("ANTHROPIC_BEDROCK_BASE_URL", PARENT_URL);
            std::env::set_var("CLAUDE_CODE_API_BASE_URL", PARENT_URL);
            std::env::set_var("NO_PROXY", "parent-np");
            std::env::set_var("CLAUDE_CODE_MAX_CONTEXT_TOKENS", "999999");
            std::env::set_var("CLAUDE_CODE_AUTO_COMPACT_WINDOW", "999999");
            std::env::set_var("CLAUDE_CODE_MAX_OUTPUT_TOKENS", "64000");
        });
    }

    /// What the fake CLI prints: where its requests would go and with what.
    const SHOW: &str = "base=[%ANTHROPIC_BASE_URL%] tok=[%ANTHROPIC_AUTH_TOKEN%] attr=[%CLAUDE_CODE_ATTRIBUTION_HEADER%] model=[%ANTHROPIC_MODEL%] haiku=[%ANTHROPIC_DEFAULT_HAIKU_MODEL%] api=[%ANTHROPIC_API_KEY%] bed=[%CLAUDE_CODE_USE_BEDROCK%] bedurl=[%ANTHROPIC_BEDROCK_BASE_URL%] vtx=[%CLAUDE_CODE_USE_VERTEX%] apibase=[%CLAUDE_CODE_API_BASE_URL%] np=[%NO_PROXY%] biz=[%BIZ_TOKEN%] ctx=[%CLAUDE_CODE_MAX_CONTEXT_TOKENS%] acw=[%CLAUDE_CODE_AUTO_COMPACT_WINDOW%] out=[%CLAUDE_CODE_MAX_OUTPUT_TOKENS%]";

    /// A folder with a fake claude.cmd; `ran.txt` appears there when it runs a turn.
    fn fake_cli(tag: &str) -> PathBuf {
        fake_cli_with_help(tag, "--settings")
    }

    /// A fake claude.cmd whose `--help` prints `help`.
    fn fake_cli_with_help(tag: &str, help: &str) -> PathBuf {
        fake_cli_script(tag, help, &[
            "echo ran>\"%~dp0ran.txt\"".into(),
            format!("echo {{\"type\":\"result\",\"result\":\"{SHOW}\",\"is_error\":false,\"total_cost_usd\":0,\"num_turns\":1,\"duration_ms\":1}}"),
        ])
    }

    /// A fake claude.cmd that runs `body` for a turn (`--help` prints `help`).
    fn fake_cli_script(tag: &str, help: &str, body: &[String]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orch-local-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut script = vec!["@echo off".to_string(), "if \"%~1\"==\"--help\" (".into(), format!("  echo {help}"), "  exit /b 0".into(), ")".into()];
        script.extend_from_slice(body);
        std::fs::write(dir.join("claude.cmd"), script.join("\r\n") + "\r\n").unwrap();
        dir
    }

    /// A result line for the fake CLI to print.
    fn result_line(text: &str, num_turns: u32, cost: f64) -> String {
        format!("echo {{\"type\":\"result\",\"subtype\":\"success\",\"result\":\"{text}\",\"is_error\":false,\"total_cost_usd\":{cost},\"num_turns\":{num_turns},\"duration_ms\":1}}")
    }

    /// Run a turn on `dir`'s fake CLI (resumed or not); `send_after` passes a message in
    /// mid-turn after that delay. Returns the result and how many result lines the app saw.
    async fn run_fake(dir: &std::path::Path, resume: bool, prompt: &str, send_after: Option<u64>) -> (Result<TurnResult, String>, usize) {
        run_fake_from(dir, resume, prompt, send_after, None).await
    }

    /// `run_fake` with the session's known running total (the turn's cost starting point).
    async fn run_fake_from(dir: &std::path::Path, resume: bool, prompt: &str, send_after: Option<u64>, prior: Option<f64>) -> (Result<TurnResult, String>, usize) {
        let (tx, rx) = mpsc::unbounded_channel::<String>();
        let mut sp = spec(dir, "plan", "");
        sp.prompt = prompt.into();
        sp.resume = resume.then(|| "s1".to_string());
        sp.inject = Some(tokio::sync::Mutex::new(rx));
        sp.prior_cost = prior;
        if let Some(ms) = send_after {
            tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
                let _ = tx.send(user_line("one more thing", &[]));
            });
        }
        let (_stop, mut cancel) = watch::channel(false);
        let mut seen = 0usize;
        let s = settings(dir, &dead_url());
        let r = tokio::time::timeout(std::time::Duration::from_secs(60), run_turn(&s, &sp, &mut cancel, &mut |v| {
            if v["type"] == "result" {
                seen += 1;
            }
        }))
        .await
        .expect("the turn must not hang");
        (r.map_err(|e| match e { TurnError::Stopped(_) => "stopped".into(), TurnError::Failed(m) => m }), seen)
    }

    /// After a resume Claude Code may first send an empty result (it settled the cut-off last
    /// turn). That must not end the turn: a message sent after it still reaches the CLI, and
    /// only the real result is counted and shown.
    #[tokio::test]
    async fn a_resumes_empty_result_does_not_end_the_turn() {
        parent_env();
        let dir = fake_cli_script("resume-echo", "--settings", &[
            result_line("", 0, 0.0),
            "set /p a=".into(),
            "ping -n 4 127.0.0.1 >nul".into(),
            "set /p b=".into(),
            format!("if defined b ({}) else ({})", result_line("got the message", 2, 0.2), result_line("no message", 2, 0.2)),
        ]);
        let (r, seen) = run_fake(&dir, true, "continue", Some(1000)).await;
        let r = r.unwrap();
        assert_eq!(r.text, "got the message", "the message sent after the empty result was dropped");
        assert_eq!((r.results, r.steps, seen), (1, 2, 1), "the empty result is neither counted nor shown");
    }

    /// A known starting point is kept: the held result's total (0 here, a new process) must
    /// not replace it, or the whole session's cost would count as this turn's.
    #[tokio::test]
    async fn a_resumes_empty_result_keeps_a_known_cost_start() {
        parent_env();
        let dir = fake_cli_script("resume-prior", "--settings", &[result_line("", 0, 0.0), result_line("done", 1, 1.3)]);
        let (r, _) = run_fake_from(&dir, true, "continue", None, Some(1.0)).await;
        let r = r.unwrap();
        assert!((r.cost_usd - 0.3).abs() < 1e-9, "cost {}", r.cost_usd);
    }

    /// If nothing follows it (the CLI exits), the empty result was the turn's result after all.
    #[tokio::test]
    async fn a_resumes_empty_result_alone_still_ends_the_turn() {
        parent_env();
        let dir = fake_cli_script("resume-echo-only", "--settings", &[result_line("", 0, 0.0)]);
        let (r, seen) = run_fake(&dir, true, "continue", None).await;
        let r = r.unwrap();
        assert_eq!((r.text.as_str(), r.results, seen), ("", 1, 1));
    }

    /// The check is tight: a real short turn after a resume, an empty result on a fresh
    /// session, and a slash command's result all end the turn at once (the fake CLI exits
    /// only when the app closes its input).
    #[tokio::test]
    async fn other_results_still_end_the_turn_at_once() {
        parent_env();
        for (tag, resume, prompt, line) in [
            ("short", true, "hi", result_line("hi", 1, 0.1)),
            ("no-text", true, "hi", result_line("", 1, 0.1)),
            ("error", true, "hi", result_line("", 0, 0.0).replace("\"is_error\":false", "\"is_error\":true")),
            ("fresh", false, "hi", result_line("", 0, 0.0)),
            ("slash", true, "/compact", result_line("", 0, 0.0)),
        ] {
            let dir = fake_cli_script(&format!("ends-{tag}"), "--settings", &[line, "set /p a=".into(), "set /p b=".into()]);
            let t0 = std::time::Instant::now();
            let (r, seen) = run_fake(&dir, resume, prompt, None).await;
            assert!(r.is_ok(), "{tag}: {:?}", r.err());
            assert_eq!(seen, 1, "{tag}");
            assert!(t0.elapsed() < std::time::Duration::from_secs(20), "{tag}: held back ({:?})", t0.elapsed());
        }
    }

    /// A loopback server answering every request with `status`; returns its URL and hit count.
    fn fake_server(status: &'static str) -> (String, Arc<AtomicUsize>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://127.0.0.1:{}", l.local_addr().unwrap().port());
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                h.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 2048];
                let _ = s.read(&mut buf);
                let _ = write!(s, "HTTP/1.1 {status}\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            }
        });
        (url, hits)
    }

    /// A loopback port with nothing listening.
    fn dead_url() -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        format!("http://127.0.0.1:{port}")
    }

    fn settings(dir: &std::path::Path, local_url: &str) -> Settings {
        Settings {
            cli_path: dir.join("claude.cmd").to_string_lossy().into_owned(),
            api_key: "sk-test-not-a-key".into(),
            local_url: local_url.into(),
            local_models: vec!["tiny-model".into()],
            local_enabled: true,
            ..Default::default()
        }
    }

    fn spec(dir: &std::path::Path, backend: &str, model: &str) -> TurnSpec {
        TurnSpec {
            prompt: "hi".into(), cwd: dir.to_path_buf(), resume: None, model: model.into(), effort: String::new(), backend: backend.into(),
            local_level: Ok(1), local_protect: vec![], append_system: String::new(), tools: None, disallowed: vec![], mcp_config: None, long_tool_calls: false, images: vec![], resume_at: None,
            fork_session: false, policy: SessionPolicy::private("bypassPermissions", false, None), env: secrets(), inject: None, prior_cost: None, slim: false,
        }
    }

    /// Business secrets that try to pick the server, the key or the provider (in several
    /// letter cases), and one ordinary secret that must still get through.
    fn secrets() -> Vec<(String, String)> {
        [
            ("ANTHROPIC_BASE_URL", SECRET_URL), ("ANTHROPIC_AUTH_TOKEN", "biz-secret"), ("ANTHROPIC_API_KEY", "biz-key"),
            ("anthropic_auth_token", "biz-lower"), ("Anthropic_Api_Key", "biz-mixed"), ("Claude_Code_Use_Vertex", "1"),
            ("anthropic_bedrock_base_url", SECRET_URL), ("claude_code_api_base_url", SECRET_URL), ("no_proxy", "biz-np"),
            ("BIZ_TOKEN", "kept"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    async fn turn(s: &Settings, spec: &TurnSpec) -> Result<TurnResult, String> {
        let (_tx, mut rx) = watch::channel(false);
        run_turn(s, spec, &mut rx, &mut |_| {}).await.map_err(|e| match e {
            TurnError::Stopped(_) => "stopped".into(),
            TurnError::Failed(m) => m,
        })
    }

    #[tokio::test]
    async fn a_local_turn_goes_to_the_local_server_only() {
        parent_env();
        let dir = fake_cli("ok");
        let (url, hits) = fake_server("200 OK");
        let r = turn(&settings(&dir, &url), &spec(&dir, "local", "tiny-model")).await.unwrap();
        assert_eq!(
            r.text,
            format!("base=[{url}] tok=[local] attr=[0] model=[tiny-model] haiku=[tiny-model] api=[] bed=[] bedurl=[] vtx=[] apibase=[] np=[127.0.0.1,localhost,::1] biz=[kept] ctx=[32768] acw=[32768] out=[8192]")
        );
        assert_eq!(r.backend_used, "local");
        assert_eq!(r.cost_usd, 0.0);
        assert_eq!(r.key_source, format!("local ({url})"));
        assert!(hits.load(Ordering::SeqCst) >= 1, "preflight reached the server");
    }

    #[tokio::test]
    async fn plan_api_and_auto_turns_never_get_a_base_url_or_local_key() {
        parent_env();
        let (url, hits) = fake_server("200 OK");
        for backend in ["plan", "api", "auto"] {
            let dir = fake_cli(&format!("cloud-{backend}"));
            let r = turn(&settings(&dir, &url), &spec(&dir, backend, "")).await.unwrap();
            let api = if backend == "api" { "sk-test-not-a-key" } else { "" };
            assert_eq!(
                r.text,
                format!("base=[] tok=[] attr=[] model=[] haiku=[] api=[{api}] bed=[] bedurl=[] vtx=[] apibase=[] np=[biz-np] biz=[kept] ctx=[999999] acw=[999999] out=[64000]"),
                "{backend}"
            );
            assert_eq!(r.backend_used, if backend == "api" { "api" } else { "plan" });
        }
        assert_eq!(hits.load(Ordering::SeqCst), 0, "no cloud turn touched the local server");
    }

    /// A real turn through run_turn records spawn → init → first stream_event.
    #[tokio::test]
    async fn a_turn_records_its_startup_timing() {
        parent_env();
        let dir = std::env::temp_dir().join(format!("orch-local-timing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = [
            "@echo off",
            "if \"%~1\"==\"--help\" (",
            "  echo --settings",
            "  exit /b 0",
            ")",
            "echo {\"type\":\"system\",\"subtype\":\"init\",\"apiKeySource\":\"none\"}",
            "echo {\"type\":\"stream_event\",\"event\":{\"type\":\"message_start\"}}",
            "echo {\"type\":\"result\",\"result\":\"done\",\"is_error\":false,\"total_cost_usd\":0,\"num_turns\":1,\"duration_ms\":1}",
        ]
        .join("\r\n");
        std::fs::write(dir.join("claude.cmd"), script + "\r\n").unwrap();
        let (url, _) = fake_server("200 OK");
        let r = turn(&settings(&dir, &url), &spec(&dir, "plan", "")).await.unwrap();
        assert_eq!(r.text, "done");
        let (init, first) = (r.init_ms.expect("init seen"), r.first_event_ms.expect("stream_event seen"));
        assert!(init <= first, "init {init} ms before first event {first} ms");
        // A CLI that prints neither leaves both unset.
        let dir = fake_cli("timing-none");
        let r = turn(&settings(&dir, &url), &spec(&dir, "plan", "")).await.unwrap();
        assert_eq!((r.init_ms, r.first_event_ms), (None, None));
    }

    #[tokio::test]
    async fn a_local_server_that_is_down_fails_the_turn_with_no_fallback() {
        parent_env();
        let dir = fake_cli("down");
        let e = turn(&settings(&dir, &dead_url()), &spec(&dir, "local", "tiny-model")).await.err().expect("must fail");
        assert!(e.starts_with("local server not reachable at http://127.0.0.1:"), "{e}");
        assert!(!dir.join("ran.txt").exists(), "nothing ran on any other backend");
    }

    #[tokio::test]
    async fn a_local_server_that_is_not_ready_fails_the_turn() {
        parent_env();
        let dir = fake_cli("loading");
        let (url, hits) = fake_server("503 Service Unavailable");
        let e = turn(&settings(&dir, &url), &spec(&dir, "local", "tiny-model")).await.err().expect("must fail");
        assert_eq!(e, format!("local server at {url} is not ready (HTTP 503 on /health, HTTP 503 on /v1/models)"));
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(!dir.join("ran.txt").exists());
    }

    #[test]
    fn a_local_turn_needs_a_configured_model_and_a_loopback_url() {
        let dir = fake_cli("cfg");
        let mut tf = TempFile::default();
        let s = settings(&dir, "http://127.0.0.1:8080");
        let e = build_command(&s, &spec(&dir, "local", "other"), "local", None, &mut tf).err().unwrap();
        assert!(e.starts_with("local model must be one of tiny-model"), "{e}");
        let e = build_command(&s, &spec(&dir, "local", ""), "local", None, &mut tf).err().unwrap();
        assert!(e.starts_with("local model must be one of"), "{e}");
        let remote = settings(&dir, "http://192.168.1.5:8080");
        assert!(build_command(&remote, &spec(&dir, "local", "tiny-model"), "local", None, &mut tf).is_err());
        let off = Settings { local_enabled: false, ..s.clone() };
        let e = build_command(&off, &spec(&dir, "local", "tiny-model"), "local", None, &mut tf).err().unwrap();
        assert!(e.starts_with("local models are off"), "the master switch holds every local turn: {e}");
        let none = Settings { local_models: vec![], ..s };
        assert!(build_command(&none, &spec(&dir, "local", "tiny-model"), "local", None, &mut tf).is_err());
    }

    /// The env of the turn's --settings file (exactly one --settings).
    fn settings_env(s: &Settings, backend: &str, model: &str, tf: &mut TempFile) -> serde_json::Map<String, Value> {
        let dir = PathBuf::from(&s.cli_path).parent().unwrap().to_path_buf();
        let cmd = build_command(s, &spec(&dir, backend, model), backend, None, tf).unwrap();
        let args: Vec<String> = cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args.iter().filter(|a| *a == "--settings").count(), 1, "{backend}: {args:?}");
        let i = args.iter().position(|a| a == "--settings").unwrap();
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&args[i + 1]).unwrap()).unwrap();
        v["env"].as_object().unwrap().clone()
    }

    /// Every turn pins where its requests go in a --settings file, which beats the user's and
    /// the project's settings files (a thread with Edit can write the project's): the cloud
    /// URL or the local server, and every third-party provider off ("", since "0" still
    /// counts as on for the gateway).
    #[test]
    fn every_turn_pins_its_server_and_turns_providers_off_in_a_settings_file() {
        let dir = fake_cli("settings");
        let mut tf = TempFile::default();
        let s = settings(&dir, "http://localhost:8080/");
        let env = settings_env(&s, "local", "tiny-model", &mut tf);
        assert_eq!(env["ANTHROPIC_BASE_URL"], "http://localhost:8080");
        assert_eq!(env["ANTHROPIC_AUTH_TOKEN"], "local");
        assert_eq!(env["CLAUDE_CODE_ATTRIBUTION_HEADER"], "0");
        assert_eq!(env["ANTHROPIC_DEFAULT_OPUS_MODEL"], "tiny-model");
        assert_eq!(env["NO_PROXY"], "127.0.0.1,localhost,::1");
        for f in PROVIDER_FLAGS {
            assert_eq!(env[f], "", "local: {f}");
        }
        for backend in ["plan", "api", "auto"] {
            let env = settings_env(&s, backend, "", &mut tf);
            let mut want = serde_json::Map::new();
            want.insert("ANTHROPIC_BASE_URL".into(), "https://api.anthropic.com".into());
            for f in PROVIDER_FLAGS {
                want.insert(f.into(), "".into());
            }
            assert_eq!(env, want, "{backend}");
        }
        assert_eq!(PROVIDER_FLAGS.len(), 7);
    }

    /// A local turn's context window: the model's own setting, else the documented default,
    /// in the env and in the --settings file (so neither the parent env nor a settings file
    /// can widen it); output capped at min(8192, ctx/4). Plan and API turns leave the parent's
    /// values alone (the env-printing turn tests check they arrive).
    #[test]
    fn a_local_turn_carries_its_models_context_window() {
        parent_env();
        let dir = fake_cli("ctx");
        let mut tf = TempFile::default();
        let mut s = settings(&dir, "http://127.0.0.1:8080");
        let want = |ctx: &str, out: &str| [("CLAUDE_CODE_MAX_CONTEXT_TOKENS", ctx.to_string()), ("CLAUDE_CODE_AUTO_COMPACT_WINDOW", ctx.to_string()), ("CLAUDE_CODE_MAX_OUTPUT_TOKENS", out.to_string())];
        for (ctx, out) in [(None, "8192"), (Some(16384), "4096"), (Some(131072), "8192")] {
            s.local_context.clear();
            if let Some(c) = ctx {
                s.local_context.insert("tiny-model".into(), c);
            }
            let ctx = ctx.unwrap_or(crate::config::LOCAL_CONTEXT_DEFAULT).to_string();
            let env = settings_env(&s, "local", "tiny-model", &mut tf);
            let cmd = build_command(&s, &spec(&dir, "local", "tiny-model"), "local", None, &mut tf).unwrap();
            for (k, v) in want(&ctx, out) {
                assert_eq!(env[k], v.as_str(), "settings file: {k}");
                let got: Vec<_> = cmd.as_std().get_envs().filter(|(n, _)| *n == k).map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned())).collect();
                assert_eq!(got, vec![Some(v)], "env: {k}");
            }
        }
        assert_eq!(crate::config::LOCAL_CONTEXT_DEFAULT, 32768);
        for backend in ["plan", "api", "auto"] {
            let cmd = build_command(&s, &spec(&dir, backend, ""), backend, None, &mut tf).unwrap();
            for (k, _) in want("", "") {
                let touched: Vec<_> = cmd.as_std().get_envs().filter(|(n, _)| *n == k).collect();
                assert!(touched.is_empty(), "{backend} must pass the parent's {k} through: {touched:?}");
            }
        }
    }

    /// A CLI without --settings can't be pinned: every turn is refused, so the app can ask the
    /// user to update it (and nothing runs).
    #[tokio::test]
    async fn a_cli_without_settings_runs_no_turn() {
        parent_env();
        let dir = fake_cli_with_help("old", "--model");
        let (url, _) = fake_server("200 OK");
        for backend in ["plan", "api", "auto", "local"] {
            let e = turn(&settings(&dir, &url), &spec(&dir, backend, "tiny-model")).await.err().expect("must fail");
            assert!(e.starts_with(OLD_CLI), "{backend}: {e}");
        }
        assert!(!dir.join("ran.txt").exists());
    }

    /// A routing name in any letter case, and only those.
    #[test]
    fn routing_vars_are_matched_in_any_case() {
        for k in ["ANTHROPIC_BASE_URL", "anthropic_api_key", "Anthropic_Foundry_Base_Url", "CLAUDE_CODE_USE_BEDROCK", "claude_code_use_gateway", "Claude_Code_Api_Base_Url"] {
            assert!(is_routing_var(k), "{k}");
        }
        for k in ["BIZ_TOKEN", "CLAUDE_CODE_MAX_OUTPUT_TOKENS", "NO_PROXY", "MY_ANTHROPIC_KEY", "CLAUDE_CODE_USER"] {
            assert!(!is_routing_var(k), "{k}");
        }
    }

    /// LOW-3: the pinned provider flags and the routing-var rule agree on the known names.
    #[test]
    fn pinned_provider_flags_match_the_known_list() {
        const KNOWN_USE_FLAGS: [&str; 7] = [
            "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX", "CLAUDE_CODE_USE_FOUNDRY", "CLAUDE_CODE_USE_GATEWAY",
            "CLAUDE_CODE_USE_MANTLE", "CLAUDE_CODE_USE_ANTHROPIC_AWS", "CLAUDE_CODE_USE_ANTHROPIC_GOOGLE_CLOUD",
        ];
        for f in KNOWN_USE_FLAGS {
            assert!(is_routing_var(f), "{f} must be stripped");
            assert!(PROVIDER_FLAGS.contains(&f), "{f} must be pinned off");
        }
        for f in PROVIDER_FLAGS {
            assert!(KNOWN_USE_FLAGS.contains(&f), "{f} is pinned but not in the known list");
            assert!(is_routing_var(f), "{f} is pinned but not stripped");
        }
    }

    /// A fake claude.cmd; `--help` appends to help-count.txt and then runs `help_body`.
    fn counting_cli(tag: &str, help_body: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("orch-local-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let script = ["@echo off".to_string(), "echo x>>\"%~dp0help-count.txt\"".into(), help_body.to_string()].join("\r\n");
        std::fs::write(dir.join("claude.cmd"), script + "\r\n").unwrap();
        dir
    }

    fn help_runs(dir: &std::path::Path) -> usize {
        std::fs::read_to_string(dir.join("help-count.txt")).map(|s| s.lines().count()).unwrap_or(0)
    }

    /// LOW-1: only a "yes" is remembered; a failure is asked again; a changed file is re-checked;
    /// a hung --help is killed and counts as unsupported.
    #[test]
    fn the_help_check_caches_only_yes_and_rechecks_changes() {
        let long = std::time::Duration::from_secs(20);
        // Failure (no flag in the output) is not cached: the second call runs --help again.
        let dir = counting_cli("help-no", "echo --model");
        let exe = dir.join("claude.cmd");
        assert!(!supports_flag_within(&exe, "--settings", long));
        assert!(!supports_flag_within(&exe, "--settings", long));
        assert_eq!(help_runs(&dir), 2);
        // The CLI is "updated" to one that has the flag: found at once, then remembered.
        std::fs::write(&exe, "@echo off\r\necho x>>\"%~dp0help-count.txt\"\r\necho --settings\r\n").unwrap();
        assert!(supports_flag_within(&exe, "--settings", long));
        assert!(supports_flag_within(&exe, "--settings", long));
        assert_eq!(help_runs(&dir), 3, "a yes is cached");
        // A changed file (new size) is checked again, and a now-failing CLI is refused.
        std::fs::write(&exe, "@echo off\r\necho x>>\"%~dp0help-count.txt\"\r\necho --model other\r\n").unwrap();
        assert!(!supports_flag_within(&exe, "--settings", long));
        assert_eq!(help_runs(&dir), 4);
    }

    /// The startup precheck answers both turn checks with one --help, skips an unchanged
    /// file, and runs again when the CLI file changes (a stale yes is never trusted).
    #[test]
    fn the_startup_precheck_fills_the_cache_and_reruns_when_the_cli_changes() {
        let long = std::time::Duration::from_secs(20);
        let dir = counting_cli("pre-change", "echo --settings --system-prompt-snapshot");
        let exe = dir.join("claude.cmd");
        assert!(precheck_cli_within(&exe, long));
        assert_eq!(help_runs(&dir), 1);
        assert!(supports_flag_within(&exe, "--settings", long));
        assert!(supports_flag_within(&exe, "--system-prompt-snapshot", long));
        assert_eq!(help_runs(&dir), 1, "the turn's checks were answered by the precheck");
        assert!(!precheck_cli_within(&exe, long), "an unchanged CLI isn't checked again");
        assert_eq!(help_runs(&dir), 1);
        // An update that still has the flags: the precheck runs again.
        std::fs::write(&exe, "@echo off\r\necho x>>\"%~dp0help-count.txt\"\r\necho --settings --system-prompt-snapshot v2\r\n").unwrap();
        assert!(precheck_cli_within(&exe, long), "a changed CLI is checked again");
        assert_eq!(help_runs(&dir), 2);
        assert!(supports_flag_within(&exe, "--settings", long));
        assert_eq!(help_runs(&dir), 2);
        // An update that dropped them: the cached yes isn't trusted and the precheck finds no yes.
        std::fs::write(&exe, "@echo off\r\necho x>>\"%~dp0help-count.txt\"\r\necho --model only, an older CLI\r\n").unwrap();
        assert!(precheck_cli_within(&exe, long));
        assert_eq!(help_runs(&dir), 3);
        assert!(!supports_flag_within(&exe, "--settings", long), "refused, as without a precheck");
        assert_eq!(help_runs(&dir), 4, "a no is never cached: the turn asks again");
    }

    /// The startup check answers the optional flags too: the first slim turn runs no --help.
    #[test]
    fn the_startup_precheck_answers_the_optional_flags() {
        let long = std::time::Duration::from_secs(20);
        let dir = counting_cli("pre-opt", "echo --settings --system-prompt-snapshot --strict-mcp-config");
        let exe = dir.join("claude.cmd");
        assert!(precheck_cli_within(&exe, long));
        assert!(supports_optional_flag_within(&exe, "--strict-mcp-config", long));
        assert!(!supports_optional_flag_within(&exe, "--disable-slash-commands", long));
        assert!(!supports_optional_flag_within(&exe, "--exclude-dynamic-system-prompt-sections", long));
        assert_eq!(help_runs(&dir), 1, "no extra --help for the optional flags");
    }

    /// A same-size update is caught by its modified time alone.
    #[test]
    fn a_same_size_cli_update_is_rechecked_by_its_modified_time() {
        let long = std::time::Duration::from_secs(20);
        let dir = counting_cli("pre-mtime", "echo --settings --system-prompt-snapshot");
        let exe = dir.join("claude.cmd");
        let t0 = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        std::fs::File::options().write(true).open(&exe).unwrap().set_modified(t0).unwrap();
        assert!(precheck_cli_within(&exe, long));
        assert!(supports_flag_within(&exe, "--settings", long));
        assert_eq!(help_runs(&dir), 1);
        // Same length, flags gone, new modified time.
        let old = std::fs::read(&exe).unwrap();
        let new = String::from_utf8(old.clone()).unwrap().replace("--settings", "--zzzzzzzz");
        assert_eq!(new.len(), old.len());
        std::fs::write(&exe, new).unwrap();
        std::fs::File::options().write(true).open(&exe).unwrap().set_modified(t0 + std::time::Duration::from_secs(60)).unwrap();
        assert!(precheck_cli_within(&exe, long), "the precheck runs again");
        assert!(!supports_flag_within(&exe, "--settings", long), "a stale yes was trusted");
        assert_eq!(help_runs(&dir), 3);
    }

    /// A failed precheck (timed out, or no flags listed) records nothing: the turn's own check
    /// runs as it does today, and an unknown answer still refuses the flag.
    #[test]
    fn a_failed_precheck_keeps_todays_fail_closed_check() {
        let long = std::time::Duration::from_secs(20);
        // Timed out: nothing is cached, so the turn runs --help itself and gets its real answer.
        let dir = counting_cli("pre-timeout", "ping -n 3 127.0.0.1 >nul\r\necho --settings");
        let exe = dir.join("claude.cmd");
        assert!(precheck_cli_within(&exe, std::time::Duration::from_millis(1)));
        assert!(!cached_yes(&exe, "--settings", &cli_stamp(&exe)), "a timed-out precheck cached a yes");
        // The same unchanged file is tried again on the next pass (a failure isn't "checked").
        assert!(precheck_cli_within(&exe, long), "a timed-out precheck is retried");
        assert!(cached_yes(&exe, "--settings", &cli_stamp(&exe)));
        assert!(supports_flag_within(&exe, "--settings", long));
        // Not listed: the turn still refuses the flag after asking again.
        let dir = counting_cli("pre-no", "echo --model");
        let exe = dir.join("claude.cmd");
        assert!(precheck_cli_within(&exe, long));
        assert!(!supports_flag_within(&exe, "--settings", long));
        assert_eq!(help_runs(&dir), 2);
        // A missing CLI: nothing runs, nothing is cached.
        assert!(!precheck_cli_within(&dir.join("missing.cmd"), long));
    }

    /// Spawn → system/init → first stream_event: each kept once (the first), absent if not seen.
    #[test]
    fn startup_timing_keeps_the_first_init_and_stream_event() {
        let ms = std::time::Duration::from_millis;
        let mut out = TurnResult::default();
        note_startup(&mut out, &serde_json::json!({"type": "system", "subtype": "hook_started"}), ms(5));
        assert_eq!((out.init_ms, out.first_event_ms), (None, None));
        note_startup(&mut out, &serde_json::json!({"type": "system", "subtype": "init"}), ms(120));
        note_startup(&mut out, &serde_json::json!({"type": "stream_event", "event": {}}), ms(900));
        note_startup(&mut out, &serde_json::json!({"type": "system", "subtype": "init"}), ms(1500));
        note_startup(&mut out, &serde_json::json!({"type": "stream_event", "event": {}}), ms(1600));
        assert_eq!((out.init_ms, out.first_event_ms), (Some(120), Some(900)));
    }

    /// The turn record carries the timing, and a record saved before the fields existed loads.
    #[test]
    fn turn_records_store_startup_timing_and_old_ones_still_load() {
        let r = crate::store::EffRecord { init_ms: Some(120), first_event_ms: Some(900), ..Default::default() };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!((v["init_ms"].as_u64(), v["first_event_ms"].as_u64()), (Some(120), Some(900)));
        let back: crate::store::EffRecord = serde_json::from_value(v).unwrap();
        assert_eq!((back.init_ms, back.first_event_ms), (Some(120), Some(900)));
        let old: crate::store::EffRecord =
            serde_json::from_str(r#"{"ts":1.0,"workspace":"w","thread":"t","steps":3,"duration_ms":40,"ok":true,"backend":"plan"}"#).unwrap();
        assert_eq!((old.init_ms, old.first_event_ms, old.steps), (None, None, 3));
    }

    /// None if the query itself failed (so callers never mistake a failure for "none running").
    fn ping_pids(needle: &str) -> Option<Vec<u32>> {
        use std::os::windows::process::CommandExt;
        let q = format!("Get-CimInstance Win32_Process | Where-Object {{ $_.CommandLine -like '*{needle} *' -and $_.Name -eq 'PING.EXE' }} | ForEach-Object {{ $_.ProcessId }}");
        let o = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", &q])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()?;
        if !o.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect())
    }

    /// Kills this test's own PING.EXE processes (matched by its per-run needle) even if an assert fails.
    struct PingGuard(String);
    impl Drop for PingGuard {
        fn drop(&mut self) {
            for pid in ping_pids(&self.0).unwrap_or_default() {
                kill_tree(pid);
            }
        }
    }

    /// Polls up to ~5 s for no PING.EXE with `needle` to remain.
    fn gone(needle: &str) -> bool {
        for _ in 0..25 {
            if ping_pids(needle).is_some_and(|v| v.is_empty()) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        false
    }

    #[test]
    fn a_hung_help_check_times_out_and_kills_its_children() {
        // Per-run needle, so parallel runs and leftovers cannot affect the count.
        let needle = format!("-n {}", 100_000 + std::process::id());
        let _guard = PingGuard(needle.clone());
        // The script's own long-lived child (a stand-in for node under an npm shim).
        let dir = counting_cli("help-hang", &format!("ping {needle} 127.0.0.1 >nul\r\necho --settings"));
        let exe = dir.join("claude.cmd");
        let started = std::time::Instant::now();
        assert!(!supports_flag_within(&exe, "--settings", std::time::Duration::from_secs(2)));
        assert!(started.elapsed() < std::time::Duration::from_secs(10));
        assert_eq!(help_runs(&dir), 1);
        assert!(gone(&needle), "the grandchild must be gone");
        // Not cached: asked again.
        assert!(!supports_flag_within(&exe, "--settings", std::time::Duration::from_secs(2)));
        assert_eq!(help_runs(&dir), 2);
        assert!(gone(&needle));
    }

    /// LOW-1: an IPv6 loopback server gets a bracketed Host header.
    #[tokio::test]
    async fn the_preflight_brackets_an_ipv6_host() {
        let l = std::net::TcpListener::bind("[::1]:0").expect("IPv6 loopback");
        let port = l.local_addr().unwrap().port();
        let seen = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = s.read(&mut buf).unwrap();
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            String::from_utf8_lossy(&buf[..n]).into_owned()
        });
        assert_eq!(http_status("::1", port, "/health", "t").await.unwrap(), 200);
        assert!(seen.join().unwrap().contains(&format!("\r\nHost: [::1]:{port}\r\n")));
    }
    fn args_of(cmd: &Command) -> Vec<String> {
        cmd.as_std().get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    fn flag<'a>(args: &'a [String], f: &str) -> Option<&'a str> {
        args.iter().position(|a| a == f).map(|i| args[i + 1].as_str())
    }

    const OPTIONAL_HELP: &str = "--settings --system-prompt-snapshot --disable-slash-commands --strict-mcp-config --exclude-dynamic-system-prompt-sections";

    fn cloud_args(dir: &std::path::Path, sp: TurnSpec) -> Vec<String> {
        let s = settings(dir, "http://127.0.0.1:8080");
        args_of(&build_command(&s, &sp, "plan", None, &mut TempFile::default()).unwrap())
    }

    /// Slice B: a slim turn drops skills and the user's other MCP servers, but keeps the
    /// settings sources (guard hooks and plugins still load) and never uses bare/safe mode.
    #[test]
    fn a_slim_turn_adds_the_slim_flags_and_keeps_the_hook_sources() {
        let dir = fake_cli_with_help("slim-on", OPTIONAL_HELP);
        let slim = cloud_args(&dir, TurnSpec { slim: true, ..spec(&dir, "plan", "") });
        assert!(slim.contains(&"--disable-slash-commands".to_string()), "{slim:?}");
        assert_eq!(slim.iter().filter(|a| *a == "--strict-mcp-config").count(), 1, "{slim:?}");
        let sources: Vec<_> = slim.iter().filter(|a| a.starts_with("--setting-sources")).collect();
        assert_eq!(sources, ["--setting-sources=user,project,local"], "{slim:?}");
        for banned in ["--bare", "--safe-mode"] {
            assert!(!slim.contains(&banned.to_string()), "{banned}");
        }
        let plain = cloud_args(&dir, spec(&dir, "plan", ""));
        assert!(!plain.contains(&"--disable-slash-commands".to_string()) && !plain.contains(&"--strict-mcp-config".to_string()), "{plain:?}");
        // strict_mcp already set: still one flag.
        let both = cloud_args(&dir, TurnSpec { slim: true, policy: SessionPolicy::private("bypassPermissions", true, None), ..spec(&dir, "plan", "") });
        assert_eq!(both.iter().filter(|a| *a == "--strict-mcp-config").count(), 1);
    }

    /// A slim turn in a shared workspace: the shared policy alone decides the containment
    /// (manual mode, no setting sources, one --strict-mcp-config); slim adds no second flag.
    #[test]
    fn a_slim_shared_turn_keeps_one_strict_mcp_flag_and_the_shared_policy() {
        use crate::policy::pathrule::Scope;
        use crate::policy::session::{SharedSession, SHARED_MODE};
        let dir = fake_cli_with_help("slim-shared", OPTIONAL_HELP);
        let policy = SessionPolicy {
            permission_mode: SHARED_MODE.into(),
            strict_mcp: false,
            local_settings_dir: None,
            shared: Some(SharedSession { scope: Scope { root: dir.clone(), read_deny: vec![] }, closure: vec![], context: String::new(), epoch: 1 }),
        };
        let a = cloud_args(&dir, TurnSpec { slim: true, policy, mcp_config: Some("{\"mcpServers\":{}}".into()), ..spec(&dir, "plan", "") });
        assert_eq!(a.iter().filter(|x| *x == "--strict-mcp-config").count(), 1, "{a:?}");
        assert_eq!(a.iter().filter(|x| x.starts_with("--setting-sources")).collect::<Vec<_>>(), ["--setting-sources="], "{a:?}");
        assert_eq!(flag(&a, "--permission-mode"), Some(SHARED_MODE), "{a:?}");
        assert!(a.contains(&"--disable-slash-commands".to_string()), "slim still drops skills: {a:?}");
    }

    /// An older CLI without the flags gets a normal turn (no refusal, no unknown flag).
    #[test]
    fn a_slim_turn_skips_flags_an_old_cli_lacks() {
        let dir = fake_cli_with_help("slim-old", "--settings --system-prompt-snapshot");
        let a = cloud_args(&dir, TurnSpec { slim: true, append_system: "x".into(), ..spec(&dir, "plan", "") });
        for f in ["--disable-slash-commands", "--strict-mcp-config", "--exclude-dynamic-system-prompt-sections"] {
            assert!(!a.contains(&f.to_string()), "{f} sent to a CLI without it");
        }
    }

    /// Slice D: with an appended system prompt and CLI support, the dynamic sections move out.
    #[test]
    fn the_dynamic_sections_flag_needs_an_append_and_support() {
        let f = "--exclude-dynamic-system-prompt-sections".to_string();
        let dir = fake_cli_with_help("dyn-on", OPTIONAL_HELP);
        assert!(cloud_args(&dir, TurnSpec { append_system: "x".into(), ..spec(&dir, "plan", "") }).contains(&f));
        assert!(!cloud_args(&dir, spec(&dir, "plan", "")).contains(&f), "no append: the flag is ignored by the CLI, so not sent");
        let old = fake_cli_with_help("dyn-old", "--settings --system-prompt-snapshot");
        assert!(!cloud_args(&old, TurnSpec { append_system: "x".into(), ..spec(&old, "plan", "") }).contains(&f));
    }

    /// An optional flag's "no" is remembered per CLI stamp: an old CLI runs --help once over
    /// three turns, a changed file asks again, an empty (failed) --help is never remembered.
    #[test]
    fn the_optional_flag_check_caches_no_too() {
        let long = std::time::Duration::from_secs(20);
        let dir = counting_cli("opt-no", "echo --model");
        let exe = dir.join("claude.cmd");
        for _ in 0..3 {
            assert!(!supports_optional_flag_within(&exe, "--disable-slash-commands", long));
        }
        assert_eq!(help_runs(&dir), 1, "a no is cached");
        std::fs::write(&exe, "@echo off\r\necho x>>\"%~dp0help-count.txt\"\r\necho --disable-slash-commands\r\n").unwrap();
        assert!(supports_optional_flag_within(&exe, "--disable-slash-commands", long), "an update is re-checked");
        assert!(supports_optional_flag_within(&exe, "--disable-slash-commands", long));
        assert_eq!(help_runs(&dir), 2);
        // Empty output (a failure): asked again each time.
        let dir = counting_cli("opt-empty", "rem nothing");
        let exe = dir.join("claude.cmd");
        assert!(!supports_optional_flag_within(&exe, "--strict-mcp-config", long));
        assert!(!supports_optional_flag_within(&exe, "--strict-mcp-config", long));
        assert_eq!(help_runs(&dir), 2, "a failed --help is not remembered");
        // The safety flags keep their yes-only cache.
        let dir = counting_cli("opt-safety", "echo --model");
        let exe = dir.join("claude.cmd");
        assert!(!supports_flag_within(&exe, "--settings", long));
        assert!(!supports_flag_within(&exe, "--settings", long));
        assert_eq!(help_runs(&dir), 2);
    }

    /// W2a: a role sets a cloud turn's --tools and adds to its deny list; on a local turn the
    /// level still picks --tools (a role never widens it) and the role's deny list is added.
    #[test]
    fn a_role_narrows_tools_and_never_widens_a_local_level() {
        let dir = fake_cli("roles");
        crate::local_ai::fake_worktree(&dir);
        let s = settings(&dir, "http://127.0.0.1:8080");
        let run = |backend: &str, level: u8, role: Option<&str>| {
            let (tools, disallowed) = crate::roles::turn_tools(role.map(|r| crate::roles::lookup(r).unwrap()), false);
            let sp = TurnSpec { local_level: Ok(level), tools, disallowed, ..spec(&dir, backend, "tiny-model") };
            args_of(&build_command(&s, &sp, backend, None, &mut TempFile::default()).unwrap())
        };
        let plain = run("plan", 0, None);
        assert_eq!(flag(&plain, "--tools"), None, "no role: all tools, as today");
        let base = flag(&plain, "--disallowedTools").unwrap();
        let rv = run("plan", 0, Some("reviewer"));
        let (tools, deny) = (flag(&rv, "--tools").unwrap(), flag(&rv, "--disallowedTools").unwrap());
        for t in ["Edit", "Write", "NotebookEdit", "MultiEdit"] {
            assert!(!tools.split(',').any(|x| x == t), "a reviewer is never given {t}: {tools}");
            assert!(deny.split(',').any(|x| x == t), "a reviewer's turn denies {t}: {deny}");
        }
        assert!(deny.starts_with(base), "the app's own deny list stays: {deny}");
        for r in &crate::roles::ROLES {
            let a1 = run("local", 1, Some(r.name));
            assert_eq!(flag(&a1, "--tools"), Some("Read,Glob,Grep"), "{}: L1 stays read-only", r.name);
            let a2 = run("local", 2, Some(r.name));
            assert_eq!(flag(&a2, "--tools"), Some("Read,Glob,Grep,Edit,Write"), "{}: never more than L2 grants", r.name);
            let deny = flag(&a2, "--disallowedTools").unwrap();
            for d in r.disallowed.iter().copied().chain(crate::local_ai::local_deny_rules().iter().map(String::as_str)) {
                assert!(deny.split(',').any(|x| x == d), "{}: {d} denied: {deny}", r.name);
            }
        }
    }

    /// The level alone picks a local turn's tools, mode and Bash allowlist: whatever the
    /// thread's own permission says (bypass included) and whatever tools the caller asked for.
    #[test]
    fn a_local_turns_level_sets_its_tools_mode_and_allowlist() {
        let dir = fake_cli("ladder");
        // An L2+ turn needs its own linked worktree.
        crate::local_ai::fake_worktree(&dir);
        let mut tf = TempFile::default();
        let s = Settings { local_bash_allow: vec!["cargo test".into(), "rg".into()], ..settings(&dir, "http://127.0.0.1:8080") };
        let run = |level: u8| {
            let sp = TurnSpec { local_level: Ok(level), policy: SessionPolicy::private("bypassPermissions", false, None), tools: Some("Read,Bash,WebFetch".into()), ..spec(&dir, "local", "tiny-model") };
            args_of(&build_command(&s, &sp, "local", None, &mut TempFile::default()).unwrap())
        };
        let a1 = run(1);
        assert_eq!((flag(&a1, "--tools"), flag(&a1, "--permission-mode")), (Some("Read,Glob,Grep"), Some("manual")));
        assert_eq!(flag(&a1, "--allowedTools"), None);
        let a2 = run(2);
        assert_eq!((flag(&a2, "--tools"), flag(&a2, "--permission-mode")), (Some("Read,Glob,Grep,Edit,Write"), Some("manual")));
        assert_eq!(flag(&a2, "--allowedTools"), None);
        let a3 = run(3);
        assert_eq!((flag(&a3, "--tools"), flag(&a3, "--permission-mode")), (Some("Read,Glob,Grep,Edit,Write,Bash"), Some("manual")));
        assert_eq!(flag(&a3, "--allowedTools"), Some("Bash(cargo test:*),Bash(rg:*)"));
        for a in [&a1, &a2, &a3] {
            assert!(!a.iter().any(|x| x == "bypassPermissions"), "never bypass for local");
            assert!(a.iter().any(|x| x == "--strict-mcp-config"), "only the app's MCP server for local");
            let deny = flag(a, "--disallowedTools").unwrap();
            for d in crate::local_ai::local_deny_rules() {
                assert!(deny.split(',').any(|x| x == d), "{d} denied: {deny}");
            }
            for d in ["Write(**/.claude/**)", "Edit(.claude/**)", "Write(**/.mcp.json)", "Edit(.mcp.json)", "Bash(git push:*)"] {
                assert!(deny.split(',').any(|x| x == d), "{d} denied: {deny}");
            }
        }
        // Hook scripts the settings run (local_protect) are denied to every edit tool.
        let sp = TurnSpec { local_level: Ok(2), local_protect: vec![dir.join("tools").join("hook.py")], ..spec(&dir, "local", "tiny-model") };
        let ah = args_of(&build_command(&s, &sp, "local", None, &mut tf).unwrap());
        let deny = flag(&ah, "--disallowedTools").unwrap();
        for t in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
            assert!(deny.split(',').any(|x| x == format!("{t}(tools/hook.py)")), "{t}: {deny}");
        }
        // A cloud turn keeps its own tools and mode, and no local deny list.
        let plan = TurnSpec { local_level: Ok(3), policy: SessionPolicy::private("bypassPermissions", false, None), tools: Some("Read,Bash".into()), ..spec(&dir, "plan", "") };
        let ap = args_of(&build_command(&s, &plan, "plan", None, &mut tf).unwrap());
        assert_eq!((flag(&ap, "--tools"), flag(&ap, "--permission-mode")), (Some("Read,Bash"), Some("bypassPermissions")));
        assert!(!flag(&ap, "--disallowedTools").unwrap().contains("WebFetch"));
        assert!(!ap.iter().any(|x| x == "--strict-mcp-config"), "a cloud turn keeps the user's MCP servers");
    }

    /// The local AI setup thread's spec (tool allowlist + deny rules) reaches the CLI on a
    /// cloud turn: --tools is exactly the allowlist, --disallowedTools has the denies. A turn
    /// without them gets neither.
    #[test]
    fn setup_deny_rules_reach_the_cli() {
        let dir = fake_cli("xdeny");
        let s = settings(&dir, "http://127.0.0.1:8080");
        let mut tf = TempFile::default();
        let rules: Vec<String> = crate::local_setup::SETUP_DENY.map(String::from).to_vec();
        let sp = TurnSpec {
            policy: SessionPolicy::private("manual", true, None), tools: Some(crate::local_setup::SETUP_TOOLS.into()), disallowed: rules.clone(),
            mcp_config: Some(r#"{"mcpServers":{"app":{"type":"http","url":"http://127.0.0.1:1/mcp/x"}}}"#.into()), ..spec(&dir, "plan", "")
        };
        let a = args_of(&build_command(&s, &sp, "plan", None, &mut tf).unwrap());
        assert_eq!(flag(&a, "--tools"), Some(crate::local_setup::SETUP_TOOLS));
        // Only the app's MCP server, passed explicitly.
        assert!(a.iter().any(|x| x == "--strict-mcp-config") && flag(&a, "--mcp-config").is_some(), "{a:?}");
        let deny: Vec<String> = flag(&a, "--disallowedTools").unwrap().split(',').map(str::to_string).collect();
        for r in &rules {
            assert!(deny.contains(r), "{r} missing from {deny:?}");
        }
        assert_eq!(flag(&a, "--permission-mode"), Some("manual"));
        let plain = args_of(&build_command(&s, &spec(&dir, "plan", ""), "plan", None, &mut tf).unwrap());
        let deny = flag(&plain, "--disallowedTools").unwrap();
        assert!(!deny.split(',').any(|x| x == "Bash" || x == "Monitor") && flag(&plain, "--tools").is_none(), "{deny}");
        assert!(!plain.iter().any(|x| x == "--strict-mcp-config"), "a cloud turn keeps the user's MCP servers");
    }

    /// A plan run that reached its first stream_event before its usage limit keeps its own
    /// timing pair on the api retry (the slow plan run's, not the quick retry's).
    #[tokio::test]
    async fn the_api_retry_keeps_the_plan_runs_timing_when_it_streamed() {
        let dir = fake_cli("retry-timing");
        let script = "@echo off\r\n\
            if \"%~1\"==\"--help\" ( echo --settings & exit /b 0 )\r\n\
            if not exist \"%~dp0limited.flag\" (\r\n\
            echo x> \"%~dp0limited.flag\"\r\n\
            ping -n 3 127.0.0.1 >nul\r\n\
            echo {\"type\":\"system\",\"subtype\":\"init\"}\r\n\
            echo {\"type\":\"stream_event\",\"event\":{}}\r\n\
            echo {\"type\":\"result\",\"is_error\":true,\"api_error_status\":429,\"result\":\"You have hit your usage limit, resets 3pm\"}\r\n\
            exit /b 1\r\n\
            )\r\n\
            echo {\"type\":\"system\",\"subtype\":\"init\"}\r\n\
            echo {\"type\":\"stream_event\",\"event\":{}}\r\n\
            echo {\"type\":\"result\",\"is_error\":false,\"result\":\"done\",\"total_cost_usd\":0,\"num_turns\":1,\"duration_ms\":1}\r\n";
        std::fs::write(dir.join("claude.cmd"), script).unwrap();
        let r = turn(&settings(&dir, "http://127.0.0.1:8080"), &spec(&dir, "auto", "")).await.unwrap();
        assert!(r.notes.iter().any(|n| n.contains("finished on api")), "{:?}", r.notes);
        let (init, first) = (r.init_ms.expect("init"), r.first_event_ms.expect("first event"));
        assert!(init >= 1500 && init <= first, "not the plan run's pair: init {init} ms, first event {first} ms");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plan turn cut off by a usage limit finishes on the API: the retry keeps the turn's
    /// --strict-mcp-config, its --tools allowlist and its deny rules (the setup thread's spec).
    #[tokio::test]
    async fn the_api_retry_keeps_strict_mcp_tools_and_denies() {
        let dir = fake_cli("retry");
        // First turn: a usage limit. Every later one succeeds. Each turn's args go on a line of args.log.
        let script = "@echo off\r\n\
            if \"%~1\"==\"--help\" ( echo --settings & exit /b 0 )\r\n\
            echo %*>> \"%~dp0args.log\"\r\n\
            if not exist \"%~dp0limited.flag\" (\r\n\
            echo x> \"%~dp0limited.flag\"\r\n\
            ping -n 3 127.0.0.1 >nul\r\n\
            echo {\"type\":\"system\",\"subtype\":\"init\"}\r\n\
            echo {\"type\":\"result\",\"is_error\":true,\"api_error_status\":429,\"result\":\"You have hit your usage limit, resets 3pm\"}\r\n\
            exit /b 1\r\n\
            )\r\n\
            echo {\"type\":\"system\",\"subtype\":\"init\"}\r\n\
            echo {\"type\":\"stream_event\",\"event\":{}}\r\n\
            echo {\"type\":\"result\",\"is_error\":false,\"result\":\"done\",\"total_cost_usd\":0,\"num_turns\":1,\"duration_ms\":1}\r\n";
        std::fs::write(dir.join("claude.cmd"), script).unwrap();
        let s = settings(&dir, "http://127.0.0.1:8080");
        let rules: Vec<String> = crate::local_setup::SETUP_DENY.map(String::from).to_vec();
        let sp = TurnSpec {
            policy: SessionPolicy::private("manual", true, None), tools: Some(crate::local_setup::SETUP_TOOLS.into()), disallowed: rules.clone(),
            mcp_config: Some(r#"{"mcpServers":{"app":{"type":"http","url":"http://127.0.0.1:1/mcp/x"}}}"#.into()), ..spec(&dir, "auto", "")
        };
        let r = turn(&s, &sp).await.unwrap();
        assert!(r.notes.iter().any(|n| n.contains("finished on api")), "{:?}", r.notes);
        // The plan run saw init (after ~2 s) but no stream_event; the api retry answered at
        // once: both values come from the retry, so they are in order and init is quick.
        let (init, first) = (r.init_ms.expect("init"), r.first_event_ms.expect("first event"));
        assert!(init <= first && init < 1500, "pair mixed across runs: init {init} ms, first event {first} ms");
        let log = std::fs::read_to_string(dir.join("args.log")).unwrap();
        let runs: Vec<Vec<&str>> = log.lines().map(|l| l.split_whitespace().map(|a| a.trim_matches('"')).collect()).collect();
        assert_eq!(runs.len(), 2, "a plan turn and its api retry: {log}");
        for a in &runs {
            assert!(a.contains(&"--strict-mcp-config") && a.contains(&"--mcp-config"), "{a:?}");
            let at = |f: &str| a.iter().position(|x| *x == f).map(|i| a[i + 1]);
            assert_eq!(at("--tools"), Some(crate::local_setup::SETUP_TOOLS));
            let deny: Vec<&str> = at("--disallowedTools").unwrap().split(',').collect();
            for d in &rules {
                assert!(deny.contains(&d.as_str()), "{d} missing from {deny:?}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_local_turn_refused_by_the_ladder_never_builds() {
        let dir = fake_cli("refused");
        let mut tf = TempFile::default();
        let s = settings(&dir, "http://127.0.0.1:8080");
        let sp = TurnSpec { local_level: Err("never runs on a local model".into()), ..spec(&dir, "local", "tiny-model") };
        assert_eq!(build_command(&s, &sp, "local", None, &mut tf).err().unwrap(), "never runs on a local model");
        // L0 never builds; L2+ outside a linked worktree never builds (the fake CLI's folder is a plain one).
        for level in [0u8, 2, 3] {
            let sp = TurnSpec { local_level: Ok(level), ..spec(&dir, "local", "tiny-model") };
            assert!(build_command(&s, &sp, "local", None, &mut tf).is_err(), "L{level}");
        }
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        let sp = TurnSpec { local_level: Ok(2), ..spec(&dir, "local", "tiny-model") };
        assert!(build_command(&s, &sp, "local", None, &mut tf).err().unwrap().contains("main git tree"));
        let sp = TurnSpec { local_level: Ok(1), ..spec(&dir, "local", "tiny-model") };
        assert!(build_command(&s, &sp, "local", None, &mut tf).is_ok(), "L1 reads anywhere");
    }

    /// The app-owned settings mode (§5.4): a local turn loads no user, project or local settings
    /// (`--setting-sources=`) and exactly one `--settings`, the app's file outside the worktree
    /// with `permissions` pinned and no command settings. Cloud turns (the plan→API retry's
    /// "api" included) and a local turn without the mode keep the usual settings.
    #[tokio::test]
    async fn local_turns_load_only_the_app_owned_settings_and_cloud_turns_are_unchanged() {
        parent_env();
        let dir = fake_cli("appsettings");
        let app_dir = std::env::temp_dir().join(format!("orch-appsettings-{}-{:08x}", std::process::id(), rand::random::<u32>()));
        let (url, _hits) = fake_server("200 OK");
        let s = Settings { api_key: "k".into(), ..settings(&dir, &url) };
        let with = |backend: &str, model: &str| TurnSpec { policy: SessionPolicy::private("bypassPermissions", false, Some(app_dir.clone())), ..spec(&dir, backend, model) };
        let mut tf = TempFile::default();
        let a = args_of(&build_command(&s, &with("local", "tiny-model"), "local", None, &mut tf).unwrap());
        assert_eq!(a.iter().filter(|x| x.starts_with("--setting-sources")).collect::<Vec<_>>(), ["--setting-sources="], "{a:?}");
        assert_eq!(a.iter().filter(|x| *x == "--settings").count(), 1, "{a:?}");
        let p = PathBuf::from(flag(&a, "--settings").unwrap());
        assert_eq!(p.parent(), Some(app_dir.as_path()), "the app's folder, outside the worktree");
        let v: Value = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(v["permissions"], serde_json::json!({"allow": [], "additionalDirectories": [], "disableBypassPermissionsMode": "disable"}));
        assert_eq!(v["env"]["ANTHROPIC_BASE_URL"], url.as_str(), "the env pin is in the same file");
        let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort();
        assert_eq!(keys, ["env", "permissions"], "no hooks, statusLine, apiKeyHelper or mcpServers");
        assert_eq!(tf.1.len(), 1, "checked again before the start");
        for (backend, model) in [("plan", ""), ("api", ""), ("auto", "")] {
            let mut tf = TempFile::default();
            let a = args_of(&build_command(&s, &with(backend, model), backend, None, &mut tf).unwrap());
            assert_eq!(a.iter().filter(|x| x.starts_with("--setting-sources")).collect::<Vec<_>>(), ["--setting-sources=user,project,local"], "{backend}");
            assert!(!PathBuf::from(flag(&a, "--settings").unwrap()).starts_with(&app_dir), "{backend}");
            assert!(tf.1.is_empty(), "{backend}");
        }
        let a = args_of(&build_command(&s, &spec(&dir, "local", "tiny-model"), "local", None, &mut TempFile::default()).unwrap());
        assert!(a.iter().any(|x| x == "--setting-sources=user,project,local"), "no app folder: the usual settings");
        // A whole turn runs, and its settings file goes when it ends.
        drop(tf);
        let r = turn(&s, &with("local", "tiny-model")).await.unwrap();
        assert!(r.text.starts_with(&format!("base=[{url}]")), "{}", r.text);
        assert_eq!(std::fs::read_dir(&app_dir).unwrap().count(), 0, "the file is deleted after the turn");
        let _ = std::fs::remove_dir_all(&app_dir);
    }

    /// The app-owned settings file must still be exactly what the app wrote when the CLI
    /// starts (TOCTOU): changed, removed or never writable means the CLI never runs.
    #[test]
    fn a_changed_app_settings_file_stops_the_cli_from_starting() {
        let dir = fake_cli("appsettings-toctou");
        let app_dir = std::env::temp_dir().join(format!("orch-appsettings-t-{}-{:08x}", std::process::id(), rand::random::<u32>()));
        let s = settings(&dir, "http://127.0.0.1:8080");
        let sp = TurnSpec { policy: SessionPolicy::private("bypassPermissions", false, Some(app_dir.clone())), ..spec(&dir, "local", "tiny-model") };
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let _g = rt.enter();
        for tamper in ["{\"env\": {}, \"permissions\": {\"allow\": [\"Edit\"]}}", ""] {
            let mut tf = TempFile::default();
            let mut cmd = build_command(&s, &sp, "local", None, &mut tf).unwrap();
            let p = tf.1[0].0.clone();
            if tamper.is_empty() { std::fs::remove_file(&p).unwrap() } else { std::fs::write(&p, tamper).unwrap() }
            let e = spawn_checked(&mut cmd, &tf).err().unwrap();
            assert!(e.contains("app-owned settings file"), "{e}");
            assert!(!dir.join("ran.txt").exists(), "the CLI never started");
        }
        // A link to a file with the same bytes is refused too (skipped where the OS can't make one).
        let mut tf = TempFile::default();
        let mut cmd = build_command(&s, &sp, "local", None, &mut tf).unwrap();
        let (p, text) = tf.1[0].clone();
        let elsewhere = app_dir.join("elsewhere.json");
        std::fs::write(&elsewhere, &text).unwrap();
        std::fs::remove_file(&p).unwrap();
        #[cfg(windows)]
        let linked = std::os::windows::fs::symlink_file(&elsewhere, &p);
        #[cfg(not(windows))]
        let linked = std::os::unix::fs::symlink(&elsewhere, &p);
        match linked {
            Ok(()) => {
                assert_eq!(std::fs::read(&p).unwrap(), text.as_bytes(), "same bytes through the link");
                assert!(spawn_checked(&mut cmd, &tf).err().unwrap().contains("a link"));
                assert!(!dir.join("ran.txt").exists(), "the CLI never started");
            }
            Err(e) => eprintln!("skipped the link case: this OS can't make a symlink here ({e})"),
        }
        // The turn's folder can't be resolved: no app-owned file.
        let gone = TurnSpec { cwd: dir.join("missing"), policy: SessionPolicy::private("bypassPermissions", false, Some(app_dir.clone())), ..spec(&dir, "local", "tiny-model") };
        assert!(build_command(&s, &gone, "local", None, &mut TempFile::default()).err().unwrap().contains("can't be resolved"));
        // Inside the turn's folder, or not writable: no file, no command.
        let inside = TurnSpec { policy: SessionPolicy::private("bypassPermissions", false, Some(dir.join("sub"))), ..spec(&dir, "local", "tiny-model") };
        assert!(build_command(&s, &inside, "local", None, &mut TempFile::default()).err().unwrap().contains("inside the turn's folder"));
        let blocked = app_dir.join("file");
        std::fs::write(&blocked, "x").unwrap();
        let sp = TurnSpec { policy: SessionPolicy::private("bypassPermissions", false, Some(blocked)), ..spec(&dir, "local", "tiny-model") };
        assert!(build_command(&s, &sp, "local", None, &mut TempFile::default()).is_err());
        let _ = std::fs::remove_dir_all(&app_dir);
    }

    /// Brain v2 D10 helpers: a scratch Claude Code config folder for this thread's
    /// `claude_config_dir`, and the auto-memory switch as a built command carries it.
    fn scratch_claude_dir(tag: &str) -> PathBuf {
        let cfg = std::env::temp_dir().join(format!("orch-claude-cfg-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&cfg);
        std::fs::create_dir_all(&cfg).unwrap();
        crate::config::TEST_CLAUDE_DIR.with(|d| *d.borrow_mut() = Some(cfg.clone()));
        cfg
    }

    fn memory_env(s: &Settings, cwd: &std::path::Path, backend: &str) -> Option<String> {
        let mut tf = TempFile::default();
        let sp = spec(cwd, backend, if backend == "local" { "tiny-model" } else { "" });
        let cmd = build_command(s, &sp, backend, None, &mut tf).unwrap();
        let got: Vec<_> = cmd.as_std().get_envs().filter(|(n, _)| *n == crate::config::AUTO_MEMORY_OFF_ENV).map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned())).collect();
        assert!(got.len() <= 1, "{got:?}");
        got.into_iter().next().flatten()
    }

    /// Claude Code's own project-folder name for `p` (its casing kept).
    fn claude_name(p: &std::path::Path) -> String {
        p.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
    }

    /// D10: a session the app starts in a project with no Claude Code memory files runs
    /// with auto-memory off, through its environment only.
    #[test]
    fn session_env_disables_auto_memory_when_no_memory_files() {
        let dir = fake_cli("mem-off");
        let cfg = scratch_claude_dir("off");
        let s = settings(&dir, "http://127.0.0.1:8080");
        for backend in ["plan", "api", "local"] {
            assert_eq!(memory_env(&s, &dir, backend).as_deref(), Some("1"), "{backend}");
        }
        // An empty memory folder holds no memory: still off.
        std::fs::create_dir_all(cfg.join("projects").join(claude_name(&dir)).join("memory")).unwrap();
        assert_eq!(memory_env(&s, &dir, "plan").as_deref(), Some("1"));
        // Another project's memory doesn't count.
        let other = cfg.join("projects").join("C--elsewhere").join("memory");
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(other.join("MEMORY.md"), "x").unwrap();
        assert_eq!(memory_env(&s, &dir, "plan").as_deref(), Some("1"));
        let _ = std::fs::remove_dir_all(&cfg);
    }

    /// D10: the Settings switch "Let Claude Code keep its own memory", and a workspace's
    /// "keep" answer, keep auto-memory on (the variable isn't set).
    #[test]
    fn switch_on_keeps_auto_memory() {
        let dir = fake_cli("mem-keep");
        let cfg = scratch_claude_dir("keep");
        let mut s = settings(&dir, "http://127.0.0.1:8080");
        assert_eq!(memory_env(&s, &dir, "plan").as_deref(), Some("1"));
        s.keep_claude_memory = true;
        for backend in ["plan", "api", "local"] {
            assert_eq!(memory_env(&s, &dir, backend), None, "{backend}");
        }
        s.keep_claude_memory = false;
        s.claude_memory.insert(dir.to_string_lossy().into_owned(), "keep".into());
        assert_eq!(memory_env(&s, &dir, "plan"), None);
        let _ = std::fs::remove_dir_all(&cfg);
    }

    fn connectors_env(s: &Settings, sp: &TurnSpec) -> Vec<Option<String>> {
        let mut tf = TempFile::default();
        let cmd = build_command(s, sp, "plan", None, &mut tf).unwrap();
        cmd.as_std().get_envs().filter(|(n, _)| n.eq_ignore_ascii_case(crate::config::CLAUDEAI_MCP_ENV)).map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned())).collect()
    }

    /// claude.ai connectors are off by default (env only), on when the setting says so, a value
    /// in the app's environment settings wins, and shared sessions are always off.
    #[test]
    fn session_env_turns_claude_ai_connectors_off() {
        let dir = fake_cli("connectors");
        let _cfg = scratch_claude_dir("connectors");
        let mut s = settings(&dir, "http://127.0.0.1:8080");
        assert_eq!(connectors_env(&s, &spec(&dir, "plan", "")), vec![Some("false".to_string())], "off by default");
        s.claude_ai_connectors = true;
        assert!(connectors_env(&s, &spec(&dir, "plan", "")).is_empty(), "the setting turns them back on");
        let mut sp = spec(&dir, "plan", "");
        sp.env.push((crate::config::CLAUDEAI_MCP_ENV.to_ascii_lowercase(), "true".into()));
        s.claude_ai_connectors = false;
        assert_eq!(connectors_env(&s, &sp), vec![Some("true".to_string())], "the user's own value wins");
        assert!(crate::policy::session::SHARED_ENV.contains(&(crate::config::CLAUDEAI_MCP_ENV, "false")), "shared sessions always off");
    }

    /// Review LOW (S4): a value the user set for the switch in the app's environment settings
    /// wins over the app's own choice (in either direction).
    #[test]
    fn user_env_auto_memory_value_wins() {
        let dir = fake_cli("mem-user");
        let cfg = scratch_claude_dir("user");
        let s = settings(&dir, "http://127.0.0.1:8080");
        for v in ["0", "1"] {
            let mut tf = TempFile::default();
            let mut sp = spec(&dir, "plan", "");
            sp.env.push((crate::config::AUTO_MEMORY_OFF_ENV.to_ascii_lowercase(), v.into()));
            let cmd = build_command(&s, &sp, "plan", None, &mut tf).unwrap();
            let got: Vec<_> = cmd.as_std().get_envs().filter(|(n, _)| n.eq_ignore_ascii_case(crate::config::AUTO_MEMORY_OFF_ENV)).map(|(_, v)| v.map(|v| v.to_string_lossy().into_owned())).collect();
            assert_eq!(got, vec![Some(v.to_string())], "the user's {v} must win");
        }
        let _ = std::fs::remove_dir_all(&cfg);
    }

    /// D10: the app never writes under Claude Code's config folder: every state of the
    /// switch leaves its files (settings, memory) byte-for-byte and time-for-time as they
    /// were, and no argument points into it.
    #[test]
    fn never_writes_claude_settings() {
        let dir = fake_cli("mem-nowrite");
        let cfg = scratch_claude_dir("nowrite");
        std::fs::write(cfg.join("settings.json"), r#"{"autoMemoryEnabled": true}"#).unwrap();
        let mem = cfg.join("projects").join(claude_name(&dir)).join("memory");
        std::fs::create_dir_all(&mem).unwrap();
        std::fs::write(mem.join("MEMORY.md"), "- [a](a.md)").unwrap();
        fn tree(p: &std::path::Path, out: &mut Vec<(PathBuf, Vec<u8>, std::time::SystemTime)>) {
            for e in std::fs::read_dir(p).unwrap().flatten() {
                let md = e.metadata().unwrap();
                if md.is_dir() {
                    // A folder by its entries (tree lists them): NTFS updates a folder's time
                    // lazily after its children are made, so it isn't compared.
                    out.push((e.path(), vec![], std::time::UNIX_EPOCH));
                    tree(&e.path(), out);
                } else {
                    out.push((e.path(), std::fs::read(e.path()).unwrap(), md.modified().unwrap()));
                }
            }
        }
        let mut before = vec![];
        tree(&cfg, &mut before);
        let base = settings(&dir, "http://127.0.0.1:8080");
        let key = dir.to_string_lossy().into_owned();
        let states = [
            Settings { keep_claude_memory: true, ..base.clone() },
            base.clone(),
            Settings { claude_memory: [(key.clone(), "off".to_string())].into(), ..base.clone() },
            Settings { claude_memory: [(key, "keep".to_string())].into(), ..base.clone() },
        ];
        let cfg_s = cfg.to_string_lossy().to_lowercase();
        for s in &states {
            for backend in ["plan", "api", "local"] {
                let mut tf = TempFile::default();
                let cmd = build_command(s, &spec(&dir, backend, if backend == "local" { "tiny-model" } else { "" }), backend, None, &mut tf).unwrap();
                for a in cmd.as_std().get_args() {
                    assert!(!a.to_string_lossy().to_lowercase().contains(&cfg_s), "{backend}: an argument points into Claude Code's folder: {a:?}");
                }
                for p in tf.0.iter().chain(tf.1.iter().map(|(p, _)| p)) {
                    assert!(!p.to_string_lossy().to_lowercase().contains(&cfg_s), "{backend}: a turn file in Claude Code's folder: {p:?}");
                }
            }
        }
        let mut after = vec![];
        tree(&cfg, &mut after);
        assert_eq!(before, after, "something under Claude Code's config folder changed");
        let _ = std::fs::remove_dir_all(&cfg);
    }

    #[path = "../../runner_golden_tests.rs"]
    mod golden;
    #[path = "../../runner_shared_tests.rs"]
    mod shared;
}
