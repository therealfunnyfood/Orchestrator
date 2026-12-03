//! Device preview S3 (docs/device-preview-design.md §3): the web screenshot. The panel's URL
//! is loaded fresh in a headless Edge (or Chrome) the app starts hidden, at the frame's size,
//! and saved as a PNG under `<ws>/.orchestrator/preview/`.
//!
//! - Only what the panel may show now (`super::shown`: a loopback URL, or the exact URL the
//!   user clicked "Load" on), never an agent-given URL. The app's own origin is refused.
//! - The argument list is fixed; the URL goes last, after Chromium's `--` switch terminator,
//!   and must start with `http://` or `https://`, so it can't become a flag.
//! - Started hidden through `run_hidden_in` with a fresh `Job` per screenshot (BELOW_NORMAL,
//!   KILL_ON_JOB_CLOSE): on a timeout, or when the browser exits, everything it started ends.
//! - A scratch profile per run (no cookies, no history), removed afterwards whatever happened.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use serde_json::{json, Value};

use super::{web, PreviewState, Shown};

pub const SCREENSHOT_TOOL: &str = "preview_screenshot";

/// How long the headless browser may take before it (and all it started) is ended.
pub const TIMEOUT: Duration = Duration::from_secs(30);

/// A mobile user agent of the engine that really renders (Chromium), so sites serve their
/// phone layout without claiming to be Safari.
const MOBILE_UA: &str = "Mozilla/5.0 (Linux; Android 14; Mobile) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Mobile Safari/537.36";

/// The flags every run gets, before the per-run ones (size, user agent, profile, output).
const FIXED_FLAGS: &[&str] = &[
    "--headless=new", "--hide-scrollbars", "--no-first-run", "--no-default-browser-check", "--disable-extensions",
    "--disable-sync", "--mute-audio",
];

/// `preview_screenshot`'s listing. The workspace comes from the caller's key in mcp.rs.
pub fn tool() -> Value {
    let devices: Vec<&str> = web::PRESETS.iter().map(|p| p.id).collect();
    json!({
        "name": SCREENSHOT_TOOL,
        "description": "Save a PNG of what this workspace's Device preview shows (web source; cloud screenshots are Unsupported) and return its path under .orchestrator/preview/ (you can read the image). The panel's URL is loaded fresh in a hidden headless Edge/Chrome at the phone size: Chromium, not WebKit or real iOS, and not the user's scroll or input state. Only a loopback URL or the URL the user clicked Load on is captured; set it with preview_open first. show:true also shows the image in your thread.",
        "inputSchema": {"type": "object", "properties": {
            "source": {"type": "string", "enum": ["web", "cloud"], "description": "web: the phone frame (the default, also while the panel shows the cloud device); cloud: Unsupported (agents can't capture the cloud device)"},
            "device": {"type": "string", "enum": devices, "description": "this size instead of the panel's (the panel isn't changed)"},
            "full_page": {"type": "boolean", "description": "not available for the web source (the phone-sized viewport is captured)"},
            "show": {"type": "boolean", "description": "also show the PNG in your thread"},
        }},
    })
}

/// An agent's `preview_screenshot` arguments: the `apply_view` message for a copy of the
/// panel's state (only `device`), and `show`. Only these names: never a URL or a workspace.
pub fn screenshot_args(args: &Value) -> Result<(Value, bool), String> {
    let empty = serde_json::Map::new();
    let obj = match args {
        Value::Null => &empty,
        Value::Object(o) => o,
        _ => return Err("arguments must be an object".into()),
    };
    let (mut msg, mut show) = (json!({}), false);
    for (k, v) in obj {
        match (k.as_str(), v) {
            ("source", Value::String(s)) if s == "web" => msg["source"] = v.clone(),
            ("source", Value::String(s)) if s == "cloud" => return Err(super::PreviewError::Unsupported(super::CLOUD_AGENT).to_string()),
            ("source", _) => return Err("source must be web or cloud".into()),
            ("device", _) => msg["device"] = v.clone(),
            ("full_page", Value::Bool(false)) => {}
            ("full_page", _) => return Err("full_page isn't available for the web source: the phone-sized viewport is captured".into()),
            ("show", Value::Bool(b)) => show = *b,
            ("show", _) => return Err("show must be true or false".into()),
            _ => return Err(format!("unknown field {k}")),
        }
    }
    Ok((msg, show))
}

