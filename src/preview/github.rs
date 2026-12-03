//! Build step: the iOS simulator build on GitHub Actions (docs/device-preview-design.md §1c,
//! §3, §6, S7). The workflow template, the checks on every value that reaches GitHub, the
//! client (dispatch, find the run, its artifact, the download) and the build pipeline.
//!
//! - Fail-closed allowlists: the repo owner/name, workflow file name, ref, kind, scheme and
//!   project each match a strict pattern, checked again right before every request. The
//!   request id is app-made hex.
//! - Requests go through `http::Http` pinned to `API_BASE` with `Authorization: Bearer`; the
//!   token is read from the vault at request time and goes only into curl's stdin config.
//!   GitHub answers the artifact download with a redirect to a short-lived signed URL: its
//!   host must be one of `DOWNLOAD_HOSTS`, and it's fetched with **no** token
//!   (`Http::download`), https only, capped at `ARTIFACT_MAX`.
//! - The artifact zip must hold exactly one entry, `ENTRY`, nothing else and no path; it's
//!   extracted by `tar.exe` (System32, hidden, in a Job) into an empty scratch folder, which
//!   must then hold just that plain file (no link), within the cap.
//! - Every text from GitHub or curl that may reach the user, an agent, the state or a log
//!   passes `clean` (the token replaced, every stored secret redacted, one line).

use super::http::{Auth, Http, HttpError, Method, Request, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const API_BASE: &str = "https://api.github.com";
/// The vault (app-level) name of the token (fine-grained PAT: Actions read/write, Contents read).
pub const TOKEN: &str = "GITHUB_PREVIEW_TOKEN";
/// The workflow file name "Add workflow" writes (under `.github/workflows/`) by default.
pub const WORKFLOW: &str = "ios-sim-build.yml";
pub const TEMPLATE: &str = include_str!("ios-sim-build.yml");
pub const ARTIFACT: &str = "ios-simulator-app";
/// The one entry the artifact zip may hold (the zipped simulator `.app`).
pub const ENTRY: &str = "app-simulator.zip";
pub const ARTIFACT_MAX: u64 = super::appetize::UPLOAD_MAX;
pub const KINDS: &[&str] = &["xcode", "flutter", "expo", "react-native"];
pub const COST: &str = "Free on public repos. On private repos macOS runner minutes are metered and count at a higher rate than Linux. Check GitHub's billing page for your plan.";
/// Where GitHub's artifact download redirects to (a signed URL that needs no token).
const DOWNLOAD_HOSTS: &[&str] = &[".actions.githubusercontent.com", ".blob.core.windows.net"];
pub const POLL: Duration = Duration::from_secs(15);
pub const POLL_FOR: Duration = Duration::from_secs(60 * 60);
const T_SHORT: Duration = Duration::from_secs(30);
const T_DOWNLOAD: Duration = Duration::from_secs(1800);
const NO_TOKEN: &str = "No GitHub token yet: add GITHUB_PREVIEW_TOKEN under Cloud device tokens";

/// The agent tool (§3). Which workspace comes from the caller's key in mcp.rs; the repo is
/// the one the user set in the window, never an argument.
pub const BUILD_TOOL: &str = "preview_build";

pub fn build_tool() -> Value {
    json!({
        "name": BUILD_TOOL,
        "description": format!("iOS preview builds on GitHub Actions for this workspace (the repo and workflow the user set in the Device preview tab). action start: asks the user in Needs you to approve a build (nothing runs until they do, unless they allowed agents to start preview builds); when it finishes, the app downloads the simulator build and uploads it to the cloud device. action status: the latest build's state. action upload: send a local .apk or .app.zip inside this workspace to the cloud device (Appetize). {COST}"),
        "inputSchema": {"type": "object", "properties": {
            "action": {"type": "string", "enum": ["start", "status", "upload"]},
            "kind": {"type": "string", "enum": KINDS, "description": "start: the project type (default xcode)"},
            "scheme": {"type": "string", "description": "start: the Xcode scheme (default: the project's name)"},
            "project": {"type": "string", "description": "start: relative path to the .xcodeproj or .xcworkspace (default: found in the repo root or ios/)"},
            "ref": {"type": "string", "description": "start: branch or tag (default main); the workflow file must be pushed there"},
            "why": {"type": "string", "description": "start: one line for the user's approval card"},
            "path": {"type": "string", "description": "upload: the file, relative to the workspace"},
        }, "required": ["action"]},
    })
}

/// The app's build worker (S7): the token is read from the vault here, at request time
/// (only `src/preview/*` reads app-level tokens); then `build`.
pub fn run_for_app(http: &dyn Http, vault: &crate::vault::Vault, repo: &Repo, a: &BuildArgs, rid: &str, dir: &Path, hooks: &Hooks) -> Result<PathBuf, String> {
    let key = || vault.get_app(TOKEN);
    let gh = Github { http, key: &key };
    build(&gh, repo, a, rid, dir, &crate::local_setup::system_tool("tar.exe"), hooks)
}

/// Workspaces with a build worker running (one per workspace; not saved, so a restart never
/// shows a dead build as running).
static RUNNING: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

pub fn running(ws: &str) -> bool {
    RUNNING.lock().unwrap().contains(ws)
}

/// Held while `ws`'s build worker runs; None if one already is.
pub struct Claim(String);

impl Claim {
    pub fn take(ws: &str) -> Option<Claim> {
        RUNNING.lock().unwrap().insert(ws.to_string()).then(|| Claim(ws.to_string()))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        RUNNING.lock().unwrap().remove(&self.0);
    }
}

// ---- the allowlists ----

fn chars_ok(s: &str, max: usize, extra: &[u8]) -> bool {
    !s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_alphanumeric() || extra.contains(&b))
}

