//! Settings and app folders.
//!
//! Settings live in %APPDATA%\Orchestrator\settings.json (edited from the app's
//! Settings tab). Threads, transcripts and the WebView profile live in
//! %LOCALAPPDATA%\Orchestrator. ORCH_HOME overrides both, for testing.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const BACKENDS: [&str; 4] = ["plan", "api", "auto", "local"];
/// Default address of the user's own local model server (llama.cpp's llama-server).
pub const LOCAL_URL_DEFAULT: &str = "http://127.0.0.1:8080";
/// Most parallel slots a local server may be set to (`local_slots`); the UI reads it from settings.
pub const LOCAL_SLOTS_MAX: u32 = 16;
/// Context window (tokens) of a local model not listed in `local_context`: a common per-slot size.
pub const LOCAL_CONTEXT_DEFAULT: u32 = 32768;
/// The range a `local_context` entry must be in.
pub const LOCAL_CONTEXT_RANGE: std::ops::RangeInclusive<u32> = 4096..=1_048_576;
/// Token sent to a local server that has no key of its own (it ignores it).
pub const LOCAL_DUMMY_TOKEN: &str = "local";
/// The model ids the built-in prompts, tool descriptions and role defaults name: bump them here
/// on a model release. Prompt text writes `{haiku}`, `{sonnet}` and `{opus}`; `with_models` fills them in.
pub const MODEL_HAIKU: &str = "claude-haiku-5-5";
pub const MODEL_SONNET: &str = "claude-sonnet-5-6";
pub const MODEL_OPUS: &str = "claude-opus-5-6";

/// A saved choice of one of the 5.5 ids the app used before is moved to its successor.
/// Exact ids only: anything else is the user's own.
pub fn upgrade_model(model: &mut String) -> bool {
    let new = match model.as_str() {
        "claude-opus-5-5" => MODEL_OPUS,
        "claude-sonnet-5-5" => MODEL_SONNET,
        _ => return false,
    };
    *model = new.into();
    true
}

/// `text` with its `{haiku}`, `{sonnet}` and `{opus}` placeholders replaced by the model ids.
pub fn with_models(text: &str) -> String {
    text.replace("{haiku}", MODEL_HAIKU).replace("{sonnet}", MODEL_SONNET).replace("{opus}", MODEL_OPUS)
}

pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Claude Code permission modes offered as permission levels, most to least access.
pub const PERMISSIONS: [&str; 5] = ["bypassPermissions", "auto", "acceptEdits", "manual", "plan"];

/// SW2 B1 (W6): does the settings file name its default permission level? A file from before
/// it was saved explicitly gets today's value written on load (the migration), so the level a
/// session runs at is always a value on disk, never a code default.
fn has_explicit_permission(file: &std::path::Path) -> bool {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| v.get("permission_default").is_some())
}

/// A permission level as stored, or `manual` when it isn't one the app knows (W6).
pub fn known_or_manual(p: &str) -> String {
    if check_permission(p).is_ok() { p.to_string() } else { "manual".into() }
}