/// The URL and size a screenshot of `st` uses: only what the panel may show now.
pub fn target(st: &PreviewState, app_port: u16, token: &str) -> Result<(String, u32, u32), String> {
    let url = match super::shown(st, app_port, token) {
        Shown::Frame(u) => u,
        Shown::Empty => return Err("the preview has no URL; set one with preview_open first".into()),
        Shown::NeedsLoad(host) => return Err(format!("the user hasn't loaded {host} in the preview")),
        Shown::Refused(e) => return Err(e),
    };
    let (_, w, h) = super::frame_size(st);
    Ok((url, w, h))
}

/// The browser's whole argument list: the fixed flags, then size, user agent, profile and
/// output, then `--` and the URL (nothing after `--` is read as a flag).
pub fn browser_args(url: &str, w: u32, h: u32, out: &Path, profile: &Path) -> Result<Vec<OsString>, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("only an http or https URL is loaded".into());
    }
    let mut a: Vec<OsString> = FIXED_FLAGS.iter().map(OsString::from).collect();
    a.push(format!("--window-size={w},{h}").into());
    a.push(format!("--user-agent={MOBILE_UA}").into());
    let mut p = OsString::from("--user-data-dir=");
    p.push(profile);
    a.push(p);
    let mut s = OsString::from("--screenshot=");
    s.push(out);
    a.push(s);
    a.push("--".into());
    a.push(url.into());
    Ok(a)
}

/// Headless Edge, else Chrome, from their install folders (never from PATH).
pub fn find_browser() -> Option<PathBuf> {
    // A plain `cargo test` must never start a real browser (a broken guard in a test would
    // load real hosts): only the opt-in hidden UI run may.
    if cfg!(test) && std::env::var("ORCH_UI_TESTS").as_deref() != Ok("hidden") {
        return None;
    }
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let mut c = vec![];
    for pf in [env("ProgramFiles(x86)"), env("ProgramFiles")].into_iter().flatten() {
        c.push(pf.join(r"Microsoft\Edge\Application\msedge.exe"));
    }
    for pf in [env("ProgramFiles"), env("ProgramFiles(x86)"), env("LOCALAPPDATA")].into_iter().flatten() {
        c.push(pf.join(r"Google\Chrome\Application\chrome.exe"));
    }
    c.into_iter().find(|p| p.is_file())
}

/// A per-run folder (the browser profile), removed on drop. The removal is retried briefly:
/// the job's processes end asynchronously after it closes.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(root: &Path) -> Result<Scratch, String> {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = root.join(format!("{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).map_err(|e| format!("scratch profile: {e}"))?;
        Ok(Scratch(dir))
    }
}

/// Delete profiles an earlier process left (an app crash): entries of `root` named
/// `<pid>-<n>` whose pid isn't this process. Nothing outside `root`, nothing else in it.
pub fn sweep_stale(root: &Path) {
    let me = std::process::id().to_string();
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some((pid, n)) = name.split_once('-') else { continue };
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if digits(pid) && digits(n) && pid != me && e.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() || !self.0.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    }
}

/// Run `exe args` hidden in a fresh job (BELOW_NORMAL): a timeout ends every process it
/// started. `stdin`: bytes written to the child's stdin (secrets go only this way).
pub fn run_in_job(exe: &Path, args: &[OsString], timeout: Duration, stdin: Option<Vec<u8>>) -> Result<(bool, String, String), String> {
    let job = crate::local_supervisor::Job::new().map_err(|e| format!("job object: {e}"))?;
    let mut c = Command::new(exe);
    c.args(args);
    crate::local_setup::run_hidden_in(c, timeout, Some(job), stdin)
}