/// A GitHub user or organisation: 1-39 of `A-Z a-z 0-9 -`, not starting or ending with `-`.
pub fn owner_ok(s: &str) -> bool {
    chars_ok(s, 39, b"-") && !s.starts_with('-') && !s.ends_with('-')
}

/// A repository name: 1-100 of `A-Z a-z 0-9 . _ -`, not `.` or `..`.
pub fn repo_ok(s: &str) -> bool {
    chars_ok(s, 100, b"._-") && s != "." && s != ".."
}

/// A workflow file name: `A-Z a-z 0-9 . _ -`, ending `.yml` or `.yaml`, not starting with `.` or `-`.
pub fn workflow_ok(s: &str) -> bool {
    chars_ok(s, 100, b"._-") && !s.starts_with(['.', '-']) && (s.ends_with(".yml") || s.ends_with(".yaml"))
}

/// A branch or tag name by `git check-ref-format`'s rules, on a strict charset: `A-Z a-z 0-9
/// . _ / -`, 1-200, no leading `-` or `/`, no `..` or `//`, no part starting with `.` or
/// ending `.lock`, not ending with `/` or `.`.
pub fn ref_ok(s: &str) -> bool {
    chars_ok(s, 200, b"._/-")
        && !s.starts_with(['-', '/'])
        && !s.ends_with(['/', '.'])
        && !s.contains("..")
        && s.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && !p.ends_with(".lock"))
}

/// An Xcode scheme: 1-100 of `A-Z a-z 0-9 . _ space -`, not starting with `-` or a space.
pub fn scheme_ok(s: &str) -> bool {
    chars_ok(s, 100, b"._ -") && !s.starts_with(['-', ' '])
}

/// A relative path to a `.xcodeproj`/`.xcworkspace`: 1-200 of `A-Z a-z 0-9 . _ / space -`,
/// no `..`, empty or `-`-led part, not absolute.
pub fn project_ok(s: &str) -> bool {
    chars_ok(s, 200, b"._/ -")
        && (s.ends_with(".xcodeproj") || s.ends_with(".xcworkspace"))
        && s.split('/').all(|p| !p.is_empty() && p != ".." && p != "." && !p.starts_with(['-', ' ']))
}

/// The app-made request id: 32 lowercase hex.
pub fn request_id() -> String {
    format!("{:016x}{:016x}", rand::random::<u64>(), rand::random::<u64>())
}