pub fn check_permission(p: &str) -> Result<(), String> {
    if PERMISSIONS.contains(&p) {
        Ok(())
    } else {
        Err(format!("permission level must be one of {}", PERMISSIONS.join(", ")))
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Anthropic API key, used only by the `api` backend (and `auto` fallbacks). Kept in the
    /// vault (`AppKey::ApiKey`): App::new fills it in, and it's never written to settings.json.
    #[serde(skip)]
    pub api_key: String,
    /// A plain-text key an older version left in settings.json, until App::new has moved it
    /// into the vault (then it's wiped from the file and its backups).
    #[serde(rename = "api_key", skip_serializing_if = "String::is_empty")]
    pub legacy_api_key: String,
    /// For keys that aren't scoped to a workspace.
    pub api_workspace_id: String,
    pub orch_backend: String,
    pub thread_backend: String,
    /// Empty means "Claude Code's default".
    pub orch_model: String,
    pub thread_model: String,
    pub orch_effort: String,
    pub thread_effort: String,
    /// Empty means "find claude.exe on PATH or in ~/.local/bin".
    pub cli_path: String,
    /// "dark", "light" or "system".
    pub theme: String,
    /// How much `auto` work should go to API credits: 0 = all plan, 10 = all API.
    pub api_mix: u8,
    /// Highest effort the orchestrator may give a thread (you can still set more yourself).
    pub max_effort: String,
    /// The first-run setup wizard has been completed.
    pub setup_done: bool,
    /// Check GitHub for a newer release (at startup and twice a day).
    pub check_updates: bool,
    /// Permission level for projects that haven't set one.
    pub permission_default: String,
    /// Hand an orchestrator session off to a fresh one after a turn whose context is over
    /// this many tokens; 0 = off.
    pub auto_handoff_at: u64,
    /// The user's own loopback model server for the `local` backend (Anthropic Messages API).
    pub local_url: String,
    /// Key for that server; empty = a dummy token. Kept in the vault (`AppKey::LocalToken`)
    /// like `api_key`, never in settings.json.
    #[serde(skip)]
    pub local_token: String,
    /// Like `legacy_api_key`, for the local server key.
    #[serde(rename = "local_token", skip_serializing_if = "String::is_empty")]
    pub legacy_local_token: String,
    /// Model names a thread may run on with `local:<name>`; empty = no local backend.
    pub local_models: Vec<String>,
    /// Parallel slots the local server runs (`-np`); how many local turns may run at once.
    pub local_slots: u32,
    /// Capability level (0-3, docs/local-ai-design.md §5.1) per local model; a model not
    /// listed runs at L1.
    pub local_levels: std::collections::BTreeMap<String, u8>,
    /// Context window in tokens per local model (the server's per-slot context); a model not
    /// listed gets `LOCAL_CONTEXT_DEFAULT`.
    pub local_context: std::collections::BTreeMap<String, u32>,
    /// Local models flagged uncensored (refusals removed): L1 until in `local_uncensored_ok`.
    pub local_uncensored: Vec<String>,
    /// Uncensored models the user has OK'd for L2+ after seeing the eval report.
    pub local_uncensored_ok: Vec<String>,
    /// Command prefixes a local L3 thread may run in Bash without asking ("cargo test").
    pub local_bash_allow: Vec<String>,
    /// Master switch for the local backend (Settings, Local). Off by default.
    pub local_enabled: bool,
    /// "auto" = pick the best model for this PC (the setup thread, on approval); "own" = the user's own model.
    pub local_model_mode: String,
    /// With mode "own": a model file path (the setup thread serves it); blank when `local_url` already serves it.
    pub local_model_path: String,
    /// "standard" = the stock engine plus per-PC tuning flags; "build" = an engine built for this PC (on approval).
    pub local_engine: String,
    /// `generate_image` (imagegen.rs): "off" (default), or the default provider: "chatgpt" (the
    /// ChatGPT plan through the Codex CLI) or "google" (the Google plan through agy).
    pub image_gen: String,
    /// Images `generate_image` may make per day (1..=imagegen::CAP_MAX).
    pub image_gen_daily_cap: u32,
    /// Whether a call may name the other provider (`provider` argument); default false.
    pub image_gen_any_provider: bool,
    /// "Let Claude Code keep its own memory" (default off). Off: the sessions the app starts
    /// run with Claude Code's auto-memory turned off, so durable knowledge goes to the Brain,
    /// except where `claude_memory` or existing memory files keep it on (`auto_memory_off`).
    /// Only ever a per-session environment variable: the app never writes Claude Code's
    /// own settings.
    pub keep_claude_memory: bool,
    /// "Load claude.ai connectors in sessions" (default off). Off: the sessions the app starts
    /// skip the account-level connectors Claude Code loads from claude.ai (per-session
    /// environment variable only). Shared sessions never load them, whatever this says.
    pub claude_ai_connectors: bool,
    /// Each workspace's answer to the Claude Code memory card, by workspace path: "keep"
    /// (auto-memory stays on there) or "off" (imported into the Brain, so off). No entry =
    /// not answered: auto-memory stays on while that project has memory files.
    pub claude_memory: std::collections::BTreeMap<String, String>,
    /// Set when settings.json was unreadable at load: what was restored (durable.rs).
    /// App::new shows it on Needs you.
    #[serde(skip)]
    pub recovered_from: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            api_key: String::new(),
            legacy_api_key: String::new(),
            api_workspace_id: String::new(),
            orch_backend: "plan".into(),
            thread_backend: "auto".into(),
            orch_model: String::new(),
            thread_model: String::new(),
            orch_effort: String::new(),
            thread_effort: String::new(),
            cli_path: String::new(),
            theme: "dark".into(),
            api_mix: 0,
            max_effort: "high".into(),
            setup_done: false,
            check_updates: true,
            permission_default: "bypassPermissions".into(),
            auto_handoff_at: 150_000,
            local_url: LOCAL_URL_DEFAULT.into(),
            local_token: String::new(),
            legacy_local_token: String::new(),
            local_models: Vec::new(),
            local_slots: 2,
            local_levels: Default::default(),
            local_context: Default::default(),
            local_uncensored: Vec::new(),
            local_uncensored_ok: Vec::new(),
            local_bash_allow: Vec::new(),
            local_enabled: false,
            local_model_mode: "auto".into(),
            local_model_path: String::new(),
            local_engine: "standard".into(),
            image_gen: "off".into(),
            image_gen_daily_cap: crate::imagegen::CAP_DEFAULT,
            image_gen_any_provider: false,
            keep_claude_memory: false,
            claude_ai_connectors: false,
            claude_memory: Default::default(),
            recovered_from: None,
        }
    }
}

pub fn check_backend(b: &str) -> Result<(), String> {
    if BACKENDS.contains(&b) {
        Ok(())
    } else {
        Err(format!("backend must be one of {}", BACKENDS.join(", ")))
    }
}

#[cfg(test)]
mod local_url_tests {
    #[test]
    fn only_loopback_http_is_a_local_server() {
        for ok in ["http://127.0.0.1:8080", "http://localhost:11434/", "http://LOCALHOST:1234", "http://[::1]:8080", "http://127.0.0.1"] {
            assert!(super::parse_local_url(ok).is_ok(), "{ok}");
        }
        for bad in [
            "https://127.0.0.1:8080", "http://192.168.1.5:8080", "http://example.com", "http://127.0.0.1.example.com:80",
            "http://user@127.0.0.1:80@evil.com:80", "http://127.0.0.1:8080/v1", "http://127.0.0.1:0", "http://127.0.0.1:99999",
            "http://evil.com/127.0.0.1:80", "127.0.0.1:8080", "", "http://127.0.0.1:+8080", "http://127.0.0.1:", "http://[::1]:+80",
        ] {
            assert!(super::parse_local_url(bad).is_err(), "{bad}");
        }
        assert_eq!(super::split_local_model(" local: tiny "), (Some("local"), "tiny"));
        for ok in ["", r"C:\models\m.gguf", "D:/m/x.gguf"] {
            assert!(super::check_model_path(ok).is_ok(), "{ok}");
        }
        for bad in [r"\\host\share\m.gguf", "//host/share/m.gguf", r"/\host\m.gguf", r"\\?\C:\m.gguf", r"\\.\pipe\x", r"models\m.gguf", r"\m.gguf",
            "C:m.gguf", r"C:\models\..\..\m.gguf", "C:\\a\nb"] {
            assert!(super::check_model_path(bad).is_err(), "{bad}");
        }
        assert_eq!(super::split_local_model("sonnet"), (None, "sonnet"));
    }
}

/// Backends the plan/API settings and the orchestrator may use: everything but `local`,
/// which a thread only gets by name (`local:<name>`), never as a default or from the mix.
pub fn check_cloud_backend(b: &str) -> Result<(), String> {
    check_backend(b)?;
    if b == "local" {
        return Err("the local backend is set per thread (model \"local:<name>\"), not as a default".into());
    }
    Ok(())
}

/// A thread's model as asked for: `local:<name>` means the `local` backend running `<name>`
/// (returns Some("local")); anything else is a cloud model name (None).
pub fn split_local_model(model: &str) -> (Option<&'static str>, &str) {
    match model.trim().strip_prefix("local:") {
        Some(name) => (Some("local"), name.trim()),
        None => (None, model.trim()),
    }
}