/// One screenshot at a time, app-wide: an agent can't pile up browsers.
static BUSY: AtomicBool = AtomicBool::new(false);

struct Busy;

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::Release);
    }
}

/// Load `url` (from `target`) headless at `w`×`h` and save the PNG at `out`. The profile is
/// a fresh folder under `scratch_root`, removed afterwards.
pub fn screenshot(exe: &Path, url: &str, w: u32, h: u32, out: &Path, scratch_root: &Path, timeout: Duration) -> Result<(), String> {
    if BUSY.swap(true, Ordering::AcqRel) {
        return Err("another preview screenshot is running; try again in a moment".into());
    }
    let _busy = Busy;
    sweep_stale(scratch_root);
    let profile = Scratch::new(scratch_root)?;
    let args = browser_args(url, w, h, out, &profile.0)?;
    let ran = run_in_job(exe, &args, timeout, None).map_err(|e| format!("the headless browser: {e}"));
    drop(profile);
    let (ok, _, stderr) = ran?;
    let png = std::fs::read(out).unwrap_or_default();
    if png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Ok(());
    }
    let _ = std::fs::remove_file(out);
    let last = stderr.lines().rev().find(|l| !l.trim().is_empty()).unwrap_or("");
    let last = crate::vault::redact_clip(last, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(200)).0;
    Err(format!("the headless browser didn't save a screenshot ({}{})", if ok { "it exited normally" } else { "it failed" }, if last.is_empty() { String::new() } else { format!(": {last}") }))
}