fn request_id_ok(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The run name the template gives a run (`run-name`), which finds exactly the app's run.
pub fn run_name(rid: &str) -> String {
    format!("ios-sim-build {rid}")
}

/// The repo and workflow the user picked (window only, `preview_prefs_user`).
pub fn check_repo(owner: &str, repo: &str, workflow: &str) -> Result<(), String> {
    if !owner_ok(owner) || !repo_ok(repo) {
        return Err("Set the GitHub repo (owner and name) in the Device preview tab first".into());
    }
    if !workflow_ok(workflow) {
        return Err(format!("the workflow file name must look like {WORKFLOW}"));
    }
    Ok(())
}

/// One build's inputs (agent-supplied for `preview_build`, so untrusted until `check`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildArgs {
    pub kind: String,
    /// "" lets the template pick the project's name.
    pub scheme: String,
    /// "" lets the template find the project in the repo root or `ios/`.
    pub project: String,
    #[serde(rename = "ref")]
    pub git_ref: String,
}

impl BuildArgs {
    /// From a tool call or window message: `kind`, `scheme`, `project`, `ref` (strings) and
    /// the names in `also` (checked by the caller); any other field is refused.
    pub fn parse(args: &Value, also: &[&str]) -> Result<BuildArgs, String> {
        let empty = serde_json::Map::new();
        let obj = match args {
            Value::Null => &empty,
            Value::Object(o) => o,
            _ => return Err("arguments must be an object".into()),
        };
        let mut a = BuildArgs { kind: "xcode".into(), git_ref: "main".into(), ..Default::default() };
        for (k, v) in obj {
            let s = || v.as_str().map(str::trim).map(str::to_string).ok_or(format!("{k} must be text"));
            match k.as_str() {
                "kind" => a.kind = s()?,
                "scheme" => a.scheme = s()?,
                "project" => a.project = s()?,
                "ref" => a.git_ref = s()?,
                k if also.contains(&k) => {}
                _ => return Err(format!("unknown field {k}")),
            }
        }
        a.check()?;
        Ok(a)
    }

    /// Every rule (§1c), fail-closed.
    pub fn check(&self) -> Result<(), String> {
        if !KINDS.contains(&self.kind.as_str()) {
            return Err(format!("kind is one of {}", KINDS.join(", ")));
        }
        if !self.scheme.is_empty() && !scheme_ok(&self.scheme) {
            return Err("scheme: 1-100 letters, digits, . _ - or spaces".into());
        }
        if !self.project.is_empty() && !project_ok(&self.project) {
            return Err("project: a relative path (letters, digits, . _ - / spaces, no ..) ending .xcodeproj or .xcworkspace".into());
        }
        if !ref_ok(&self.git_ref) {
            return Err("ref: a branch or tag name (letters, digits, . _ - /)".into());
        }
        Ok(())
    }
}

/// A signed artifact URL GitHub redirected to: https, a host in `DOWNLOAD_HOSTS` (with a name
/// before the suffix), no userinfo or port, no space, quote or control character.
pub fn download_url_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    if url.len() > 4096 || url.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\') {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    chars_ok(host, 253, b".-") && DOWNLOAD_HOSTS.iter().any(|d| host.len() > d.len() && host.to_ascii_lowercase().ends_with(d))
}

/// Text safe to show: the token replaced, every stored secret redacted, one line.
pub fn clean(text: &str, key: &str) -> String {
    super::http::clean(text, key, TOKEN)
}

fn body_message(body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    v.get("message").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| body.to_string())
}

/// An HTTP error status as the user and agent see it (§6). The message is cleaned.
fn status_text(r: &Response, key: &str) -> String {
    let msg = clean(&body_message(&r.body), key);
    match r.status {
        401 => "Token rejected by GitHub; the user must paste a new GITHUB_PREVIEW_TOKEN".into(),
        403 | 429 if msg.to_lowercase().contains("rate limit") => format!("GitHub rate limit; try again later ({msg})"),
        403 => format!("GitHub refused (403): {msg}. The token needs Actions read/write and Contents read on this repo"),
        500..=599 => "Offline: can't reach GitHub".into(),
        s => format!("GitHub error {s}: {msg}"),
    }
}

fn http_text(e: HttpError, key: &str) -> String {
    match e {
        HttpError::Offline(_) => "Offline: can't reach GitHub".into(),
        HttpError::Timeout => "GitHub didn't answer in time".into(),
        HttpError::Refused(m) => clean(&m, key),
    }
}

