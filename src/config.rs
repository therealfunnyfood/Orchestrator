//! Settings and app folders.
//!
//! Settings live in %APPDATA%\Orchestrator\settings.json (edited from the app's
//! Settings tab). Threads, transcripts and the WebView profile live in
//! %LOCALAPPDATA%\Orchestrator. ORCH_HOME overrides both, for testing.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const BACKENDS: [&str; 3] = ["plan", "api", "auto"];
pub const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Claude Code permission modes offered as permission levels, most to least access.
pub const PERMISSIONS: [&str; 5] = ["bypassPermissions", "auto", "acceptEdits", "manual", "plan"];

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
    /// Anthropic API key, used only by the `api` backend (and `auto` fallbacks).
    pub api_key: String,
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
    /// Pairing a client with `decide` (the native Allow dialog) is allowed. Off by default;
    /// window-only (`app::USER_ONLY_SETTINGS`). See `App::decide_pairing_on`.
    pub decide_pairing: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            api_key: String::new(),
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
            decide_pairing: false,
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

/// Write a file so readers never see it half-written: a temp file beside it, then a rename
/// over the old one (atomic on the same volume, on Windows too). The rename fails while a
/// reader holds the file open without delete sharing (Python's open(), Defender, the
/// indexer), so it's retried 10 times, 50 ms apart; then the file is written in place.
/// Ok(true) means that fallback was used (the caller should log it).
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<bool> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, text)?;
    for attempt in 0..10 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(false),
            Err(_) if attempt < 9 => std::thread::sleep(std::time::Duration::from_millis(50)),
            Err(_) => {}
        }
    }
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(path, text).map(|_| true)
}

/// Append a line to `<data dir>\orchestrator.log` (problems nobody else would see).
pub fn log_line(data_dir: &std::path::Path, line: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data_dir.join("orchestrator.log")) {
        let _ = writeln!(f, "{} {line}", chrono::Local::now().format("%Y-%m-%d %H:%M:%S"));
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

impl Settings {
    pub fn load(paths: &Paths) -> Settings {
        let file = paths.settings_file();
        if let Ok(text) = std::fs::read_to_string(&file) {
            if let Ok(s) = serde_json::from_str(&text) {
                return s;
            }
        }
        let s = Settings::default();
        let _ = s.save(paths);
        s
    }

    pub fn save(&self, paths: &Paths) -> std::io::Result<()> {
        let tmp = paths.settings_file().with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self).unwrap())?;
        std::fs::rename(tmp, paths.settings_file())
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
    #[test]
    fn write_atomic_replaces_and_leaves_no_temp() {
        let dir = std::env::temp_dir().join(format!("orch-atomic-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("instance.json");
        assert!(!super::write_atomic(&p, "{\"port\": 1}").unwrap());
        assert!(!super::write_atomic(&p, "{\"port\": 2}").unwrap());
        assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"port\": 2}");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // A reader holding the file open without delete sharing blocks the rename: after the
        // retries the file is still written (in place) and no temp file is left.
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let held = std::fs::OpenOptions::new().read(true).share_mode(1 | 2).open(&p).unwrap(); // read | write, no delete
            assert!(super::write_atomic(&p, "{\"port\": 3}").unwrap());
            drop(held);
            assert_eq!(std::fs::read_to_string(&p).unwrap(), "{\"port\": 3}");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