/// What `preview_screenshot` tells the agent: where the PNG is and the honest caveats.
pub fn result(path: &Path, url: &str, w: u32, h: u32) -> String {
    json!({
        "path": path.to_string_lossy(), "source": "web", "real_ios": false, "url": url, "w": w, "h": h,
        "engine": "Chromium (headless Edge/Chrome), not WebKit or real iOS",
        "note": "Loaded fresh in an empty profile (no cookies): not the user's scroll or input state. Redirects after the first load aren't checked.",
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PORT: u16 = 7431;
    const TOK: &str = "tok-0123456789abcdef0123456789abcdef";

    fn root(name: &str) -> PathBuf {
        let r = std::env::temp_dir().join(format!("orch-headless-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&r);
        std::fs::create_dir_all(&r).unwrap();
        r
    }

    /// The browser only ever gets the fixed flags, the size/UA/profile/output flags the app
    /// builds, then `--` and the URL, last. A URL that isn't http(s), like one starting with
    /// `--`, never gets that far.
    #[test]
    fn the_argument_list_is_fixed_and_the_url_comes_last() {
        let (out, prof) = (Path::new(r"C:\ws\.orchestrator\preview\a.png"), Path::new(r"C:\scratch\1-0"));
        let a = browser_args("http://localhost:5173/x?y=1", 390, 844, out, prof).unwrap();
        let a: Vec<String> = a.iter().map(|s| s.to_string_lossy().to_string()).collect();
        let n = a.len();
        assert_eq!(a[n - 2..], ["--".to_string(), "http://localhost:5173/x?y=1".to_string()]);
        assert_eq!(a.iter().filter(|s| *s == "--").count(), 1);
        assert_eq!(a[..FIXED_FLAGS.len()], FIXED_FLAGS.iter().map(|s| s.to_string()).collect::<Vec<_>>()[..]);
        assert_eq!(
            a[FIXED_FLAGS.len()..n - 2],
            ["--window-size=390,844".to_string(), format!("--user-agent={MOBILE_UA}"), r"--user-data-dir=C:\scratch\1-0".to_string(), r"--screenshot=C:\ws\.orchestrator\preview\a.png".to_string()]
        );
        assert!(a.iter().all(|s| !s.contains("remote-debugging")));
        for bad in ["--remote-debugging-port=9222", "-x", "--", "file:///C:/Windows/win.ini", "javascript:alert(1)", " http://localhost/"] {
            assert!(browser_args(bad, 390, 844, out, prof).is_err(), "{bad}");
        }
    }

    /// §3: only a loopback URL or the exact URL the user loaded is captured. The app's own
    /// origin (a saved URL whose port became the app's), a LAN IP, a public host, `file:`, a
    /// userinfo trick and a flag-shaped URL are refused, whatever the state file says.
    #[test]
    fn only_what_the_panel_may_show_is_captured() {
        let st = |url: &str, approved: &str| PreviewState { web_url: url.into(), web_url_approved: approved.into(), ..Default::default() };
        for (url, approved) in [
            (format!("http://127.0.0.1:{PORT}/"), String::new()),
            (format!("http://localhost:{PORT}/api/state"), String::new()),
            (format!("http://127.0.0.1:{PORT}/"), format!("http://127.0.0.1:{PORT}/")),
            ("http://192.168.1.20:3000/".into(), String::new()),
            ("https://example.com/".into(), String::new()),
            ("https://example.com/other".into(), "https://example.com/".into()),
            ("file:///C:/Windows/win.ini".into(), String::new()),
            ("http://127.0.0.1@evil.example/".into(), String::new()),
            ("--remote-debugging-port=9222".into(), "--remote-debugging-port=9222".into()),
            (format!("http://localhost:5173/?t={TOK}"), String::new()),
            (String::new(), String::new()),
        ] {
            assert!(target(&st(&url, &approved), PORT, TOK).is_err(), "{url} (approved {approved:?})");
        }
        let e = target(&st("https://example.com/", ""), PORT, TOK).unwrap_err();
        assert!(e.contains("hasn't loaded example.com"), "{e}");
        let (w, h) = (web::PRESETS[0].w, web::PRESETS[0].h);
        assert_eq!(target(&st("http://localhost:5173/", ""), PORT, TOK).unwrap(), ("http://localhost:5173/".into(), w, h));
        assert_eq!(target(&st("https://example.com/", "https://example.com/"), PORT, TOK).unwrap().0, "https://example.com/");
        let mut land = st("http://127.0.0.1:8080/", "");
        land.orientation = "landscape".into();
        assert_eq!(target(&land, PORT, TOK).unwrap(), ("http://127.0.0.1:8080/".into(), h, w));
    }

    #[test]
    fn only_the_listed_arguments_are_taken() {
        // An explicit web source captures the web frame even while the panel shows the cloud.
        assert_eq!(screenshot_args(&json!({"device": "iphone-se", "show": true, "source": "web", "full_page": false})).unwrap(), (json!({"device": "iphone-se", "source": "web"}), true));
        assert_eq!(screenshot_args(&Value::Null).unwrap(), (json!({}), false));
        for bad in [json!({"url": "http://localhost:1/"}), json!({"workspace": "x"}), json!({"source": "cloud"}), json!({"full_page": true}), json!({"show": "yes"}), json!([1])] {
            assert!(screenshot_args(&bad).is_err(), "{bad}");
        }
    }

    /// The listing is honest (S6): both sources are named, and cloud says Unsupported.
    #[test]
    fn the_listing_says_cloud_screenshots_are_unsupported() {
        let t = tool();
        assert_eq!(t["inputSchema"]["properties"]["source"]["enum"], json!(["web", "cloud"]));
        let all = t.to_string();
        assert!(all.contains("Unsupported") && !all.contains("only source"), "{all}");
    }

    /// A timeout ends the whole process tree (the job), not just the process the app
    /// started, and the scratch profile goes even while a child had a file open in it. cmd.exe
    /// starts ping with a file in the profile as its output: while ping runs, the folder
    /// can't be removed.
    #[test]
    fn a_timeout_ends_every_process_it_started_and_the_profile_goes() {
        let r = root("tree");
        let profile = Scratch::new(&r).unwrap();
        let dir = profile.0.clone();
        let lock = dir.join("held.txt");
        let args: Vec<OsString> = vec!["/d".into(), "/c".into(), format!("ping -n 30 127.0.0.1 >> {}", lock.display()).into()];
        let t = std::time::Instant::now();
        let e = run_in_job(&crate::local_setup::system_tool("cmd.exe"), &args, Duration::from_millis(1500), None).unwrap_err();
        assert!(e.contains("timed out"), "{e}");
        assert!(lock.exists(), "the child never started, so the test proves nothing");
        drop(profile);
        assert!(!dir.exists(), "a child outlived the timeout and kept the profile open");
        assert!(t.elapsed() < Duration::from_secs(10));
        let _ = std::fs::remove_dir_all(&r);
    }

    /// Without the hidden-UI opt-in, tests never find a browser, so a broken guard can't start
    /// a real one.
    #[test]
    fn tests_find_no_browser_without_the_opt_in() {
        if std::env::var("ORCH_UI_TESTS").as_deref() != Ok("hidden") {
            assert!(find_browser().is_none());
        }
    }

    /// Profiles an earlier (crashed) process left are removed at the next shot; this
    /// process's own, other files and folders elsewhere are not touched.
    #[test]
    fn profiles_left_by_a_crash_are_swept() {
        let r = root("sweep");
        let scratch = r.join("profiles");
        let mine = format!("{}-7", std::process::id());
        for d in ["1-0", "99999-3", &mine, "keep-me"] {
            std::fs::create_dir_all(scratch.join(d)).unwrap();
        }
        std::fs::write(scratch.join("5-5"), b"a file").unwrap();
        std::fs::create_dir_all(r.join("1-0")).unwrap();
        sweep_stale(&scratch);
        let mut left: Vec<String> = std::fs::read_dir(&scratch).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        left.sort();
        let mut want = vec![mine, "keep-me".to_string(), "5-5".to_string()];
        want.sort();
        assert_eq!(left, want);
        assert!(r.join("1-0").exists(), "swept outside the scratch folder");
        let _ = std::fs::remove_dir_all(&r);
    }

    /// When the browser fails (here: something that isn't a browser), no PNG is claimed and
    /// the scratch profile is still removed.
    #[test]
    fn a_failed_run_leaves_no_profile_and_no_png() {
        let r = root("fail");
        let out = r.join("shot.png");
        let scratch = r.join("profiles");
        let e = screenshot(&crate::local_setup::system_tool("cmd.exe"), "http://localhost:5173/", 390, 844, &out, &scratch, Duration::from_secs(10)).unwrap_err();
        assert!(e.contains("didn't save a screenshot"), "{e}");
        assert!(!out.exists());
        assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0, "the scratch profile was left behind");
        let _ = std::fs::remove_dir_all(&r);
    }

    /// Real headless Edge/Chrome against a loopback page (hidden: --headless, CREATE_NO_WINDOW,
    /// in a job). Ignored by default; run with
    /// `ORCH_UI_TESTS=hidden cargo test preview::headless::tests::real_headless -- --ignored`.
    #[test]
    #[ignore]
    fn real_headless_browser_saves_a_png() {
        use std::io::{Read, Write};
        let exe = find_browser().expect("no Edge or Chrome installed");
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                let mut s = s;
                let mut b = [0u8; 4096];
                let _ = s.read(&mut b);
                let body = "<html><body style='background:#c33'><h1>preview</h1></body></html>";
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            }
        });
        let r = root("real");
        let (out, scratch) = (r.join("shot.png"), r.join("profiles"));
        screenshot(&exe, &format!("http://127.0.0.1:{port}/"), 390, 844, &out, &scratch, TIMEOUT).unwrap();
        let img = image::open(&out).unwrap();
        assert_eq!((img.width(), img.height()), (390, 844));
        assert_eq!(std::fs::read_dir(&scratch).unwrap().count(), 0, "the scratch profile was left behind");
        let _ = std::fs::remove_dir_all(&r);
    }
}