/// A workflow run (the fields the app uses).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub id: u64,
    /// queued | in_progress | completed (and GitHub's other waiting states)
    pub status: String,
    pub conclusion: String,
    /// The run's page (only a `https://github.com/` URL; opened only on the user's click).
    pub url: String,
}

pub struct Repo<'a> {
    pub owner: &'a str,
    pub repo: &'a str,
    pub workflow: &'a str,
}

pub struct Github<'a> {
    pub http: &'a dyn Http,
    /// Reads the token from the vault (`vault.get_app(TOKEN)`), at request time only.
    pub key: &'a dyn Fn() -> Option<String>,
}

impl Github<'_> {
    fn key(&self) -> Result<String, String> {
        (self.key)().filter(|k| !k.is_empty()).ok_or_else(|| NO_TOKEN.to_string())
    }

    /// One API call; a 3xx counts as success only if `redirect`.
    fn call(&self, req: Request, redirect: bool) -> Result<Response, String> {
        let key = self.key()?;
        let r = self.http.send(&key, &Request { auth: Auth::Bearer, ..req }).map_err(|e| http_text(e, &key))?;
        if (200..300).contains(&r.status) || (redirect && (300..400).contains(&r.status)) { Ok(r) } else { Err(status_text(&r, &key)) }
    }

    fn base(repo: &Repo) -> Result<String, String> {
        check_repo(repo.owner, repo.repo, repo.workflow)?;
        Ok(format!("/repos/{}/{}/actions", repo.owner, repo.repo))
    }

    /// `POST …/workflows/<file>/dispatches` with the checked inputs.
    pub fn dispatch(&self, repo: &Repo, a: &BuildArgs, rid: &str) -> Result<(), String> {
        let base = Self::base(repo)?;
        a.check()?;
        if !request_id_ok(rid) {
            return Err("bad request id".into());
        }
        let body = json!({"ref": a.git_ref, "inputs": {"request_id": rid, "kind": a.kind, "scheme": a.scheme, "project": a.project}});
        let req = Request { method: Method::Post, path: format!("{base}/workflows/{}/dispatches", repo.workflow), json: Some(body.to_string()), timeout: T_SHORT, ..Default::default() };
        let key = self.key()?;
        let r = self.http.send(&key, &Request { auth: Auth::Bearer, ..req }).map_err(|e| http_text(e, &key))?;
        match r.status {
            200..=299 => Ok(()),
            404 | 422 => Err(format!("GitHub can't find {} on {}. Commit and push it first.", repo.workflow, a.git_ref)),
            _ => Err(status_text(&r, &key)),
        }
    }

    /// The app's run among the workflow's latest dispatched runs (matched on `run_name`).
    pub fn find_run(&self, repo: &Repo, rid: &str) -> Result<Option<Run>, String> {
        let path = format!("{}/workflows/{}/runs", Self::base(repo)?, repo.workflow);
        let q = vec![("event", "workflow_dispatch".to_string()), ("per_page", "5".to_string())];
        let r = self.call(Request { path, query: q, timeout: T_SHORT, ..Default::default() }, false)?;
        let v: Value = serde_json::from_str(&r.body).map_err(|_| "GitHub's run list wasn't readable".to_string())?;
        let want = run_name(rid);
        let runs = v.get("workflow_runs").and_then(Value::as_array).cloned().unwrap_or_default();
        Ok(runs.iter().find(|x| x.get("display_title").and_then(Value::as_str) == Some(want.as_str())).map(|x| {
            let s = |k: &str| x.get(k).and_then(Value::as_str).unwrap_or("").to_string();
            let url = s("html_url");
            Run {
                id: x.get("id").and_then(Value::as_u64).unwrap_or(0),
                status: s("status"),
                conclusion: s("conclusion"),
                url: if url.starts_with("https://github.com/") && !url.contains(['"', '<', '>', ' ']) { url } else { String::new() },
            }
        }))
    }

    /// The run's artifact named exactly `ARTIFACT`, not expired, within the cap: its id.
    pub fn artifact(&self, repo: &Repo, run_id: u64) -> Result<u64, String> {
        let path = format!("{}/runs/{run_id}/artifacts", Self::base(repo)?);
        let r = self.call(Request { path, timeout: T_SHORT, ..Default::default() }, false)?;
        let v: Value = serde_json::from_str(&r.body).unwrap_or_default();
        let list = v.get("artifacts").and_then(Value::as_array).cloned().unwrap_or_default();
        let a = list.iter().find(|a| a.get("name").and_then(Value::as_str) == Some(ARTIFACT) && a.get("expired") != Some(&Value::Bool(true)));
        let a = a.ok_or_else(|| format!("No {ARTIFACT} artifact in that run"))?;
        if a.get("size_in_bytes").and_then(Value::as_u64).unwrap_or(u64::MAX) > ARTIFACT_MAX {
            return Err(format!("The {ARTIFACT} artifact is larger than 500 MB"));
        }
        a.get("id").and_then(Value::as_u64).filter(|i| *i > 0).ok_or_else(|| "GitHub's artifact had no id".into())
    }

    /// Download the artifact zip to `out`: GitHub answers with a redirect to a signed URL,
    /// which must pass `download_url_ok` and is fetched without the token.
    pub fn download(&self, repo: &Repo, artifact_id: u64, out: &Path) -> Result<(), String> {
        let path = format!("{}/artifacts/{artifact_id}/zip", Self::base(repo)?);
        let r = self.call(Request { path, timeout: T_SHORT, ..Default::default() }, true)?;
        if !(300..400).contains(&r.status) || !download_url_ok(&r.location) {
            return Err("GitHub's artifact download link wasn't one the app accepts".into());
        }
        match self.http.download(&r.location, out, ARTIFACT_MAX, T_DOWNLOAD) {
            Ok(200) => Ok(()),
            Ok(s) => Err(format!("The artifact download failed (HTTP {s})")),
            Err(e) => Err(http_text(e, "")),
        }
    }
}