/// A local server address must be plain http on this PC, with no path: a local turn sends
/// the whole conversation there, so it must never be a remote host. Returns (host, port).
pub fn parse_local_url(url: &str) -> Result<(String, u16), String> {
    let bad = || format!("local server must be http://127.0.0.1:<port>, http://localhost:<port> or http://[::1]:<port>, not {url:?}");
    let rest = url.trim().strip_prefix("http://").ok_or_else(bad)?;
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    let (host, port) = match authority.rsplit_once(':') {
        // Digits only: u16's parser also takes a leading '+'.
        Some((h, p)) if !p.contains(']') => {
            let digits = !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit());
            (h, p.parse::<u16>().ok().filter(|&p| digits && p != 0).ok_or_else(bad)?)
        }
        _ => (authority, 80),
    };
    match host.to_ascii_lowercase().as_str() {
        "127.0.0.1" | "localhost" | "[::1]" => Ok((host.to_string(), port)),
        _ => Err(bad()),
    }
}

/// A "Use my own" model file: blank, or an absolute local path. Refuses UNC and device paths
/// (`\\host\share`, `//host`, `\\?\`: serving one would make this PC reach out to a remote
/// host), relative paths, `..` and symbolic links.
pub fn check_model_path(p: &str) -> Result<(), String> {
    if p.is_empty() {
        return Ok(());
    }
    let bad = |why: &str| Err(format!("local model path {why}: {p:?}"));
    if p.len() > 512 || p.chars().any(char::is_control) {
        return bad("must be one line, max 512 chars");
    }
    let sep = |c: char| c == '\\' || c == '/';
    let mut lead = p.chars();
    if lead.next().is_some_and(sep) && lead.next().is_some_and(sep) {
        return bad("must be on this PC, not a network or device path");
    }
    let path = std::path::Path::new(p);
    if !path.is_absolute() {
        return bad(r"must be a full path, like C:\models\model.gguf");
    }
    if path.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return bad("must not contain \"..\"");
    }
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        return bad("must be the file itself, not a link");
    }
    Ok(())
}

impl Settings {
    /// Checks a local model name against the configured list.
    pub fn check_local_model(&self, name: &str) -> Result<(), String> {
        if !self.local_enabled {
            return Err("local models are off: turn on Settings, Local, \"Use a local model\"".into());
        }
        if self.local_models.is_empty() {
            return Err("no local models are configured (Settings, Local)".into());
        }
        if !self.local_models.iter().any(|m| m == name) {
            return Err(format!("local model must be one of {}", self.local_models.join(", ")));
        }
        Ok(())
    }

    /// The context window of a local model: its `local_context` entry (kept in range), else
    /// `LOCAL_CONTEXT_DEFAULT`.
    pub fn local_context_for(&self, model: &str) -> u32 {
        let r = LOCAL_CONTEXT_RANGE;
        self.local_context.get(model).map_or(LOCAL_CONTEXT_DEFAULT, |c| (*c).clamp(*r.start(), *r.end()))
    }

    /// The local server key, or a dummy one when the server has none.
    pub fn local_token(&self) -> &str {
        let t = self.local_token.trim();
        if t.is_empty() { LOCAL_DUMMY_TOKEN } else { t }
    }
}

/// The auto-handoff threshold from a requested value, for both the Settings window and
/// request_setting_change: 0 = off, otherwise clamped to 20,000..=10,000,000 tokens.
pub fn auto_handoff_at(n: f64) -> Result<u64, String> {
    if !n.is_finite() || n < 0.0 || n.fract() != 0.0 {
        return Err("auto handoff is a whole number of tokens, 0 = off".into());
    }
    Ok(if n == 0.0 { 0 } else { n.clamp(20_000.0, 10_000_000.0) as u64 })
}

pub fn check_effort(e: &str) -> Result<(), String> {
    if e.is_empty() || EFFORTS.contains(&e) {
        Ok(())
    } else {
        Err(format!("effort must be default or one of {}", EFFORTS.join(", ")))
    }
}

#[derive(Clone)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
}

impl Paths {
    pub fn resolve() -> Paths {
        let (config_dir, data_dir) = match std::env::var_os("ORCH_HOME") {
            Some(home) => (PathBuf::from(&home), PathBuf::from(&home)),
            None => {
                let roaming = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(home_dir);
                let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home_dir);
                (roaming.join("Orchestrator"), local.join("Orchestrator"))
            }
        };
        let _ = std::fs::create_dir_all(&config_dir);
        let _ = std::fs::create_dir_all(data_dir.join("transcripts"));
        Paths { config_dir, data_dir }
    }

    /// A test instance: ORCH_HOME is set and isn't the default data dir. It gets the fake
    /// notifier, so it never pops a toast or pushes to the user's phone.
    pub fn is_test_home(&self) -> bool {
        let Some(home) = std::env::var_os("ORCH_HOME") else { return false };
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(home_dir).join("Orchestrator");
        !same_dir(std::path::Path::new(&home), &local)
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("settings.json")
    }

    pub fn default_workspace(&self) -> PathBuf {
        let ws = home_dir().join("Orchestrator Workspace");
        let _ = std::fs::create_dir_all(&ws);
        ws
    }
}

/// How long `write_atomic` keeps retrying the rename (0.7.2b "instance.json").
pub const ATOMIC_BUDGET: std::time::Duration = std::time::Duration::from_secs(10);

/// Write a file so readers never see it half-written: a temp file beside it, then a rename
/// over the old one (`MoveFileExW` with `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH`,
/// atomic on the same volume). The rename fails while a reader holds the file open without
/// delete sharing (Python's open(), Defender, the indexer), so it's retried with backoff
/// from 50 ms to 1 s for up to `ATOMIC_BUDGET`. It **never writes in place**: a reader could
/// see half a file. Ok(true): the new text landed. Ok(false): still held open, so the old
/// file is left whole and the temp file removed (the caller logs it and tries again later).
/// It sleeps: call it off the UI and async threads. `budget` is `ATOMIC_BUDGET` but in tests.
pub fn write_atomic(path: &std::path::Path, text: &str, budget: std::time::Duration) -> std::io::Result<bool> {
    let tmp = crate::durable::synced_temp(path, text.as_bytes())?;
    let end = std::time::Instant::now() + budget;
    let mut wait = std::time::Duration::from_millis(50);
    loop {
        if replace_file(&tmp, path).is_ok() {
            crate::durable::sync_dir(path);
            return Ok(true);
        }
        let now = std::time::Instant::now();
        if now >= end {
            let _ = std::fs::remove_file(&tmp);
            return Ok(false);
        }
        std::thread::sleep(wait.min(end - now));
        wait = (wait * 2).min(std::time::Duration::from_secs(1));
    }
}

