//! The device preview's HTTP client (docs/device-preview-design.md §8, D1): `curl.exe` from
//! System32, run hidden in its own `Job` at BELOW_NORMAL with a timeout. The `Http` trait
//! wraps it so tests use a fake.
//!
//! - The client is pinned to one API base (a `&'static str` set where it's built, e.g. the
//!   Appetize API). A request names only a path under it, checked to a plain charset, so no
//!   input can change the scheme, host or port.
//! - Everything request-specific (URL, method, headers with the token, form fields, the file)
//!   goes to curl as a config on **stdin** (`-K -`). The command line is fixed and holds no
//!   secret; nothing is put in the environment or a temp file.
//! - `-q` first (no `.curlrc`), `--proto =https`, no `-L` (a redirect is never followed, so the
//!   token can't be carried to another host), `--max-time`, `--max-filesize`, `-g` (no URL
//!   globbing). Response bodies are capped at `BODY_CAP` bytes.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use super::headless::run_in_job;

/// The most response body kept, in characters (larger bodies are cut after redaction); curl
/// itself stops at `DOWNLOAD_CAP` bytes.
pub const BODY_CAP: usize = 64 * 1024;
const DOWNLOAD_CAP: u64 = 1024 * 1024;
/// Added to the request's own limit (curl's `--max-time`) before the process is killed.
const KILL_GRACE: Duration = Duration::from_secs(10);
/// What curl prints after the body (`-w`): a line with the HTTP status ("000": no response).
const STATUS_MARK: &str = "\n@@orch-http-status:";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Get,
    Post,
    Delete,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    /// Under the client's base, e.g. `/apps/abc123`: `/` then `[A-Za-z0-9_.-/]`, no `..` or `//`.
    pub path: String,
    /// Multipart text fields (`--form-string`: a value is never read as `@file`).
    pub form: Vec<(&'static str, String)>,
    /// The multipart `file` part: a path the caller already checked (`check_upload`).
    pub file: Option<PathBuf>,
    pub timeout: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    /// Redacted (`vault::redact_clip`), at most `BODY_CAP` characters. The caller still cleans
    /// any text it shows (`appetize::clean`: the key itself, one line, short).
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HttpError {
    /// No HTTP response (can't connect, DNS, TLS). The text is curl's, unredacted.
    Offline(String),
    Timeout,
    /// The request was refused before anything ran (bad path or value, curl too old/missing).
    Refused(String),
}

pub trait Http: Send + Sync {
    /// Send `req` with `X-API-KEY: <key>` (the key only ever goes into curl's stdin config).
    fn send(&self, key: &str, req: &Request) -> Result<Response, HttpError>;
}

/// The real client: curl.exe pinned to `base`.
pub struct Curl {
    base: &'static str,
    exe: PathBuf,
}

impl Curl {
    pub fn new(base: &'static str) -> Curl {
        Curl { base, exe: crate::local_setup::system_tool("curl.exe") }
    }
}

/// `/`, then `A-Z a-z 0-9 _ . - /` only, with no empty or `.`/`..` segment: nothing that could
/// leave the base (`@`, `?`, `#`, `:`, `\`, `%`, spaces, globbing brackets, `//`, `..`).
pub fn check_path(p: &str) -> Result<(), String> {
    let ok = p.len() <= 512
        && p.starts_with('/')
        && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-/".contains(&b))
        && p.split('/').skip(1).all(|s| !s.is_empty() && s != "." && s != "..");
    if ok { Ok(()) } else { Err("refused: not a plain API path".into()) }
}

/// A value inside a curl config `"..."`: `\` and `"` escaped; control characters refused (a
/// newline would start a new config line).
fn quote(v: &str) -> Result<String, String> {
    if v.chars().any(|c| c.is_control()) {
        return Err("refused: a value has a control character".into());
    }
    Ok(format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")))
}

/// The config curl reads from stdin. The only place the key is written.
pub fn config(base: &str, key: &str, req: &Request) -> Result<String, String> {
    check_path(&req.path)?;
    if key.is_empty() || !key.bytes().all(|b| (0x21..0x7f).contains(&b) && b != b'"' && b != b'\\') {
        return Err("refused: the token has characters a header can't carry".into());
    }
    let mut c = format!("url = {}\n", quote(&format!("{base}{}", req.path))?);
    if req.method == Method::Delete {
        c.push_str("request = \"DELETE\"\n");
    } else if req.method == Method::Post && req.form.is_empty() && req.file.is_none() {
        c.push_str("request = \"POST\"\n");
    }
    c.push_str(&format!("header = {}\n", quote(&format!("X-API-KEY: {key}"))?));
    c.push_str("header = \"Accept: application/json\"\n");
    for (k, v) in &req.form {
        if k.is_empty() || !k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
            return Err("refused: bad form field name".into());
        }
        c.push_str(&format!("form-string = {}\n", quote(&format!("{k}={v}"))?));
    }
    if let Some(f) = &req.file {
        let s = f.to_str().filter(|s| s.is_ascii() && !s.contains(['"', ';', ',']));
        let s = s.ok_or("refused: the file's path has characters curl can't take in a form (\" ; , or non-ASCII); move or rename it")?;
        c.push_str(&format!("form = {}\n", quote(&format!("file=@{s}"))?));
    }
    Ok(c)
}

/// curl's fixed command line: no URL, header, field or path; all of that is in `config`.
pub fn args(timeout: Duration) -> Vec<OsString> {
    let mut a: Vec<OsString> = ["-q", "-K", "-", "-sS", "--fail-with-body", "-g", "--proto", "=https", "--proto-redir", "=https", "--max-redirs", "0"]
        .iter()
        .map(OsString::from)
        .collect();
    a.extend(["--max-time".into(), timeout.as_secs().max(1).to_string().into()]);
    a.extend(["--max-filesize".into(), DOWNLOAD_CAP.to_string().into()]);
    a.extend(["-w".into(), format!("{}%{{http_code}}", STATUS_MARK.replace('\n', "\\n")).into()]);
    a
}

/// Split curl's stdout into the body (redacted, then capped at `BODY_CAP` characters) and
/// the status from `-w`.
pub fn parse(stdout: &str) -> Option<(u16, String)> {
    let (body, code) = stdout.rsplit_once(STATUS_MARK)?;
    let code: u16 = code.trim().parse().ok()?;
    let (body, _) = crate::vault::redact_clip(body, crate::vault::Shape::AsIs, crate::vault::Cut::Chars(BODY_CAP));
    Some((code, body))
}

/// `curl --version` is at least 7.76 (`--fail-with-body`) (§6). A definite answer (new enough
/// or too old) is remembered; a run that gave no version (a slow start, a timeout) is asked
/// again on the next request.
fn version_ok(exe: &Path) -> Result<(), String> {
    static VERDICT: OnceLock<Result<(), String>> = OnceLock::new();
    cached_version(&VERDICT, || run_in_job(exe, &["--version".into()], Duration::from_secs(15), None).map(|(_, out, _)| out))
}

fn cached_version(cell: &OnceLock<Result<(), String>>, run: impl FnOnce() -> Result<String, String>) -> Result<(), String> {
    if let Some(v) = cell.get() {
        return v.clone();
    }
    let out = run().map_err(|e| format!("curl.exe: {e}"))?;
    match version_verdict(&out) {
        Some(v) => cell.get_or_init(|| v).clone(),
        None => Err("curl.exe didn't say its version".into()),
    }
}

/// `curl --version`'s first line ("curl 8.4.0 ...") as a verdict; None if it isn't one.
fn version_verdict(out: &str) -> Option<Result<(), String>> {
    let mut w = out.split_whitespace();
    if w.next() != Some("curl") {
        return None;
    }
    let mut n = w.next()?.split('.').map(|p| p.parse::<u32>().ok());
    let (major, minor) = (n.next()??, n.next()??);
    Some(if (major, minor) >= (7, 76) { Ok(()) } else { Err("curl.exe is too old (needs 7.76+)".into()) })
}

impl Http for Curl {
    fn send(&self, key: &str, req: &Request) -> Result<Response, HttpError> {
        let cfg = config(self.base, key, req).map_err(HttpError::Refused)?;
        version_ok(&self.exe).map_err(HttpError::Refused)?;
        let (_, out, err) = match run_in_job(&self.exe, &args(req.timeout), req.timeout + KILL_GRACE, Some(cfg.into_bytes())) {
            Ok(r) => r,
            Err(e) if e.starts_with("timed out") => return Err(HttpError::Timeout),
            Err(e) => return Err(HttpError::Refused(format!("curl.exe: {e}"))),
        };
        match parse(&out) {
            Some((0, _)) | None if err.contains("timed out") || err.contains("Timeout") => Err(HttpError::Timeout),
            Some((0, _)) | None => Err(HttpError::Offline(err.trim().to_string())),
            Some((status, body)) => Ok(Response { status, body }),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::sync::Mutex;

    pub const KEY: &str = "fakekey_Q7w9Z2x4V6";

    /// Records each request; answers from a queue (or 200 `{}`).
    #[derive(Default)]
    pub struct Fake {
        pub sent: Mutex<Vec<(String, Request)>>,
        pub replies: Mutex<Vec<Result<Response, HttpError>>>,
    }

    impl Fake {
        pub fn reply(self, r: Result<Response, HttpError>) -> Fake {
            self.replies.lock().unwrap().push(r);
            self
        }
    }

    impl Http for Fake {
        fn send(&self, key: &str, req: &Request) -> Result<Response, HttpError> {
            self.sent.lock().unwrap().push((key.to_string(), req.clone()));
            let mut q = self.replies.lock().unwrap();
            if q.is_empty() { Ok(Response { status: 200, body: "{}".into() }) } else { q.remove(0) }
        }
    }

    fn get(path: &str) -> Request {
        Request { method: Method::Get, path: path.into(), form: vec![], file: None, timeout: Duration::from_secs(5) }
    }

    /// The host is pinned: no path can move the URL off the base (mutation: drop `check_path`
    /// and these build a config).
    #[test]
    fn a_path_can_never_leave_the_pinned_base() {
        for bad in ["", "apps", "//evil.example/x", "/../x", "/apps/../../x", "/./apps", "@evil.example/x", "/apps@evil.example", "/apps?x=1", "/apps#x",
            "/apps\nurl = \"https://evil.example\"", "/a b", "/a{b,c}", "/a[1-2]", "/a%2e%2e", "/a\\b", "https://evil.example/x", "/apps:443", "/apps/"]
        {
            assert!(config("https://api.appetize.io/v1", KEY, &get(bad)).is_err(), "{bad:?} is refused");
        }
        let c = config("https://api.appetize.io/v1", KEY, &get("/apps/abc-123_X")).unwrap();
        assert_eq!(c.lines().next().unwrap(), "url = \"https://api.appetize.io/v1/apps/abc-123_X\"");
        assert_eq!(c.lines().filter(|l| l.starts_with("url")).count(), 1);
    }

    /// The key goes only into the stdin config, quoted, and no value can add a config line.
    #[test]
    fn the_key_is_only_in_the_config_and_values_cannot_inject_lines() {
        let mut r = get("/apps");
        r.method = Method::Post;
        r.form = vec![("platform", "ios\nurl = \"https://evil.example\"".into())];
        assert!(config("https://api.appetize.io/v1", KEY, &r).is_err(), "a newline in a field");
        r.form = vec![("platform", "@C:\\secret.txt".into())];
        let c = config("https://api.appetize.io/v1", KEY, &r).unwrap();
        assert!(c.contains("form-string = \"platform=@C:\\\\secret.txt\""), "a text field never reads a file: {c}");
        assert!(c.contains(&format!("header = \"X-API-KEY: {KEY}\"")));
        assert!(config("https://api.appetize.io/v1", "bad\nkey", &r).is_err());
        assert!(config("https://api.appetize.io/v1", "bad\"key", &r).is_err());
        let a: Vec<String> = args(Duration::from_secs(30)).iter().map(|s| s.to_string_lossy().into_owned()).collect();
        assert_eq!(a[..3], ["-q", "-K", "-"], "no .curlrc; the config is stdin");
        assert!(!a.iter().any(|s| s.contains(KEY) || s.contains("appetize") || s == "-L" || s == "--location"));
        assert!(a.windows(2).any(|w| w == ["--proto", "=https"]) && a.windows(2).any(|w| w == ["--max-time", "30"]));
        r.file = Some(PathBuf::from("C:\\ws\\a;type=x.apk"));
        r.form.clear();
        assert!(config("https://api.appetize.io/v1", KEY, &r).is_err(), "a form-special character in the path");
        // The file line is quoted like every value: backslashes doubled, no raw newline.
        r.file = Some(PathBuf::from("C:\\ws\\new\\app.apk"));
        let c = config("https://api.appetize.io/v1", KEY, &r).unwrap();
        assert!(c.lines().any(|l| l == "form = \"file=@C:\\\\ws\\\\new\\\\app.apk\""), "{c}");
        r.file = Some(PathBuf::from("C:\\ws\\a\nurl = https://evil.example/\\b.apk"));
        assert!(config("https://api.appetize.io/v1", KEY, &r).is_err(), "a newline in the file's path");
    }

    #[test]
    fn bodies_are_capped_and_the_status_parsed() {
        let big = "é".repeat(BODY_CAP);
        let (s, b) = parse(&format!("{big}{STATUS_MARK}401")).unwrap();
        assert_eq!(s, 401);
        assert!(b.chars().count() <= BODY_CAP);
        assert_eq!(parse(&format!("{STATUS_MARK}000")).unwrap().0, 0);
        assert!(parse("no mark").is_none());
    }

    /// Command lines of this process's curl.exe children (CIM, hidden PowerShell).
    fn curl_children() -> Vec<(u32, String)> {
        use std::os::windows::process::CommandExt;
        let q = format!(
            "Get-CimInstance Win32_Process -Filter \"Name='curl.exe' AND ParentProcessId={}\" | ForEach-Object {{ \"$($_.ProcessId)`t$($_.CommandLine)\" }}",
            std::process::id()
        );
        let o = std::process::Command::new("powershell.exe").args(["-NoProfile", "-Command", &q]).creation_flags(0x0800_0000).output().unwrap();
        String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split_once('\t')).filter_map(|(p, c)| Some((p.trim().parse().ok()?, c.to_string()))).collect()
    }

    /// The real curl.exe against a scratch loopback listener that never answers the TLS
    /// handshake (no network off this machine): while it waits, its command line has no key
    /// and it runs BELOW_NORMAL in a job; then the request's time limit ends it.
    /// Mutations: key in argv, no Job, no time limit.
    #[test]
    fn real_curl_keeps_the_key_off_the_command_line_and_runs_in_a_job_with_a_limit() {
        use windows_sys::Win32::System::JobObjects::IsProcessInJob;
        use windows_sys::Win32::System::Threading::*;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base: &'static str = Box::leak(format!("https://127.0.0.1:{}/v1", l.local_addr().unwrap().port()).into_boxed_str());
        let held = std::thread::spawn(move || {
            let (s, _) = l.accept().unwrap();
            std::thread::sleep(Duration::from_secs(40));
            drop(s);
        });
        let started = std::time::Instant::now();
        let req = Request { timeout: Duration::from_secs(4), ..get("/apps") };
        let t = std::thread::spawn(move || Curl::new(base).send(KEY, &req));
        let mut seen = Vec::new();
        for _ in 0..40 {
            seen = curl_children();
            if !seen.is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let (pid, line) = seen.into_iter().next().expect("curl.exe is running");
        assert!(!line.contains(KEY) && line.contains(" -K -"), "{line}");
        // SAFETY: read-only queries on a handle we open and close.
        let (prio, in_job) = unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            assert!(!h.is_null());
            let mut j = 0;
            IsProcessInJob(h, std::ptr::null_mut(), &mut j);
            let p = GetPriorityClass(h);
            windows_sys::Win32::Foundation::CloseHandle(h);
            (p, j != 0)
        };
        assert!(in_job && prio == BELOW_NORMAL_PRIORITY_CLASS, "in a job at BELOW_NORMAL ({prio:#x})");
        let r = t.join().unwrap();
        assert!(matches!(r, Err(HttpError::Timeout) | Err(HttpError::Offline(_))), "{r:?}");
        assert!(started.elapsed() < Duration::from_secs(10), "ended by curl's --max-time (4 s), not the kill grace or the listener");
        drop(held);
    }

    /// A definite version answer is remembered, "too old" included; a run that gave no
    /// version (a slow start, a timeout) is asked again next time.
    #[test]
    fn a_definite_curl_version_is_remembered_a_failed_run_is_not() {
        assert_eq!(version_verdict("curl 8.4.0 (Windows) libcurl/8.4.0"), Some(Ok(())));
        assert_eq!(version_verdict("curl 7.76.0 (x86_64-pc-win32)"), Some(Ok(())));
        assert!(matches!(version_verdict("curl 7.55.1 (Windows) libcurl/7.55.1"), Some(Err(_))));
        assert_eq!(version_verdict(""), None);
        assert_eq!(version_verdict("Access is denied."), None);
        let runs = std::cell::Cell::new(0);
        let cell = OnceLock::new();
        let probe = |out: Result<&str, &str>| { runs.set(runs.get() + 1); out.map(str::to_string).map_err(str::to_string) };
        assert!(cached_version(&cell, || probe(Err("timed out"))).is_err());
        assert!(cached_version(&cell, || probe(Ok(""))).is_err());
        assert_eq!(runs.get(), 2, "a failed run isn't remembered");
        assert!(cached_version(&cell, || probe(Ok("curl 7.55.1 (Windows)"))).is_err());
        assert!(cached_version(&cell, || probe(Ok("curl 8.4.0"))).is_err(), "too old is remembered");
        assert_eq!(runs.get(), 3, "no run after a definite answer");
        let ok = OnceLock::new();
        assert!(cached_version(&ok, || probe(Ok("curl 8.4.0"))).is_ok());
        assert!(cached_version(&ok, || probe(Err("x"))).is_ok());
        assert_eq!(runs.get(), 4);
    }
}