// ---- the artifact zip ----

/// `tar -tvf`'s listing of the artifact: exactly one entry, `ENTRY`, a regular file (no
/// folder, link or path, so nothing can land outside the scratch folder), whose listed size
/// is at most `cap` (the first zip-bomb layer; `unpack_capped` is the second).
pub fn check_listing(listing: &str, cap: u64) -> Result<(), String> {
    let entries: Vec<&str> = listing.lines().map(|l| l.trim_end_matches('\r')).filter(|l| !l.is_empty()).collect();
    let one = || format!("The {ARTIFACT} artifact must hold exactly one file, {ENTRY} ({} entries found)", entries.len());
    let line = match entries.as_slice() {
        [l] => *l,
        _ => return Err(one()),
    };
    // "-rw-rw-rw-  0 0      0       13 Dec 03 12:00 app-simulator.zip"
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() != 9 || f[8] != ENTRY || !f[0].starts_with('-') {
        return Err(one());
    }
    match f[4].parse::<u64>() {
        Ok(n) if n <= cap => Ok(()),
        Ok(_) => Err(format!("{ENTRY} would unpack to more than 500 MB")),
        Err(_) => Err(one()),
    }
}

/// After extracting: `dir` holds only `ENTRY`, a plain file (not a link or junction), within the cap.
pub fn check_extracted(dir: &Path, cap: u64) -> Result<PathBuf, String> {
    let names: Vec<_> = std::fs::read_dir(dir).map_err(|e| e.to_string())?.filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
    if names.len() != 1 || names[0] != ENTRY {
        return Err(format!("The artifact didn't unpack to just {ENTRY}"));
    }
    let p = dir.join(ENTRY);
    let m = std::fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
    if !m.is_file() || crate::local_setup::is_link(&m) {
        return Err(format!("{ENTRY} isn't a plain file"));
    }
    if m.len() > cap {
        return Err(format!("{ENTRY} is larger than 500 MB"));
    }
    Ok(p)
}

/// Stream `ENTRY` out of `outer` (`tar -xOf`, hidden, in its own Job) into the new file `out`,
/// stopping (and killing tar) once more than `cap` bytes come: whatever the listing claimed,
/// unpacking can't fill the disk (the second zip-bomb layer).
pub fn unpack_capped(tar: &Path, outer: &Path, out: &Path, cap: u64, timeout: Duration) -> Result<(), String> {
    let mut c = std::process::Command::new(tar);
    c.arg("-xOf").arg(outer).arg(ENTRY);
    stream_capped(c, out, cap, timeout)
}