/// A file one thread keeps writing until it lands and another deletes at quit
/// (instance.json): both go through this lock, so once `remove` ran no write lands after
/// it (review-072s2a LOW: the writer's rename could land after quit deleted the file,
/// leaving the last run's port and token on disk).
pub struct Landing(std::sync::Mutex<bool>);

impl Landing {
    pub const fn new() -> Landing {
        Landing(std::sync::Mutex::new(false))
    }

    /// `write_atomic` until the text lands: while the file is held open, the old file
    /// stays whole, `on_busy` runs once (the caller logs and raises its heads-up), and it
    /// tries again every `every`. Each try holds the lock. Ok(false): `remove` ran first,
    /// so nothing was written. Blocks: run it on its own thread. Err: the temp file couldn't
    /// be written.
    pub fn write_until_landed(&self, path: &std::path::Path, text: &str, budget: std::time::Duration, every: std::time::Duration, on_busy: impl FnOnce()) -> std::io::Result<bool> {
        let mut on_busy = Some(on_busy);
        loop {
            {
                let removed = self.0.lock().unwrap_or_else(|e| e.into_inner());
                if *removed {
                    return Ok(false);
                }
                if write_atomic(path, text, budget)? {
                    return Ok(true);
                }
            }
            if let Some(f) = on_busy.take() {
                f();
            }
            std::thread::sleep(every);
        }
    }

    /// Delete the file (quit). It waits for a try in progress (at most its budget); no
    /// write lands after it.
    pub fn remove(&self, path: &std::path::Path) {
        let mut removed = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *removed = true;
        let _ = std::fs::remove_file(path);
    }
}

/// Rename `from` over `to`, replacing it, written through to disk.
#[cfg(windows)]
pub(crate) fn replace_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH};
    let w = |p: &std::path::Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<u16>>();
    let (f, t) = (w(from), w(to));
    // SAFETY: both are NUL-terminated wide strings that outlive the call.
    if unsafe { MoveFileExW(f.as_ptr(), t.as_ptr(), MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(windows))]
pub(crate) fn replace_file(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::rename(from, to)
}