/// `unpack_capped`'s run of `c` (its stdout into the new file `out`, at most `cap` bytes,
/// everything by `timeout`, the exit included).
fn stream_capped(mut c: std::process::Command, out: &Path, cap: u64, timeout: Duration) -> Result<(), String> {
    use std::io::Read;
    use std::process::Stdio;
    let job = crate::local_supervisor::Job::new().map_err(|e| format!("job object: {e}"))?;
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(out).map_err(|e| format!("{}: {e}", out.display()))?;
    // The one owner of the partial output's cleanup: deleted on every error path, early ones too.
    let mut keep = DeleteUnlessKept(out, false);
    c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = job.spawn(&mut c).map_err(|e| format!("tar.exe: {e}"))?;
    let so = child.stdout.take().ok_or("tar.exe: no output")?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(std::io::copy(&mut so.take(cap + 1), &mut f));
    });
    let deadline = std::time::Instant::now() + timeout;
    let copied = rx.recv_timeout(timeout);
    // tar closed its output; it must also exit before the deadline (no unbounded wait).
    let exited = match &copied {
        Ok(Ok(n)) if *n <= cap => Some(wait_until(&mut child, deadline)),
        _ => None,
    };
    let _ = child.kill();
    let _ = child.wait();
    drop(job);
    let r = match (copied, exited) {
        (_, Some(Ok(s))) if s.success() => Ok(()),
        (_, Some(Err(_))) => Err("Unpacking the artifact timed out (tar didn't exit)".into()),
        (Ok(Ok(n)), _) if n > cap => Err(format!("{ENTRY} unpacks to more than 500 MB")),
        (Ok(Err(e)), _) => Err(format!("Unpacking the artifact failed: {e}")),
        (Err(_), _) => Err("Unpacking the artifact timed out".into()),
        _ => Err("Unpacking the artifact failed".into()),
    };
    keep.1 = r.is_ok();
    r
}

/// Deletes the file at `.0` when dropped, unless `.1` (kept) is set.
struct DeleteUnlessKept<'a>(&'a Path, bool);

impl Drop for DeleteUnlessKept<'_> {
    fn drop(&mut self) {
        if !self.1 {
            let _ = std::fs::remove_file(self.0);
        }
    }
}

/// Wait for `child` until `deadline`; past it, kill it and say so.
pub fn wait_until(child: &mut std::process::Child, deadline: std::time::Instant) -> Result<std::process::ExitStatus, String> {
    loop {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            return Ok(s);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("timed out".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Extract `ENTRY` from `outer` with `tar` into the empty folder `scratch`, check it, and move
/// it to `dest`. At most `ARTIFACT_MAX` bytes, by the listing and while unpacking.
pub fn extract(tar: &Path, outer: &Path, scratch: &Path, dest: &Path) -> Result<(), String> {
    let (ok, listing, _) = super::headless::run_in_job(tar, &["-tvf".into(), outer.into()], Duration::from_secs(300), None)?;
    if !ok {
        return Err("The artifact isn't a readable zip".into());
    }
    check_listing(&listing, ARTIFACT_MAX)?;
    std::fs::create_dir_all(scratch).map_err(|e| e.to_string())?;
    if std::fs::read_dir(scratch).map_err(|e| e.to_string())?.next().is_some() {
        return Err("the scratch folder isn't empty".into());
    }
    let out = scratch.join(ENTRY);
    unpack_capped(tar, outer, &out, ARTIFACT_MAX, Duration::from_secs(600))?;
    let got = check_extracted(scratch, ARTIFACT_MAX)?;
    std::fs::rename(&got, dest).map_err(|e| e.to_string())
}

// ---- the pipeline ----

/// What the pipeline reports and how it waits (the app writes progress to the state; tests
/// don't sleep).
pub struct Hooks<'a> {
    pub progress: &'a dyn Fn(&str, Option<&Run>),
    /// Waits `d`; false stops the build (the app is quitting).
    pub wait: &'a dyn Fn(Duration) -> bool,
}

/// Dispatch, poll every `POLL` for up to `POLL_FOR`, then download and extract the build into
/// `dir` (the workspace's `.orchestrator/preview/`). Returns the `.app.zip` path.
pub fn build(gh: &Github, repo: &Repo, a: &BuildArgs, rid: &str, dir: &Path, tar: &Path, hooks: &Hooks) -> Result<PathBuf, String> {
    (hooks.progress)("dispatching", None);
    gh.dispatch(repo, a, rid)?;
    (hooks.progress)("queued", None);
    let mut run = None;
    let mut errors = 0;
    for _ in 0..(POLL_FOR.as_secs() / POLL.as_secs()) {
        if !(hooks.wait)(POLL) {
            return Err("stopped".into());
        }
        match gh.find_run(repo, rid) {
            Ok(Some(r)) if r.status == "completed" => {
                run = Some(r);
                break;
            }
            Ok(Some(r)) => {
                errors = 0;
                (hooks.progress)(if r.status == "in_progress" { "running" } else { "queued" }, Some(&r));
            }
            Ok(None) => errors = 0,
            // At most two retries on their own (§6); a token problem never retries.
            Err(e) if errors < 2 && !e.contains("Token") && !e.contains("token") => errors += 1,
            Err(e) => return Err(e),
        }
    }
    let run = run.ok_or("No result from GitHub after 60 minutes")?;
    if run.conclusion != "success" {
        (hooks.progress)("failed", Some(&run));
        return Err(format!("The build {}: see the run log on GitHub", if run.conclusion.is_empty() { "didn't succeed" } else { &run.conclusion }));
    }
    (hooks.progress)("downloading", Some(&run));
    let id = gh.artifact(repo, run.id)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let outer = dir.join(format!("gh-{rid}.download.zip"));
    let scratch = dir.join(format!("gh-{rid}.unpack"));
    let dest = dir.join(format!("gh-{rid}.app.zip"));
    let r = gh.download(repo, id, &outer).and_then(|()| extract(tar, &outer, &scratch, &dest));
    let _ = std::fs::remove_file(&outer);
    let _ = std::fs::remove_dir_all(&scratch);
    r.map(|()| dest)
}

// ---- "Add workflow" ----

/// `<ws>/.github/workflows/<workflow>`.
pub fn workflow_path(ws: &Path, workflow: &str) -> Result<PathBuf, String> {
    if !workflow_ok(workflow) {
        return Err(format!("the workflow file name must look like {WORKFLOW}"));
    }
    Ok(ws.join(".github").join("workflows").join(workflow))
}

fn sig(current: Option<&str>) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(current.map(|c| format!("1{c}")).unwrap_or_default());
    h.update([0]);
    h.update(TEMPLATE);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A line diff (LCS) of `old` to `new`: lines prefixed "  ", "- " or "+ ".
pub fn diff(old: &str, new: &str) -> Vec<String> {
    let (a, b): (Vec<&str>, Vec<&str>) = (old.lines().collect(), new.lines().collect());
    if a.len() * b.len() > 4_000_000 {
        return a.iter().map(|l| format!("- {l}")).chain(b.iter().map(|l| format!("+ {l}"))).collect();
    }
    let mut t = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            t[i][j] = if a[i] == b[j] { t[i + 1][j + 1] + 1 } else { t[i + 1][j].max(t[i][j + 1]) };
        }
    }
    let (mut i, mut j, mut out) = (0, 0, Vec::new());
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            out.push(format!("  {}", a[i]));
            (i, j) = (i + 1, j + 1);
        } else if j < b.len() && (i == a.len() || t[i][j + 1] >= t[i + 1][j]) {
            out.push(format!("+ {}", b[j]));
            j += 1;
        } else {
            out.push(format!("- {}", a[i]));
            i += 1;
        }
    }
    out
}