/// Append a line to `<data dir>\orchestrator.log` (problems nobody else would see).
pub fn log_line(data_dir: &std::path::Path, line: &str) {
    let text = format!("{} {line}\n", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    let _ = crate::scrub::append_text(&data_dir.join("orchestrator.log"), &text);
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Claude Code's documented switch that turns its auto-memory off for one session
/// (value "1"). Set only in the environment of a session the app starts.
pub const AUTO_MEMORY_OFF_ENV: &str = "CLAUDE_CODE_DISABLE_AUTO_MEMORY";

/// Claude Code's switch for loading the user's claude.ai account connectors; the value
/// "false" turns them off for one session. Set only in the environment of a session the app
/// starts (never in Claude Code's settings files).
pub const CLAUDEAI_MCP_ENV: &str = "ENABLE_CLAUDEAI_MCP_SERVERS";

#[cfg(test)]
thread_local! {
    /// Tests point `claude_config_dir` at a scratch folder (never the real one).
    pub static TEST_CLAUDE_DIR: std::cell::RefCell<Option<PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// Claude Code's own config folder: `CLAUDE_CONFIG_DIR`, else `~/.claude`. The app only
/// ever lists folder names under it; it reads and writes nothing there.
pub fn claude_config_dir() -> PathBuf {
    #[cfg(test)]
    if let Some(p) = TEST_CLAUDE_DIR.with(|d| d.borrow().clone()) {
        return p;
    }
    std::env::var_os("CLAUDE_CONFIG_DIR").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home_dir().join(".claude"))
}

/// The main checkout of the git repository `cwd` is in (a linked worktree's `.git` file
/// names its repository), if any. Claude Code keys auto-memory by the repository, so
/// every worktree and subfolder shares the main checkout's memory folder.
fn git_main_root(cwd: &std::path::Path) -> Option<PathBuf> {
    for dir in cwd.ancestors() {
        let dot = dir.join(".git");
        let Ok(md) = std::fs::symlink_metadata(&dot) else { continue };
        if md.is_dir() {
            return Some(dir.to_path_buf());
        }
        // A worktree: "gitdir: <main>/.git/worktrees/<name>", whose `commondir` leads back.
        let text = std::fs::read_to_string(&dot).ok()?;
        let gitdir = PathBuf::from(text.lines().next()?.strip_prefix("gitdir:")?.trim());
        let gitdir = if gitdir.is_relative() { dir.join(gitdir) } else { gitdir };
        let common = match std::fs::read_to_string(gitdir.join("commondir")) {
            Ok(c) => gitdir.join(c.trim()),
            Err(_) => gitdir,
        };
        return PathBuf::from(lexical(&common)).parent().map(PathBuf::from);
    }
    None
}

/// Claude Code's project-folder name for `p`, lower-cased (it turns every character that
/// isn't an ASCII letter or digit into `-`). None when `p` has other than ASCII characters:
/// then the name can't be matched for sure.
fn claude_project_key(p: &std::path::Path) -> Option<String> {
    let l = lexical(p);
    l.is_ascii().then(|| l.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect())
}

/// Project-folder names Claude Code may use for a session started in `cwd`: the folder
/// itself and its repository's main checkout. None = unknown (non-ASCII path).
fn claude_project_keys(cwd: &std::path::Path) -> Option<Vec<String>> {
    let mut keys = vec![claude_project_key(cwd)?];
    if let Some(root) = git_main_root(cwd) {
        let k = claude_project_key(&root)?;
        if !keys.contains(&k) {
            keys.push(k);
        }
    }
    Some(keys)
}

/// Does a Claude Code auto-memory folder for `cwd` (under Claude Code's config folder
/// `cfg`) hold any file? Lists names only, never reads a file. When it can't tell (an odd
/// path or an unreadable folder) it answers yes, so existing memory never stops loading.
pub fn has_claude_memory(cwd: &std::path::Path, cfg: &std::path::Path) -> bool {
    let Ok(dirs) = claude_memory_dirs(cwd, cfg) else { return true };
    for d in dirs {
        match std::fs::read_dir(d) {
            Ok(mut files) => {
                if files.any(|f| f.is_ok_and(|f| f.file_type().is_ok_and(|t| t.is_file()))) {
                    return true;
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return true,
        }
    }
    false
}

/// The Claude Code auto-memory folders (`<cfg>/projects/<name>/memory`, existing or not) that
/// belong to `cwd`. Err when it can't tell (a non-ASCII path or an unreadable projects folder).
pub fn claude_memory_dirs(cwd: &std::path::Path, cfg: &std::path::Path) -> Result<Vec<PathBuf>, ()> {
    let keys = claude_project_keys(cwd).ok_or(())?;
    let projects = cfg.join("projects");
    let rd = match std::fs::read_dir(&projects) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => return Err(()),
    };
    // Claude Code shortens very long names (then adds a hash): match on the first 200.
    let same_head = |name: &str, k: &str| name.len() >= 200 && name.bytes().zip(k.bytes()).take(200).all(|(a, b)| a == b);
    let matches = |name: &str| keys.iter().any(|k| name == k || (k.len() > 200 && same_head(name, k)));
    Ok(rd.flatten().filter(|e| matches(&e.file_name().to_string_lossy().to_lowercase())).map(|e| e.path().join("memory")).collect())
}

impl Settings {
    /// The workspace's answer to the memory card ("keep" or "off") for a session started in
    /// `cwd`: the entry of the workspace that is `cwd`, or shares its repository.
    pub fn claude_memory_choice(&self, cwd: &std::path::Path) -> Option<&str> {
        let keys = claude_project_keys(cwd)?;
        self.claude_memory.iter()
            .find(|(ws, _)| claude_project_keys(std::path::Path::new(ws)).is_some_and(|w| w.iter().any(|k| keys.contains(k))))
            .map(|(_, v)| v.as_str())
            .filter(|v| matches!(*v, "keep" | "off"))
    }

    /// Should a session started in `cwd` run with Claude Code's auto-memory off? Not with
    /// the "keep its own memory" switch on, nor where the workspace answered "keep", nor
    /// (until the card is answered) where memory files exist; otherwise yes.
    pub fn auto_memory_off(&self, cwd: &std::path::Path, cfg: &std::path::Path) -> bool {
        if self.keep_claude_memory {
            return false;
        }
        match self.claude_memory_choice(cwd) {
            Some("keep") => false,
            Some(_) => true,
            None => !has_claude_memory(cwd, cfg),
        }
    }
}

impl Settings {
    pub fn load(paths: &Paths) -> Settings {
        let loaded = crate::durable::load_or_recover::<Settings>(&paths.settings_file());
        let restored = loaded.value.is_some();
        let mut s = loaded.value.unwrap_or_default();
        if !restored || loaded.warning.is_some() || !has_explicit_permission(&paths.settings_file()) {
            let _ = s.save(paths);
        }
        s.recovered_from = loaded.warning;
        s
    }

    /// The permission level a session runs at when neither its thread nor its workspace sets
    /// one: the saved default, or `manual` when that isn't a known level (never an implicit
    /// bypass, W6).
    pub fn permission_fallback(&self) -> String {
        known_or_manual(&self.permission_default)
    }

    pub fn save(&self, paths: &Paths) -> std::io::Result<()> {
        let file = paths.settings_file();
        crate::durable::save(&file, serde_json::to_string_pretty(self).unwrap().as_bytes(), &mut crate::durable::Saver::check::<Settings>(&file))
    }

    /// `save`, then rewrite the backups with the same bytes: a key just moved to the vault
    /// must not stay in plain text in a .bak (a restore would bring it back).
    pub fn save_scrubbed(&self, paths: &Paths) -> std::io::Result<()> {
        self.save(paths)?;
        crate::durable::overwrite_backups(&paths.settings_file(), serde_json::to_string_pretty(self).unwrap().as_bytes())
    }

    /// Whether a backup of settings.json still holds a plain-text key (a crash came between
    /// `save_scrubbed`'s save and its rewrite of the backups).
    pub fn backups_hold_keys(paths: &Paths) -> bool {
        [1, 2].iter().filter_map(|&n| std::fs::read(crate::durable::backup(&paths.settings_file(), n)).ok())
            .filter_map(|b| serde_json::from_slice::<Settings>(&b).ok())
            .any(|s| !s.legacy_api_key.trim().is_empty() || !s.legacy_local_token.trim().is_empty())
    }

    /// Path to the Claude Code CLI.
    pub fn claude_exe(&self) -> PathBuf {
        if !self.cli_path.trim().is_empty() {
            return PathBuf::from(self.cli_path.trim());
        }
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path) {
                let exe = dir.join("claude.exe");
                if exe.is_file() {
                    return exe;
                }
            }
        }
        let local = home_dir().join(".local").join("bin").join("claude.exe");
        if local.is_file() {
            return local;
        }
        PathBuf::from("claude")
    }
}

/// Are these the same folder? Both canonical when both exist (so `\.`, `..`, 8.3 short names
/// and `\\?\` all resolve); otherwise compared after lexical normalising, without case.
fn same_dir(a: &std::path::Path, b: &std::path::Path) -> bool {
    if let (Ok(ca), Ok(cb)) = (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        return ca.to_string_lossy().to_lowercase() == cb.to_string_lossy().to_lowercase();
    }
    lexical(a) == lexical(b)
}

/// `C:\x\.\y\..\z\` and `\\?\C:\x\z` both become `c:\x\z`: `.` dropped, `..` applied, a
/// verbatim disk prefix made plain, separators and case unified.
fn lexical(p: &std::path::Path) -> String {
    use std::path::{Component, Prefix};
    let mut head = String::new();
    let mut parts: Vec<String> = Vec::new();
    for c in p.components() {
        match c {
            Component::Prefix(px) => {
                head = match px.kind() {
                    Prefix::VerbatimDisk(d) | Prefix::Disk(d) => format!("{}:", d as char),
                    Prefix::VerbatimUNC(s, h) | Prefix::UNC(s, h) => format!(r"\\{}\{}", s.to_string_lossy(), h.to_string_lossy()),
                    _ => px.as_os_str().to_string_lossy().into_owned(),
                }
            }
            Component::RootDir => head.push('\\'),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Normal(s) => parts.push(s.to_string_lossy().into_owned()),
        }
    }
    (head + &parts.join("\\")).to_lowercase()
}

/// Why a debug build may not start, if it may not. A debug build is a test build: it runs
/// only with its own `ORCH_HOME`, never on the installed app's data (so it can't read the
/// installed app's instance.json, wake it, or write its state). `main` checks it first.
#[cfg(any(debug_assertions, test))]
pub fn debug_home_problem(home: Option<&std::ffi::OsStr>, appdata: Option<&std::ffi::OsStr>, localappdata: Option<&std::ffi::OsStr>) -> Option<String> {
    let Some(home) = home.filter(|h| !h.is_empty()).map(std::path::Path::new) else {
        return Some(r"This is a debug build of Orchestrator: set ORCH_HOME to a scratch folder (for example %USERPROFILE%\orch-test-home) before starting it. It never runs on the installed app's data.".into());
    };
    for real in [appdata, localappdata].into_iter().flatten().map(|d| std::path::Path::new(d).join("Orchestrator")) {
        if same_dir(home, &real) {
            return Some(format!("This is a debug build of Orchestrator: ORCH_HOME is the installed app's own folder ({}). Use a scratch folder instead.", real.display()));
        }
    }
    None
}

#[cfg(test)]
mod debug_home_tests {
    use std::ffi::OsStr;

    #[test]
    fn a_debug_build_needs_its_own_home() {
        let (ad, la) = (Some(OsStr::new(r"C:\Users\u\AppData\Roaming")), Some(OsStr::new(r"C:\Users\u\AppData\Local")));
        assert!(super::debug_home_problem(None, ad, la).is_some(), "no ORCH_HOME");
        assert!(super::debug_home_problem(Some(OsStr::new("")), ad, la).is_some(), "an empty ORCH_HOME");
        assert!(super::debug_home_problem(Some(OsStr::new(r"C:\Users\u\AppData\Local\Orchestrator")), ad, la).is_some(), "the installed data dir");
        assert!(super::debug_home_problem(Some(OsStr::new(r"c:\users\u\appdata\roaming\orchestrator\")), ad, la).is_some(), "the installed config dir, any case");
        assert!(super::debug_home_problem(Some(OsStr::new(r"C:\Users\u\orch-test-home-api")), ad, la).is_none(), "a scratch dir");
        // Spellings of the same folder (none of these exist: compared lexically).
        for alias in [r"C:\Users\u\AppData\Local\Orchestrator\.", r"C:\Users\u\AppData\Local\x\..\Orchestrator", r"\\?\C:\Users\u\AppData\Local\Orchestrator", r"C:/Users/u/AppData/Local/./Orchestrator/"] {
            assert!(super::debug_home_problem(Some(OsStr::new(alias)), ad, la).is_some(), "{alias}");
        }
        assert!(super::debug_home_problem(Some(OsStr::new(r"C:\Users\u\AppData\Local\Orchestrator\..\Orchestrator-test")), ad, la).is_none(), "a sibling");
    }

    /// When the folders exist they're compared canonically: `\.`, `..`, `\\?\` and an 8.3
    /// short name all reach the installed app's folder.
    #[test]
    #[cfg(windows)]
    fn a_debug_build_needs_its_own_home_on_disk() {
        let base = std::env::temp_dir().join(format!("orch-debug-home-{}-long-name-here", std::process::id()));
        let local = base.join("Local");
        std::fs::create_dir_all(local.join("Orchestrator")).unwrap();
        std::fs::create_dir_all(local.join("other")).unwrap();
        let la = Some(local.as_os_str());
        let real = local.join("Orchestrator");
        let mut aliases = vec![
            format!(r"{}\.", real.display()),
            format!(r"{}\other\..\Orchestrator", local.display()),
            format!(r"\\?\{}", real.display()),
            real.display().to_string().to_uppercase(),
        ];
        #[cfg(windows)]
        if let Some(short) = short_name(&real) {
            aliases.push(short); // only where 8.3 names are on for this volume
        }
        for a in &aliases {
            assert!(super::debug_home_problem(Some(OsStr::new(a)), None, la).is_some(), "{a}");
        }
        assert!(super::debug_home_problem(Some(local.join("other").as_os_str()), None, la).is_none(), "a scratch dir");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The 8.3 spelling of an existing path, if the volume has one.
    #[cfg(windows)]
    fn short_name(p: &std::path::Path) -> Option<String> {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: never a console window.
        let out = std::process::Command::new("cmd").creation_flags(0x0800_0000).raw_arg(format!("/d /c for %I in (\"{}\") do @echo %~sI", p.display())).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        (!s.is_empty() && !s.eq_ignore_ascii_case(&p.display().to_string())).then_some(s)
    }

    /// The auto-handoff default is written in three places: the settings default, the setting's
    /// description for set requests, and the Settings field's fallback in the UI. Keep them equal.
    #[test]
    fn auto_handoff_default_is_150000_everywhere() {
        assert_eq!(super::Settings::default().auto_handoff_at, 150_000);
        assert!(include_str!("app/setreq_app.rs").contains("(default 150000)"), "setreq_app.rs description");
        assert!(include_str!("../ui/app.js").contains("s.auto_handoff_at ?? 150000;"), "ui/app.js fallback");
    }

    /// `main` checks it first, in debug builds.
    #[test]
    fn main_refuses_a_debug_start_without_orch_home() {
        let src = include_str!("main.rs");
        let body = &src[src.find("fn main() {").expect("main")..];
        let mut lines = body.lines().skip(1).map(str::trim);
        assert_eq!(lines.next(), Some("#[cfg(debug_assertions)]"));
        assert_eq!(lines.next(), Some(r#"if let Some(e) = config::debug_home_problem(std::env::var_os("ORCH_HOME").as_deref(), std::env::var_os("APPDATA").as_deref(), std::env::var_os("LOCALAPPDATA").as_deref()) {"#));
        assert_eq!(lines.next(), Some(r#"eprintln!("{e}");"#));
        assert_eq!(lines.next(), Some("std::process::exit(2);"));
    }
}

pub fn effort_rank(e: &str) -> usize {
    EFFORTS.iter().position(|x| *x == e).map(|i| i + 1).unwrap_or(0)
}

#[cfg(test)]
mod atomic_tests {
    use std::time::{Duration, Instant};

    fn dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("orch-atomic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Opened like Python's open() on Windows: read and write sharing, no delete sharing,
    /// so the file can't be renamed over while this is held.
    #[cfg(windows)]
    fn hold(p: &std::path::Path) -> std::fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(p).unwrap()
    }

    #[test]
    fn write_atomic_replaces_and_leaves_no_temp() {
        let d = dir("replace");
        let p = d.join("instance.json");
        assert!(super::write_atomic(&p, "{\"port\": 1}", super::ATOMIC_BUDGET).unwrap());
        assert!(super::write_atomic(&p, "{\"port\": 2}", super::ATOMIC_BUDGET).unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"port\": 2}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A reader holding the file for 300 ms: the write lands by rename after it lets go.
    #[cfg(windows)]
    #[test]
    fn a_held_file_is_replaced_once_the_reader_lets_go() {
        let d = dir("held300");
        let p = d.join("instance.json");
        std::fs::write(&p, "{\"port\": 1}").unwrap();
        let held = hold(&p);
        let t0 = Instant::now();
        let reader = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        assert!(super::write_atomic(&p, "{\"port\": 2}", super::ATOMIC_BUDGET).unwrap(), "the write must land");
        assert!(t0.elapsed() >= Duration::from_millis(250), "it can't land while the reader holds the file");
        reader.join().unwrap();
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"port\": 2}");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no temp file left");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A reader parsing in a loop 1,000 times (each open blocks the rename while it reads)
    /// never sees invalid JSON, while a writer with a short budget keeps writing.
    #[cfg(windows)]
    #[test]
    fn a_reader_in_a_loop_never_sees_half_a_file() {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;
        let d = dir("loop");
        let p = d.join("instance.json");
        let body = |i: usize| serde_json::json!({"port": i, "token": "t".repeat(20_000 + i % 7)}).to_string();
        std::fs::write(&p, body(0)).unwrap();
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (p2, done2) = (p.clone(), done.clone());
        let writer = std::thread::spawn(move || {
            let mut i = 1;
            while !done2.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = super::write_atomic(&p2, &body(i), Duration::from_millis(5));
                i += 1;
            }
        });
        for n in 0..1000 {
            // An open in the instant of a rename is refused (sharing violation): a reader
            // retries it. What it must never get is a file that opens but doesn't parse.
            let end = Instant::now() + Duration::from_secs(5);
            let mut f = loop {
                match std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&p) {
                    Ok(f) => break f,
                    Err(e) if e.raw_os_error() == Some(32) && Instant::now() < end => std::thread::yield_now(),
                    Err(e) => panic!("read {n}: {e}"),
                }
            };
            let mut s = String::new();
            f.read_to_string(&mut s).unwrap();
            assert!(serde_json::from_str::<serde_json::Value>(&s).is_ok(), "read {n} saw invalid JSON ({} bytes)", s.len());
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
        writer.join().unwrap();
        let _ = std::fs::remove_dir_all(&d);
    }

    /// review-072s2a LOW: quit's delete is the last word. A writer still retrying (a reader
    /// holds the file) when quit runs never writes after it: it stops, and the text it
    /// carried (this run's port and token) never lands. With no writer running, a later
    /// writer writes nothing either.
    #[cfg(windows)]
    #[test]
    fn no_write_lands_after_quit_removed_the_file() {
        let d = dir("landing");
        let p = d.join("instance.json");
        std::fs::write(&p, "{\"port\": 1}").unwrap();
        let landing = std::sync::Arc::new(super::Landing::new());
        let held = hold(&p);
        let (p2, l2) = (p.clone(), landing.clone());
        let w = std::thread::spawn(move || l2.write_until_landed(&p2, "{\"port\": 3}", Duration::from_millis(50), Duration::from_millis(50), || {}));
        std::thread::sleep(Duration::from_millis(300));
        // Quit, while the writer is between tries (the held file can't be deleted yet).
        landing.remove(&p);
        drop(held);
        assert!(!w.join().unwrap().unwrap(), "the writer wrote after quit");
        std::thread::sleep(Duration::from_millis(200));
        assert_ne!(std::fs::read_to_string(&p).ok().as_deref(), Some("{\"port\": 3}"), "this run's port and token landed after quit");
        landing.remove(&p);
        assert!(!p.exists());
        assert!(!landing.write_until_landed(&p, "{\"port\": 4}", Duration::from_millis(50), Duration::from_millis(50), || {}).unwrap());
        assert!(!p.exists(), "written after quit");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A reader holding past the budget: the call reports busy, the old content is intact
    /// and no temp file is left. `Landing::write_until_landed` then says so once and lands
    /// the text after the reader lets go.
    #[cfg(windows)]
    #[test]
    fn a_reader_holding_past_the_budget_leaves_the_old_file_whole() {
        let d = dir("budget");
        let p = d.join("instance.json");
        std::fs::write(&p, "{\"port\": 1}").unwrap();
        let held = hold(&p);
        assert!(!super::write_atomic(&p, "{\"port\": 2}", Duration::from_millis(200)).unwrap(), "busy");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"port\": 1}", "old content intact");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no temp file left");
        let busy = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (p2, b2) = (p.clone(), busy.clone());
        let w = std::thread::spawn(move || {
            super::Landing::new().write_until_landed(&p2, "{\"port\": 3}", Duration::from_millis(50), Duration::from_millis(50), || {
                b2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            })
        });
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"port\": 1}", "still the old file while held");
        drop(held);
        assert!(w.join().unwrap().unwrap(), "landed");
        assert_eq!(busy.load(std::sync::atomic::Ordering::Relaxed), 1, "said busy once");
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"port\": 3}", "landed after the reader let go");
        assert_eq!(std::fs::read_dir(&d).unwrap().count(), 1, "no temp file left");
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod settings_durable_tests {
    use super::*;

    fn home(name: &str) -> Paths {
        let d = std::env::temp_dir().join(format!("orch-settings-durable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Paths { config_dir: d.clone(), data_dir: d }
    }

    fn kept(p: &Paths) -> Vec<Vec<u8>> {
        std::fs::read_dir(&p.config_dir).unwrap().flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with("settings.corrupt-"))
            .map(|e| std::fs::read(e.path()).unwrap()).collect()
    }

    /// An out-of-range `local_context` already in the saved file (hand-edited, or from an
    /// older build) is clamped when used, so a turn never gets a window outside the range.
    #[test]
    fn a_bad_saved_context_window_is_clamped_when_used() {
        let p = home("ctxclamp");
        let mut v = serde_json::to_value(Settings::default()).unwrap();
        v["local_context"] = serde_json::json!({"low": 1, "high": 99_999_999, "ok": 65536});
        std::fs::write(p.settings_file(), v.to_string()).unwrap();
        let s = Settings::load(&p);
        assert_eq!(s.local_context.get("low"), Some(&1), "the file's value is loaded as written");
        assert_eq!(s.local_context_for("low"), *LOCAL_CONTEXT_RANGE.start());
        assert_eq!(s.local_context_for("high"), *LOCAL_CONTEXT_RANGE.end());
        assert_eq!(s.local_context_for("ok"), 65536);
        assert_eq!(s.local_context_for("unlisted"), LOCAL_CONTEXT_DEFAULT);
        let _ = std::fs::remove_dir_all(&p.config_dir);
    }

    /// review-durable MED: a damaged settings.json silently became defaults (budget caps,
    /// gates and permissions reset). It loads the .bak, keeps the damaged file, and says so.
    #[test]
    fn a_damaged_settings_file_loads_its_backup_and_is_kept() {
        let p = home("bak");
        let good = Settings { local_slots: 7, ..Default::default() };
        std::fs::write(p.config_dir.join("settings.json.bak"), serde_json::to_string(&good).unwrap()).unwrap();
        std::fs::write(p.settings_file(), [0u8; 300]).unwrap();
        let s = Settings::load(&p);
        assert_eq!(s.local_slots, 7, "the backup was loaded");
        assert!(s.recovered_from.as_deref().is_some_and(|w| w.contains("settings.json.bak")), "{:?}", s.recovered_from);
        assert_eq!(kept(&p), vec![vec![0u8; 300]], "the damaged file is kept");
        let _ = std::fs::remove_dir_all(&p.config_dir);
    }

    #[test]
    fn a_damaged_settings_file_without_backups_is_kept_and_reported() {
        let p = home("nobak");
        std::fs::write(p.settings_file(), b"{\"local_slots\": 3,").unwrap();
        let s = Settings::load(&p);
        assert!(s.recovered_from.is_some(), "the user is told");
        assert_eq!(kept(&p), vec![b"{\"local_slots\": 3,".to_vec()]);
        let _ = std::fs::remove_dir_all(&p.config_dir);
    }

    #[test]
    fn a_first_run_writes_defaults_without_a_warning() {
        let p = home("first");
        let s = Settings::load(&p);
        assert_eq!(s.recovered_from, None);
        assert!(p.settings_file().exists());
        let _ = std::fs::remove_dir_all(&p.config_dir);
    }

    /// Brain v2 D10: where a project already has Claude Code memory files (in its own
    /// folder's or, for a linked worktree, its main checkout's memory folder), auto-memory
    /// stays on until the workspace answers the card: "off" turns it off, "keep" keeps it,
    /// anything else counts as unanswered. Listing only: no memory file is read.
    #[test]
    fn auto_memory_stays_on_until_card_answered() {
        let root = std::env::temp_dir().join(format!("orch-automem-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (cfg, main, wt) = (root.join("claude"), root.join("Main Repo"), root.join("main-wt"));
        std::fs::create_dir_all(main.join(".git").join("worktrees").join("wt")).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(main.join(".git").join("worktrees").join("wt").join("commondir"), "../..\n").unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", main.join(".git").join("worktrees").join("wt").display())).unwrap();
        let name: String = main.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        let mem = cfg.join("projects").join(name).join("memory");
        std::fs::create_dir_all(&mem).unwrap();
        let mut s = Settings::default();
        // No memory file yet: off at once, in the checkout and its worktree.
        assert!(s.auto_memory_off(&main, &cfg) && s.auto_memory_off(&wt, &cfg));
        // A memory file appears.
        std::fs::write(mem.join("MEMORY.md"), "- [x](x.md)").unwrap();
        assert!(super::has_claude_memory(&main, &cfg));
        for cwd in [&main, &wt, &main.join("sub")] {
            assert!(!s.auto_memory_off(cwd, &cfg), "{cwd:?}: on until the card is answered");
        }
        // "Not now" (no entry) and an unknown answer: still on.
        s.claude_memory.insert(main.to_string_lossy().into_owned(), "maybe".into());
        assert!(!s.auto_memory_off(&wt, &cfg));
        // Imported into the Brain: off, in the worktree too.
        s.claude_memory.insert(main.to_string_lossy().into_owned(), "off".into());
        assert!(s.auto_memory_off(&main, &cfg) && s.auto_memory_off(&wt, &cfg));
        s.claude_memory.insert(main.to_string_lossy().into_owned(), "keep".into());
        assert!(!s.auto_memory_off(&main, &cfg) && !s.auto_memory_off(&wt, &cfg));
        // Can't tell (a path Claude Code names differently): keep it on.
        s.claude_memory.clear();
        let odd = root.join("caf\u{e9}");
        std::fs::create_dir_all(&odd).unwrap();
        assert!(!s.auto_memory_off(&odd, &cfg));
        let _ = std::fs::remove_dir_all(&root);
    }
}