/// A folder on the way (created if missing), opened and checked on its handle (not a link
/// or junction) and held open without delete sharing, so it can't be renamed or swapped for a
/// junction while the handle lives: nothing below it is created through a swapped folder.
pub(crate) fn lock_dir(d: &Path) -> Result<std::fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    const BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    if std::fs::symlink_metadata(d).is_err() {
        std::fs::create_dir(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let f = std::fs::OpenOptions::new().read(true).share_mode(SHARE_READ_WRITE).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(d).map_err(|e| format!("{}: {e}", d.display()))?;
    match f.metadata() {
        Ok(m) if m.is_dir() && !crate::local_setup::is_link(&m) => Ok(f),
        _ => Err(format!("{} is a link, junction or file, not a plain folder", d.display())),
    }
}

/// The workflow file, if any, opened and checked on its handle (plain file, one link, final
/// path equal to the path, inside `ws`): its text.
fn current(ws: &Path, path: &Path, app_dirs: &[PathBuf]) -> Result<Option<String>, String> {
    use std::io::Read;
    if std::fs::symlink_metadata(path).is_err() {
        return Ok(None);
    }
    let mut c = checked(ws, path, app_dirs)?;
    if c.size > 1024 * 1024 {
        return Err(format!("{} is larger than 1 MB", path.display()));
    }
    let mut s = String::new();
    c.file.read_to_string(&mut s).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Some(s))
}

fn checked(ws: &Path, path: &Path, app_dirs: &[PathBuf]) -> Result<crate::api::v1_media::Checked, String> {
    let c = crate::api::v1_media::open_attachment(path, app_dirs, &[]).ok_or_else(|| format!("{} isn't a plain file inside the workspace (a link or junction on the way?)", path.display()))?;
    let root = ws.canonicalize().map_err(|_| "the workspace folder can't be read".to_string())?;
    let root = crate::api::v1_media::plain_lower(&root.to_string_lossy());
    if !c.key.starts_with(&format!("{}\\", root.trim_end_matches('\\'))) {
        return Err(format!("{} is outside the workspace folder", path.display()));
    }
    Ok(c)
}

/// What "Add workflow" would change (shown before anything is written): the path, whether a
/// file is there, the diff, and the `sig` the write must send back.
pub fn workflow_view(ws: &Path, workflow: &str, app_dirs: &[PathBuf]) -> Result<Value, String> {
    let path = workflow_path(ws, workflow)?;
    let cur = current(ws, &path, app_dirs)?;
    Ok(json!({
        "path": path.to_string_lossy(), "exists": cur.is_some(), "same": cur.as_deref() == Some(TEMPLATE),
        "diff": diff(cur.as_deref().unwrap_or(""), TEMPLATE), "sig": sig(cur.as_deref()), "cost": COST,
    }))
}

/// Write the template (window only, after the user saw `workflow_view`): refused if the file
/// changed since (`expect` is the shown `sig`), or any folder on the way or the file is a link
/// or junction, or the opened file isn't the checked one. Never commits or pushes.
pub fn write_workflow(ws: &Path, workflow: &str, expect: &str, app_dirs: &[PathBuf]) -> Result<PathBuf, String> {
    use std::io::Write;
    use std::os::windows::fs::OpenOptionsExt;
    let path = workflow_path(ws, workflow)?;
    // Held until the file is written (see `lock_dir`).
    let _locks = [lock_dir(ws)?, lock_dir(&ws.join(".github"))?, lock_dir(&ws.join(".github").join("workflows"))?];
    if sig(current(ws, &path, app_dirs)?.as_deref()) != expect {
        return Err("The workflow file changed since the diff was shown; look again".into());
    }
    const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).custom_flags(OPEN_REPARSE_POINT).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    let c = checked(ws, &path, app_dirs)?;
    if !same_file(&f, &c.file) {
        return Err(format!("{} changed while it was being written", path.display()));
    }
    f.set_len(0).and_then(|()| f.write_all(TEMPLATE.as_bytes())).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Two handles to the same file (volume and file index).
fn same_file(a: &std::fs::File, b: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let info = |f: &std::fs::File| {
        // SAFETY: zeroed is a valid BY_HANDLE_FILE_INFORMATION; the handle is open.
        let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        (unsafe { GetFileInformationByHandle(f.as_raw_handle(), &mut i) } != 0).then_some((i.dwVolumeSerialNumber, i.nFileIndexHigh, i.nFileIndexLow))
    };
    matches!((info(a), info(b)), (Some(x), Some(y)) if x == y)
}

#[cfg(test)]
mod tests;
