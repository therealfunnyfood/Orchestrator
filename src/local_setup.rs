//! The local AI setup thread's helpers (docs/local-ai-design.md §7, §8 item 4; the thread's
//! brief is docs/local-ai/setup-playbook.md).
//!
//! Everything that downloads, installs or runs the GPU takes an [`Approved`], and only the
//! window can mint one ([`Approved::by_window`] needs a `WindowSeal`, which only main.rs's
//! window module builds). Agents, HTTP and the shared token can't. An approval carries the
//! exact thing the user read (URL + hash + target, or exe + model + full args + time bound),
//! and the helpers run only that. Executables must be files the app itself downloaded and
//! hash-checked ([`Verified`], kept in the app's store, not under local-ai/ where a thread
//! could edit it), re-hashed before every use. Writing server.toml also needs an approval.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The setup thread's brief, shipped in the binary.
pub const PLAYBOOK: &str = include_str!("../docs/local-ai/setup-playbook.md");
/// The setup thread's name (it runs on Claude, never on a local model).
pub const SETUP_THREAD: &str = "local-setup";
/// The largest file a download may be (a 35B Q4 GGUF is about 21 GB).
pub const MAX_DOWNLOAD: u64 = 64 << 30;
/// Runtimes (anything under bin/) come only from these release pages (playbook §0).
pub const RUNTIME_SOURCES: [&str; 2] = ["https://github.com/ggml-org/llama.cpp/releases/download/", "https://github.com/ollama/ollama/releases/download/"];
/// Models (under models/) come only from Hugging Face. The SHA-256 is the real check.
pub const MODEL_SOURCES: [&str; 1] = ["https://huggingface.co/"];
/// The time bounds the user is shown and the helpers enforce.
pub const BENCH_LIMIT: Duration = Duration::from_secs(20 * 60);
pub const CACHE_LIMIT: Duration = Duration::from_secs(5 * 60);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// The GPU lock folder shared with other GPU apps (design §7.1), under %ProgramData%:
/// generic, the same for every user and every app that speaks the lock protocol.
pub const SHARED_LOCK_DIR: &str = "gpu-lock";

/// The default `lock_dir`: `%ProgramData%\gpu-lock`.
pub fn shared_lock_dir() -> PathBuf {
    std::env::var_os("ProgramData").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\ProgramData")).join(SHARED_LOCK_DIR)
}

/// A lock folder: absolute on a local drive letter (no UNC, no `\\?\`), no `..`, and no
/// link or junction anywhere along the existing part of the path.
pub fn check_lock_dir(p: &Path) -> Result<(), String> {
    use std::path::Prefix;
    let bad = || Err(format!(r"lock_dir {} must be an absolute local folder (C:\...), not UNC, relative or through a link", p.display()));
    let mut comps = p.components();
    match comps.next() {
        Some(Component::Prefix(px)) if matches!(px.kind(), Prefix::Disk(_)) => {}
        _ => return bad(),
    }
    if comps.next() != Some(Component::RootDir) || !comps.all(|c| matches!(c, Component::Normal(_))) {
        return bad();
    }
    if link_on_path(p) {
        return bad();
    }
    Ok(())
}

/// A link or junction (any reparse point), from metadata that didn't follow it.
pub(crate) fn is_link(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    let reparse = {
        use std::os::windows::fs::MetadataExt;
        m.file_attributes() & 0x400 != 0
    };
    #[cfg(not(windows))]
    let reparse = false;
    m.file_type().is_symlink() || reparse
}

/// `p` or an existing folder above it is a link or junction. Missing parts are skipped; a
/// part that can't be read counts as a link.
fn link_on_path(p: &Path) -> bool {
    for a in p.ancestors() {
        match std::fs::symlink_metadata(a) {
            Ok(m) if is_link(&m) => return true,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return true,
        }
    }
    false
}

/// A runtime folder held as checked (`verified_runtime`): its files can't be changed,
/// renamed or deleted, and neither can any folder from local-ai/ down to every subfolder
/// of it, while this lives. Others may still read and run them, and add new files beside
/// them: [`Pinned::unchanged`] looks for those.
#[derive(Debug, Default)]
pub struct Pinned {
    held: Vec<std::fs::File>,
    /// The runtime folder and its subfolders.
    listed: Vec<PathBuf>,
    /// Everything found in them when they were checked, by exact name (a folder can be
    /// case-sensitive, so `GGML.dll` beside `ggml.dll` is a different file).
    known: std::collections::BTreeSet<PathBuf>,
}

impl Pinned {
    /// Nothing new has appeared in the runtime folder or its subfolders since the check (a
    /// planted DLL). Lists names only; the held files can't have changed.
    pub fn unchanged(&self) -> Result<(), String> {
        for d in &self.listed {
            for e in std::fs::read_dir(d).map_err(|e| format!("read {}: {e}", d.display()))? {
                let p = e.map_err(|e| e.to_string())?.path();
                if !self.known.contains(&p) {
                    return Err(format!("{} appeared in the local server's runtime folder after the app checked it: remove it", p.display()));
                }
            }
        }
        Ok(())
    }
}

/// Open `p` itself (a link isn't followed) with `share` and `flags`. A sharing violation
/// (say, a scanner holding the file for a moment) is retried for up to 0.5 s.
fn open_held(p: &Path, share: u32, flags: u32) -> Result<std::fs::File, String> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    const SHARING_VIOLATION: i32 = 32;
    let mut tries = 0;
    loop {
        match std::fs::OpenOptions::new().read(true).share_mode(share).custom_flags(flags | FILE_FLAG_OPEN_REPARSE_POINT).open(p) {
            Ok(f) => return Ok(f),
            Err(e) if e.raw_os_error() == Some(SHARING_VIOLATION) && tries < 10 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(format!("can't open {}: {e}", p.display())),
        }
    }
}

/// Hold file `p` sharing read only: nobody can change, rename or delete it meanwhile. A link
/// is refused.
pub fn pin_file(p: &Path) -> Result<std::fs::File, String> {
    let f = open_held(p, windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ, 0)?;
    if f.metadata().map_or(true, |m| is_link(&m)) {
        return Err(format!("{} is a link: not running it", p.display()));
    }
    Ok(f)
}

/// Hold folder `p` without delete sharing: nobody can rename or delete it meanwhile. A link
/// or junction is refused.
fn pin_dir(p: &Path) -> Result<std::fs::File, String> {
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE};
    let f = open_held(p, FILE_SHARE_READ | FILE_SHARE_WRITE, FILE_FLAG_BACKUP_SEMANTICS)?;
    match f.metadata() {
        Ok(m) if m.is_dir() && !is_link(&m) => Ok(f),
        _ => Err(format!("{} is a link or junction, or not a folder: not running the local server's runtime through it", p.display())),
    }
}

/// Most files a runtime folder may hold.
const MAX_RUNTIME_FILES: usize = 4096;

/// The runtime `exe` runs from, as the app verified it, held. First every folder from
/// local-ai/ down to the exe's folder is held (a link or junction refuses it), top-down, so
/// each path below resolves through held real folders. Then the exe's folder is walked:
/// each subfolder is held before it is listed, each file is pinned and hashed through its
/// pin. Every file must be a download the app hash-checked, unchanged; an unknown file (a
/// planted DLL) fails it. Hold the result until the process has ended.
pub fn verified_runtime(data_dir: &Path, verified: &Verified, exe: &Path) -> Result<Pinned, String> {
    let root = local_dir(data_dir);
    let rel = exe.strip_prefix(&root).map_err(|_| "the exe isn't under local-ai/")?.to_string_lossy().into_owned();
    if confined_in(data_dir, "bin", &rel)? != exe {
        return Err("the exe isn't the verified download".into());
    }
    let dir = exe.parent().ok_or("the exe has no folder")?;
    let mut pinned = Pinned::default();
    let mut cur = root.clone();
    pinned.held.push(pin_dir(&cur)?);
    for c in dir.strip_prefix(&root).map_err(|_| "the exe isn't under local-ai/")?.components() {
        cur.push(c);
        pinned.held.push(pin_dir(&cur)?);
    }
    let (mut files, mut stack, mut has_exe) = (0, vec![dir.to_path_buf()], false);
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| format!("read {}: {e}", d.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            let m = std::fs::symlink_metadata(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            if is_link(&m) {
                return Err(format!("{} is a link or junction: not running the local server's runtime through it", p.display()));
            }
            pinned.known.insert(p.clone());
            if m.is_dir() {
                pinned.held.push(pin_dir(&p)?);
                stack.push(p);
                continue;
            }
            files += 1;
            if files > MAX_RUNTIME_FILES {
                return Err(format!("{} holds more than {MAX_RUNTIME_FILES} files", dir.display()));
            }
            let f = pin_file(&p)?;
            let want = verified_hash(verified, &p)
                .ok_or_else(|| format!("{} wasn't downloaded and hash-checked by the app: remove it, or run \"Set up for me\" again", p.display()))?;
            if sha256_of(&f, &p)? != want {
                return Err(format!("{} changed since the app checked it: not running it", p.display()));
            }
            has_exe |= path_key(&p) == path_key(exe);
            pinned.held.push(f);
        }
        pinned.listed.push(d);
    }
    if !has_exe {
        return Err(format!("{rel} wasn't found"));
    }
    Ok(pinned)
}

/// The setup thread's only built-in tools (`--tools`, an exclusive list; the app's MCP server
/// stays, alone: --strict-mcp-config): the web, to look up release pages, model configs,
/// sizes and hashes. No local reads (settings.json holds secrets, and the web could carry
/// them out), no shell (Bash, PowerShell, Monitor) and no file edits: everything it produces
/// goes through `local_ai_request` and an approval card.
pub const SETUP_TOOLS: &str = "WebFetch,WebSearch";

/// Belt and braces on top of [`SETUP_TOOLS`]: --disallowedTools for the shells and edits
/// (`Edit` covers every built-in file-editing tool).
pub const SETUP_DENY: [&str; 4] = ["Bash", "PowerShell", "Monitor", "Edit"];

/// The supervisor takes server.toml's games, lock folder and idle timeout when the app starts.
pub const RESTART_TO_USE: &str = "Restart the app to use it: the app reads server.toml when it starts.";

/// `<ORCH_HOME>/local-ai`: everything the setup thread writes lives under it.
pub fn local_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("local-ai")
}

/// `rel` under `<data_dir>/local-ai`, refusing absolute paths, `..`, drive prefixes and
/// anything that resolves (through a link) outside it.
pub fn confined(data_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim().replace('\\', "/");
    let p = Path::new(&rel);
    if rel.is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) || rel.contains(':') {
        return Err(format!("{rel:?} must be a plain relative path under local-ai/ (no .., no drive, no root)"));
    }
    let root = local_dir(data_dir);
    let full = root.join(p);
    // A link inside local-ai/ must not lead out of it: check the deepest existing ancestor.
    let mut probe = full.as_path();
    while !probe.exists() {
        match probe.parent() {
            Some(q) => probe = q,
            None => break,
        }
    }
    if let (Ok(r), Ok(q)) = (std::fs::canonicalize(&root), std::fs::canonicalize(probe)) {
        if !q.starts_with(&r) {
            return Err(format!("{rel:?} leads outside local-ai/"));
        }
    }
    Ok(full)
}

/// `rel` confined under local-ai/<top>/.
fn confined_in(data_dir: &Path, top: &str, rel: &str) -> Result<PathBuf, String> {
    if !rel.trim().replace('\\', "/").starts_with(&format!("{top}/")) {
        return Err(format!("{rel:?} must be under {top}/"));
    }
    confined(data_dir, rel)
}

/// Agent text shown on a card: one line, no control characters, capped.
pub fn clean(s: &str, max: usize) -> String {
    let one: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    crate::vault::redact_clip(&one, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(max)).0
}

// ---------------------------------------------------------------- approval

/// What the user approves: one exact download, benchmark or cache check.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Download(DownloadRequest),
    Bench(BenchRun),
    CacheCheck(CacheRun),
    ServerToml(ServerToml),
}

impl Action {
    /// The card text: exactly what will run. Agent-written labels are cleaned and marked.
    pub fn describe(&self, data_dir: &Path, verified: &Verified) -> String {
        match self {
            Action::ServerToml(cfg) => format!(
                "Write {} (the app starts this server, hidden, whenever a local turn needs it). {RESTART_TO_USE}\n{}",
                local_dir(data_dir).join("server.toml").display(),
                cfg.render(data_dir, verified).unwrap_or_else(|e| format!("(invalid: {e})"))
            ),
            Action::Download(r) => format!(
                "Download {:.2} GB\nfrom {}\nto {}\nSHA-256 {}{}\nAgent's label: {} (licence: {})",
                r.size as f64 / (1u64 << 30) as f64, r.url, local_dir(data_dir).join(&r.dest).display(), r.sha256,
                if r.extract { "\nthen unzip it next to itself (hidden) and hash every file" } else { "" },
                clean(&r.name, 120), clean(&r.licence, 60),
            ),
            Action::Bench(b) => format!(
                "Run on the GPU (hidden), at most {} min:\n{} {}\nmodel {}",
                BENCH_LIMIT.as_secs() / 60, b.exe.display(), b.args.join(" "), b.gguf.display()
            ),
            Action::CacheCheck(c) => format!(
                "Send one {}-character prompt twice to http://127.0.0.1:{}/v1/messages (model {}), at most {} min each",
                c.prompt.chars().count(), c.port, clean(&c.model, 80), CACHE_LIMIT.as_secs() / 60
            ),
        }
    }
}

/// Proof the user approved one [`Action`] in the window. The field is private: the only
/// constructor takes a `WindowSeal`.
#[derive(Debug)]
pub struct Approved {
    action: Action,
}

impl Approved {
    /// The window's Approve click (handle_ipc op "local_ai_req" only).
    pub fn by_window(_seal: &crate::WindowSeal, action: Action) -> Approved {
        Approved { action }
    }

    pub fn action(&self) -> &Action {
        &self.action
    }
}

// ---------------------------------------------------------------- downloads

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    /// Lowercase hex SHA-256 from the release checksum or the Hugging Face LFS hash.
    pub sha256: String,
    pub size: u64,
    /// Where it goes, relative to local-ai/ (e.g. "models/x.gguf", "bin/b6100/llama.zip").
    pub dest: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub licence: String,
    /// A runtime zip: unzip it into `<dest without .zip>/` after the hash check.
    #[serde(default)]
    pub extract: bool,
}

/// The source must match the target: runtimes from the release pages, models from Hugging
/// Face. In test builds also http on 127.0.0.1 (the fake file server).
pub fn source_allowed(url: &str, dest: &str) -> bool {
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) || url.contains('@') || url.contains("..") {
        return false;
    }
    if cfg!(test) && url.strip_prefix("http://127.0.0.1:").is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())) {
        return true;
    }
    let dest = dest.replace('\\', "/");
    let list: &[&str] = if dest.starts_with("bin/") { &RUNTIME_SOURCES } else if dest.starts_with("models/") { &MODEL_SOURCES } else { &[] };
    list.iter().any(|p| url.starts_with(p) && url.len() > p.len())
}

impl DownloadRequest {
    /// Checked before the user is asked, and again before the download.
    pub fn validate(&self, data_dir: &Path) -> Result<PathBuf, String> {
        let top = self.dest.replace('\\', "/");
        if !(top.starts_with("bin/") || top.starts_with("models/")) {
            return Err("dest must be under bin/ or models/".into());
        }
        if !source_allowed(&self.url, &self.dest) {
            return Err(format!("{} isn't an allowed source for {}: runtimes from {}, models from {}", self.url, self.dest, RUNTIME_SOURCES.join(" or "), MODEL_SOURCES.join(", ")));
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("sha256 must be the 64-hex-digit SHA-256 from the release checksum or the HF LFS hash".into());
        }
        if self.size == 0 || self.size > MAX_DOWNLOAD {
            return Err(format!("size must be 1 byte to {} GB", MAX_DOWNLOAD >> 30));
        }
        if self.extract && !(top.starts_with("bin/") && top.to_ascii_lowercase().ends_with(".zip")) {
            return Err("extract is only for a runtime .zip under bin/".into());
        }
        let full = confined(data_dir, &self.dest)?;
        if full.exists() || (self.extract && extract_dir(&full).exists()) {
            return Err(format!("{} already exists: delete it first or pick another name", self.dest));
        }
        Ok(full)
    }
}

fn extract_dir(zip: &Path) -> PathBuf {
    zip.with_extension("")
}

/// SHA-256 of a file, lowercase hex.
pub fn sha256_file(p: &Path) -> Result<String, String> {
    let f = std::fs::File::open(p).map_err(|e| format!("open {}: {e}", p.display()))?;
    sha256_of(&f, p)
}

/// SHA-256 of an open file (`p` is for messages), read from where it is (the start, when fresh).
fn sha256_of(mut f: &std::fs::File, p: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    std::io::copy(&mut std::io::BufReader::with_capacity(1 << 20, &mut f), &mut h).map_err(|e| format!("read {}: {e}", p.display()))?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// The files the app downloaded and hash-checked itself: path key → SHA-256. Kept in the
/// app's store (`Store::local_verified`).
pub type Verified = BTreeMap<String, String>;

/// The key a path is recorded under.
pub fn path_key(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/").to_lowercase()
}

/// For the supervisor: the SHA-256 the app recorded for `path` when it downloaded (or
/// unzipped) it, if it did. Compare with `sha256_file(path)` before every launch.
pub fn verified_hash(verified: &Verified, path: &Path) -> Option<String> {
    verified.get(&path_key(path)).cloned()
}

/// An executable the app downloaded and hash-checked itself (or unzipped from such a
/// download), unchanged since: its SHA-256 still matches the record.
pub fn verified_exe(data_dir: &Path, verified: &Verified, rel: &str) -> Result<PathBuf, String> {
    let p = confined_in(data_dir, "bin", rel)?;
    let want = verified_hash(verified, &p).ok_or(format!("{rel} wasn't downloaded and hash-checked by the app: download the official runtime with local_ai_request first"))?;
    if sha256_file(&p)? != want {
        return Err(format!("{rel} changed since the app checked it: not running it"));
    }
    Ok(p)
}

/// Download `approved`'s file to `<dest>.part` (hidden curl.exe), check size and SHA-256,
/// then rename it into place (and unzip a runtime). On any mismatch the part file is deleted.
/// Returns the file and the records to add to [`Verified`]: the approved SHA-256 for the
/// download itself, and each unzipped file's hash.
pub fn download(approved: &Approved, data_dir: &Path, timeout: Duration) -> Result<(PathBuf, Verified), String> {
    let Action::Download(req) = approved.action() else { return Err("this needs the user's approval of a download".into()) };
    let dest = req.validate(data_dir)?;
    let part = dest.with_file_name(format!("{}.part", dest.file_name().and_then(|n| n.to_str()).unwrap_or("download")));
    std::fs::create_dir_all(dest.parent().ok_or("no parent")?).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&part);
    let proto = if req.url.starts_with("https://") { "=https" } else { "=http" };
    let mut c = Command::new(system_tool("curl.exe"));
    c.args(["-sS", "--fail", "-L", "--max-redirs", "5", "--proto", proto, "--proto-redir", proto, "--max-filesize"])
        .arg(req.size.to_string())
        .arg("-o")
        .arg(&part)
        .arg("--")
        .arg(&req.url);
    let out = run_hidden(c, timeout);
    let fail = |msg: String| {
        let _ = std::fs::remove_file(&part);
        Err(msg)
    };
    match out {
        Ok((true, _, _)) => {}
        Ok((false, _, err)) => return fail(format!("download failed: {}", crate::vault::redact_clip(&err, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(300)).0)),
        Err(e) => return fail(e),
    }
    let len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if len != req.size {
        return fail(format!("size mismatch: got {len} bytes, expected {}; deleted it", req.size));
    }
    let got = sha256_file(&part)?;
    if !got.eq_ignore_ascii_case(&req.sha256) {
        return fail(format!("SHA-256 mismatch: got {got}, expected {}; deleted it. Stop and tell the user", req.sha256));
    }
    std::fs::rename(&part, &dest).map_err(|e| format!("rename: {e}"))?;
    let mut rec = Verified::new();
    rec.insert(path_key(&dest), req.sha256.to_ascii_lowercase());
    if req.extract {
        for f in unzip(&dest, data_dir)? {
            rec.insert(path_key(&f), sha256_file(&f)?);
        }
    }
    Ok((dest, rec))
}

/// Unzip a verified runtime zip into `<zip without .zip>/` with the system's tar (bsdtar
/// refuses absolute and `..` entries by default). Returns every extracted file; a file
/// that isn't in the zip's own listing (planted meanwhile) fails it.
fn unzip(zip: &Path, data_dir: &Path) -> Result<Vec<PathBuf>, String> {
    let dir = extract_dir(zip);
    let mut c = Command::new(system_tool("tar.exe"));
    c.arg("-tf").arg(zip);
    let listed: std::collections::BTreeSet<String> = match run_hidden(c, Duration::from_secs(120))? {
        (true, out, _) => out.lines().map(|l| l.trim().replace('\\', "/").trim_end_matches('/').to_lowercase()).filter(|l| !l.is_empty()).collect(),
        (false, _, err) => return Err(format!("unzip failed: {}", crate::vault::redact_clip(&err, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(300)).0)),
    };
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut c = Command::new(system_tool("tar.exe"));
    c.arg("-xf").arg(zip).arg("-C").arg(&dir);
    match run_hidden(c, Duration::from_secs(600))? {
        (true, _, _) => {}
        (false, _, err) => return Err(format!("unzip failed: {}", crate::vault::redact_clip(&err, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(300)).0)),
    }
    check_extracted(&dir, &listed, &local_dir(data_dir))
}

/// Every file under `dir` (an unzipped runtime) must be in the zip's own `listed` names,
/// with no link and nothing outside `root`. Returns the files.
fn check_extracted(dir: &Path, listed: &std::collections::BTreeSet<String>, root: &Path) -> Result<Vec<PathBuf>, String> {
    let root = std::fs::canonicalize(root).map_err(|e| e.to_string())?;
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).map_err(|e| e.to_string())?.flatten() {
            let p = e.path();
            let ft = e.file_type().map_err(|e| e.to_string())?;
            if ft.is_symlink() || !std::fs::canonicalize(&p).is_ok_and(|c| c.starts_with(&root)) {
                return Err(format!("the zip holds a link or a path outside local-ai/: {}", p.display()));
            }
            if ft.is_dir() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(dir).map(|r| r.to_string_lossy().replace('\\', "/").to_lowercase()).unwrap_or_default();
                if !listed.contains(&rel) {
                    return Err(format!("{} isn't in the zip: not trusting this folder", p.display()));
                }
                out.push(p);
            }
        }
    }
    Ok(out)
}

pub(crate) fn system_tool(name: &str) -> PathBuf {
    std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join(name)).unwrap_or_else(|| name.into())
}

/// Run a child with no window, stdin closed, killed after `timeout`. (ok, stdout, stderr).
fn run_hidden(c: Command, timeout: Duration) -> Result<(bool, String, String), String> {
    run_hidden_in(c, timeout, None, None)
}

/// `run_hidden`, started inside `job` when there is one (`Job::spawn`: suspended until it's
/// in the job, BELOW_NORMAL). The job is dropped as soon as the child exits or times out, so
/// everything the child started ends with it, before the output is read (a leftover child
/// holding the pipes can't stall the read). `stdin`: bytes written to the child's stdin,
/// which is then closed (closed at once when None). Callers pass secrets only this way
/// (never argv or env); nothing here logs them.
pub(crate) fn run_hidden_in(c: Command, timeout: Duration, job: Option<crate::local_supervisor::Job>, stdin: Option<Vec<u8>>) -> Result<(bool, String, String), String> {
    run_hidden_status(c, timeout, job, stdin).map(|(s, out, err)| (s.success(), out, err))
}

/// `run_hidden_in` with the exit status itself (the Mac preview tells ssh's 255 apart).
pub(crate) fn run_hidden_status(mut c: Command, timeout: Duration, job: Option<crate::local_supervisor::Job>, stdin: Option<Vec<u8>>) -> Result<(std::process::ExitStatus, String, String), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match &job {
        Some(j) => j.spawn(&mut c),
        None => c.spawn(),
    }
    .map_err(|e| format!("start: {e}"))?;
    if let (Some(bytes), Some(mut pipe)) = (stdin, child.stdin.take()) {
        // On its own thread: a child that never reads can't block the timeout below (the
        // write fails once the child is killed, and the pipe is closed when this ends).
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = pipe.write_all(&bytes);
        });
    }
    let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let a = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let b = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            drop(job);
            return Err(format!("timed out after {} s", timeout.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    drop(job);
    Ok((status, a.join().unwrap_or_default(), b.join().unwrap_or_default()))
}

// ---------------------------------------------------------------- server flags (allowlist)

#[derive(Clone, Copy, PartialEq)]
enum Val {
    None,
    Num,
    Choice(&'static [&'static str]),
    /// A GGUF under local-ai/models/ (rewritten to its absolute path).
    Model,
    /// `-ot` pattern: `<tensor regex>=<buffer>`, no paths.
    Override,
}

const KV_TYPES: &[&str] = &["f32", "f16", "bf16", "q8_0", "q4_0", "q4_1", "iq4_nl", "q5_0", "q5_1"];
const ON_OFF: &[&str] = &["on", "off", "auto", "1", "0"];

/// llama-server flags server.toml may carry: model and tuning only. Anything else (-hf,
/// --model-url, --log-file, --slot-save-path, --rpc, --host, --port, --api-key...) is refused.
const SERVER_FLAGS: &[(&[&str], Val)] = &[
    (&["-m", "--model"], Val::Model),
    (&["-md", "--model-draft"], Val::Model),
    (&["-c", "--ctx-size"], Val::Num),
    (&["-ngl", "--n-gpu-layers", "--gpu-layers"], Val::Num),
    (&["-fa", "--flash-attn"], Val::Choice(ON_OFF)),
    (&["-ctk", "--cache-type-k"], Val::Choice(KV_TYPES)),
    (&["-ctv", "--cache-type-v"], Val::Choice(KV_TYPES)),
    (&["--cache-reuse"], Val::Num),
    (&["-np", "--parallel"], Val::Num),
    (&["--jinja"], Val::None),
    (&["--n-cpu-moe", "-ncmoe"], Val::Num),
    (&["--cpu-moe", "-cmoe"], Val::None),
    (&["--swa-full"], Val::None),
    (&["-t", "--threads"], Val::Num),
    (&["-tb", "--threads-batch"], Val::Num),
    (&["-b", "--batch-size"], Val::Num),
    (&["-ub", "--ubatch-size"], Val::Num),
    (&["-ot", "--override-tensor"], Val::Override),
    (&["--no-mmap"], Val::None),
    (&["--mlock"], Val::None),
    (&["--draft-max", "--spec-draft-n-max"], Val::Num),
];

/// llama-bench's extra flags (the app adds -m, -p, -n, -fa and -o itself).
const BENCH_FLAGS: &[(&[&str], Val)] = &[
    (&["-ngl", "--n-gpu-layers"], Val::Num),
    (&["-ncmoe", "--n-cpu-moe"], Val::Num),
    (&["-t", "--threads"], Val::Num),
    (&["-b", "--batch-size"], Val::Num),
    (&["-ub", "--ubatch-size"], Val::Num),
    (&["-ctk", "--cache-type-k"], Val::Choice(KV_TYPES)),
    (&["-ctv", "--cache-type-v"], Val::Choice(KV_TYPES)),
    (&["-ot", "--override-tensors"], Val::Override),
    (&["-r", "--repetitions"], Val::Num),
];

/// Check `args` against an allowlist; returns them with model paths made absolute.
fn check_flags(data_dir: &Path, args: &[String], allowed: &[(&[&str], Val)]) -> Result<Vec<String>, String> {
    let mut out = vec![];
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let flag = a.trim();
        let Some((_, kind)) = allowed.iter().find(|(names, _)| names.contains(&flag)) else {
            return Err(format!("{flag:?} isn't an allowed flag (model and tuning flags only; write each value as its own item)"));
        };
        out.push(flag.to_string());
        if *kind == Val::None {
            continue;
        }
        let v = it.next().map(|v| v.trim()).ok_or(format!("{flag} needs a value"))?;
        let v = match kind {
            Val::Num if !v.is_empty() && v.len() <= 9 && v.bytes().all(|b| b.is_ascii_digit()) => v.to_string(),
            Val::Choice(c) if c.contains(&v) => v.to_string(),
            Val::Model => {
                // server.toml stores it absolute: check that form again at launch.
                let rel = Path::new(v).strip_prefix(local_dir(data_dir)).map(|r| r.to_string_lossy().into_owned()).unwrap_or_else(|_| v.to_string());
                confined_in(data_dir, "models", &rel)?.to_string_lossy().into_owned()
            }
            Val::Override if override_ok(v) => v.to_string(),
            _ => return Err(format!("{flag} {v:?}: not an allowed value")),
        };
        out.push(v);
    }
    Ok(out)
}

fn override_ok(v: &str) -> bool {
    let Some((pat, buf)) = v.rsplit_once('=') else { return false };
    !pat.is_empty() && v.len() <= 300 && !v.contains(['/', ':', '"', ' ']) && !buf.is_empty() && buf.bytes().all(|b| b.is_ascii_alphanumeric())
}

// ---------------------------------------------------------------- server.toml

/// `<ORCH_HOME>/local-ai/server.toml`, read by the supervisor (slice 5). Flat keys only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerToml {
    /// A verified runtime under local-ai/bin/ (relative, e.g. "bin/b6100/llama/llama-server.exe").
    pub exe: String,
    /// Model and tuning flags from the allowlist; never --host/--port/--api-key.
    pub args: Vec<String>,
    pub idle_unload_s: u64,
    pub games: Vec<String>,
    /// The GPU lock folder shared with other GPU apps (§7.1); None = [`shared_lock_dir`].
    pub lock_dir: Option<String>,
    pub health_path: String,
}

pub(crate) fn toml_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

pub(crate) fn toml_list(v: &[String]) -> String {
    format!("[{}]", v.iter().map(|s| toml_str(s)).collect::<Vec<_>>().join(", "))
}

impl ServerToml {
    /// The exact file text (what the approval card shows). The exe must be a verified download.
    pub fn render(&self, data_dir: &Path, verified: &Verified) -> Result<String, String> {
        render_server_toml(data_dir, verified, self)
    }
}

/// Write the approved server.toml (atomically), re-checking the exe first. The file always
/// lands at `<data_dir>/local-ai/server.toml`. Returns its path and the SHA-256 of what was
/// written (the app records it; [`check_before_launch`] compares).
pub fn write_server_toml(approved: &Approved, data_dir: &Path, verified: &Verified) -> Result<(PathBuf, String), String> {
    let Action::ServerToml(cfg) = approved.action() else { return Err("this needs the user's approval of this server.toml".into()) };
    let t = cfg.render(data_dir, verified)?;
    let dir = local_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("server.toml");
    let tmp = dir.join("server.toml.tmp");
    let sha = Sha256::digest(t.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
    std::fs::write(&tmp, t).map_err(|e| format!("write server.toml: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("write server.toml: {e}"))?;
    Ok((path, sha))
}

/// For the supervisor, before every launch. It reads server.toml ONCE, parses those bytes,
/// and passes both here: the bytes must be exactly the file the user approved
/// (`approved_sha`, from the app's store), every arg on the allowlist, the lock folder still
/// a local folder with no link on its path, and the exe's runtime folder still the
/// app-verified download ([`verified_runtime`]). Any failure: don't start. Returns the
/// runtime's pins: hold them until the server has exited.
pub fn check_before_launch(data_dir: &Path, verified: &Verified, approved_sha: &str, toml_bytes: &[u8], exe: &Path, args: &[String], lock_dir: Option<&Path>) -> Result<Pinned, String> {
    let got: String = Sha256::digest(toml_bytes).iter().map(|b| format!("{b:02x}")).collect();
    if approved_sha.is_empty() || got != approved_sha {
        return Err("server.toml isn't the file the user approved: not starting the server. Run \"Set up for me\" again".into());
    }
    check_flags(data_dir, args, SERVER_FLAGS)?;
    check_lock_dir(lock_dir.map(Path::to_path_buf).unwrap_or_else(shared_lock_dir).as_path())?;
    verified_runtime(data_dir, verified, exe)
}

fn render_server_toml(data_dir: &Path, verified: &Verified, cfg: &ServerToml) -> Result<String, String> {
    let exe = verified_exe(data_dir, verified, &cfg.exe)?;
    let args = check_flags(data_dir, &cfg.args, SERVER_FLAGS)?;
    if !cfg.health_path.starts_with('/') || cfg.health_path.contains("://") || cfg.health_path.chars().any(|c| c.is_control() || c == ' ') {
        return Err("health_path must be a path like /health".into());
    }
    if !(30..=86_400).contains(&cfg.idle_unload_s) {
        return Err("idle_unload_s must be 30 to 86400".into());
    }
    for g in &cfg.games {
        if g.is_empty() || g.contains(['/', '\\', ':']) || !g.to_ascii_lowercase().ends_with(".exe") {
            return Err(format!("games are program file names like game.exe, not {g:?}"));
        }
    }
    let lock_dir = cfg.lock_dir.as_ref().map(PathBuf::from).unwrap_or_else(shared_lock_dir);
    check_lock_dir(&lock_dir)?;
    let mut t = String::from("# Written by the local AI setup thread. Read by the app's server supervisor.\n");
    t += &format!("exe = {}\n", toml_str(&exe.to_string_lossy()));
    t += &format!("args = {}\n", toml_list(&args));
    t += &format!("idle_unload_s = {}\n", cfg.idle_unload_s);
    t += &format!("games = {}\n", toml_list(&cfg.games));
    t += &format!("lock_dir = {}\n", toml_str(&lock_dir.to_string_lossy()));
    t += &format!("health_path = {}\n", toml_str(&cfg.health_path));
    Ok(t)
}

// ---------------------------------------------------------------- hardware

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vram_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Hardware {
    pub os: String,
    pub cpu: String,
    pub cores: u32,
    pub ram_bytes: u64,
    pub gpus: Vec<Gpu>,
}

/// Read-only CIM and registry queries (playbook §1). The registry's qwMemorySize is the
/// real VRAM; AdapterRAM caps at 4 GB.
const DETECT_PS: &str = r#"$ErrorActionPreference='SilentlyContinue'
$os=Get-CimInstance Win32_OperatingSystem; $cs=Get-CimInstance Win32_ComputerSystem; $p=@(Get-CimInstance Win32_Processor)
$reg=@(Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*' | Where-Object { $_.'HardwareInformation.qwMemorySize' } | ForEach-Object { @{name=[string]$_.DriverDesc; vram=[uint64]$_.'HardwareInformation.qwMemorySize'} })
$gpus=@(Get-CimInstance Win32_VideoController | ForEach-Object { $n=[string]$_.Name; $r=$reg | Where-Object { $_.name -eq $n } | Select-Object -First 1; @{name=$n; vram=$(if ($r) { $r.vram } else { [uint64]$_.AdapterRAM })} })
@{os=[string]$os.Caption; cpu=[string]$p[0].Name; cores=[int]($p | Measure-Object NumberOfCores -Sum).Sum; ram=[uint64]$cs.TotalPhysicalMemory; gpus=$gpus} | ConvertTo-Json -Depth 4 -Compress"#;

/// Parse DETECT_PS's JSON.
pub fn parse_hardware(json: &str) -> Result<Hardware, String> {
    let v: Value = serde_json::from_str(json.trim()).map_err(|e| format!("hardware JSON: {e}"))?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let n = |x: Option<&Value>| x.and_then(Value::as_u64).unwrap_or(0);
    // ConvertTo-Json writes a one-item array as a bare object.
    let gpus = match v.get("gpus") {
        Some(Value::Array(a)) => a.clone(),
        Some(o @ Value::Object(_)) => vec![o.clone()],
        _ => vec![],
    };
    Ok(Hardware {
        os: s("os"),
        cpu: s("cpu"),
        cores: n(v.get("cores")) as u32,
        ram_bytes: n(v.get("ram")),
        gpus: gpus.iter().map(|g| Gpu { name: g.get("name").and_then(Value::as_str).unwrap_or("").trim().into(), vram_bytes: n(g.get("vram")) }).collect(),
    })
}

/// Detect this PC's hardware: one hidden, non-elevated PowerShell running read-only queries.
pub fn detect_hardware() -> Result<Hardware, String> {
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-Command", DETECT_PS]);
    match run_hidden(c, Duration::from_secs(60))? {
        (true, out, _) => parse_hardware(&out),
        (false, _, err) => Err(format!("hardware query failed: {}", crate::vault::redact_clip(&err, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(300)).0)),
    }
}

/// The playbook §2 tier from the largest GPU's VRAM ("T0".."T4").
pub fn tier(hw: &Hardware) -> &'static str {
    let gb = hw.gpus.iter().map(|g| g.vram_bytes).max().unwrap_or(0) as f64 / (1u64 << 30) as f64;
    match gb {
        g if g >= 31.5 => "T4",
        g if g >= 23.5 => "T3",
        g if g >= 15.5 => "T2",
        g if g >= 7.5 => "T1",
        _ => "T0",
    }
}

// ---------------------------------------------------------------- benchmark + cache check

/// One exact llama-bench run, as shown on the card.
#[derive(Clone, Debug, PartialEq)]
pub struct BenchRun {
    pub exe: PathBuf,
    pub gguf: PathBuf,
    /// The full argument list (model included).
    pub args: Vec<String>,
}

impl BenchRun {
    /// `exe` must be a verified `llama-bench` under bin/; `gguf` under models/; `extra` from
    /// the bench allowlist.
    pub fn new(data_dir: &Path, verified: &Verified, exe: &str, gguf: &str, extra: &[String]) -> Result<BenchRun, String> {
        let exe = verified_exe(data_dir, verified, exe)?;
        if !exe.file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case("llama-bench")) {
            return Err("exe must be llama-bench from the verified runtime".into());
        }
        let gguf = confined_in(data_dir, "models", gguf)?;
        let mut args = vec!["-m".to_string(), gguf.to_string_lossy().into_owned()];
        args.extend(["-p", "512,4096,16384", "-n", "128", "-fa", "1", "-o", "json"].map(String::from));
        args.extend(check_flags(data_dir, extra, BENCH_FLAGS)?);
        Ok(BenchRun { exe, gguf, args })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Bench {
    /// (prompt tokens, tok/s) per prefill size.
    pub pp: Vec<(u64, f64)>,
    /// (generated tokens, tok/s).
    pub tg: Vec<(u64, f64)>,
}

/// Parse `llama-bench -o json`.
pub fn parse_bench(json: &str) -> Result<Bench, String> {
    let v: Vec<Value> = serde_json::from_str(json.trim()).map_err(|e| format!("llama-bench JSON: {e}"))?;
    let mut b = Bench::default();
    for r in &v {
        let (p, g) = (r.get("n_prompt").and_then(Value::as_u64).unwrap_or(0), r.get("n_gen").and_then(Value::as_u64).unwrap_or(0));
        let ts = r.get("avg_ts").and_then(Value::as_f64).ok_or("llama-bench row without avg_ts")?;
        match (p, g) {
            (p, 0) if p > 0 => b.pp.push((p, ts)),
            (0, g) if g > 0 => b.tg.push((g, ts)),
            _ => {}
        }
    }
    if b.pp.is_empty() && b.tg.is_empty() {
        return Err("llama-bench reported no results".into());
    }
    Ok(b)
}

/// Run exactly the approved llama-bench command (hidden), re-checking the exe's hash first.
pub fn benchmark(approved: &Approved, data_dir: &Path, verified: &Verified) -> Result<Bench, String> {
    let Action::Bench(run) = approved.action() else { return Err("this needs the user's approval of this benchmark".into()) };
    // Held until the run ends: the exe and the DLLs beside it stay as checked.
    let pins = verified_runtime(data_dir, verified, &run.exe)?;
    let mut c = Command::new(&run.exe);
    c.args(&run.args);
    if let Some(d) = run.exe.parent() {
        c.current_dir(d);
    }
    let ran = run_hidden(c, BENCH_LIMIT)?;
    // Something planted beside the runtime while it ran may have been loaded: fail closed.
    pins.unchanged().map_err(|e| format!("not trusting this benchmark: {e}"))?;
    match ran {
        (true, out, _) => parse_bench(&out),
        (false, _, err) => Err(format!("llama-bench failed: {}", crate::vault::redact_clip(&err, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(400)).0)),
    }
}

/// One exact cache check, as shown on the card.
#[derive(Clone, Debug, PartialEq)]
pub struct CacheRun {
    pub port: u16,
    pub key: String,
    pub model: String,
    pub prompt: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CacheCheck {
    pub first_ms: u64,
    pub second_ms: u64,
    /// The cached time-to-first-token is under 15% of the cold one (playbook §6).
    pub ok: bool,
}

/// One streamed POST /v1/messages over plain HTTP to a loopback server: the time until the
/// first `content_block_delta` event (the first token), not the first header byte, since a
/// streaming server may send headers before it has processed the prompt.
async fn ttft(port: u16, key: &str, body: &str, timeout: Duration) -> Result<Duration, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let go = async {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.map_err(|e| format!("connect: {e}"))?;
        let req = format!(
            "POST /v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nx-api-key: {key}\r\nanthropic-version: 2023-06-01\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let t = Instant::now();
        s.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
        let mut seen: Vec<u8> = vec![];
        loop {
            seen.reserve(4096);
            if s.read_buf(&mut seen).await.map_err(|e| e.to_string())? == 0 {
                return Err("the stream ended before the first token".to_string());
            }
            if seen.windows(19).any(|w| w == b"content_block_delta") {
                return Ok(t.elapsed());
            }
            if seen.len() > 1 << 20 {
                return Err("no token in the first MB".to_string());
            }
        }
    };
    tokio::time::timeout(timeout, go).await.map_err(|_| "the server didn't answer in time".to_string())?
}

/// Send the approved prompt twice: the second time-to-first-token must be under 15% of the
/// first, or prompt caching is broken. Loopback only.
pub async fn cache_check(approved: &Approved) -> Result<CacheCheck, String> {
    let Action::CacheCheck(c) = approved.action() else { return Err("this needs the user's approval of this cache check".into()) };
    if c.key.chars().any(char::is_control) {
        return Err("bad key".into());
    }
    let body = serde_json::json!({"model": c.model, "max_tokens": 16, "stream": true, "messages": [{"role": "user", "content": c.prompt}]}).to_string();
    let first = ttft(c.port, &c.key, &body, CACHE_LIMIT).await?;
    let second = ttft(c.port, &c.key, &body, CACHE_LIMIT).await?;
    Ok(CacheCheck { first_ms: first.as_millis() as u64, second_ms: second.as_millis() as u64, ok: second.as_secs_f64() < 0.15 * first.as_secs_f64() })
}

/// The brief the setup thread starts with: the playbook plus where this app keeps things.
pub fn setup_brief(data_dir: &Path) -> String {
    format!(
        "You are the local AI setup thread. Follow this playbook step by step. ORCH_HOME/local-ai is {}.\n\
Use the app tool local_ai_request for every download (action download: url, sha256, size, dest under bin/ or models/, \
extract true for a runtime zip) and every GPU run (action benchmark or cache_check): the app asks the user, checks the \
SHA-256 and runs it hidden. Never download or run the GPU any other way. Write server.toml with local_ai_request action \
server_toml (the user approves that too).\n\n{PLAYBOOK}",
        local_dir(data_dir).display()
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join("orch-scratch").join(format!("lsetup-{tag}-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn seal() -> crate::WindowSeal {
        crate::test_seal()
    }

    /// A 127.0.0.1 file server: serves `body` for any GET and counts requests.
    pub fn file_server(body: Vec<u8>) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                // Count only downloads: other tests probe freed ports that this one may reuse.
                if !buf.get(..n).unwrap_or_default().starts_with(b"GET /dl/") {
                    continue;
                }
                h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        (port, hits)
    }

    pub fn hex(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    pub fn req(port: u16, body: &[u8], sha: &str, dest: &str) -> DownloadRequest {
        DownloadRequest { url: format!("http://127.0.0.1:{port}/dl/f"), sha256: sha.into(), size: body.len() as u64, dest: dest.into(), ..Default::default() }
    }

    /// Bench JSON a fake llama-bench prints.
    pub const BENCH_OUT: &[u8] = b"@echo [{\"n_prompt\":512,\"n_gen\":0,\"avg_ts\":420.5},{\"n_prompt\":0,\"n_gen\":128,\"avg_ts\":37.2}]\r\n";

    /// Make `link` a directory junction to `target` (mklink /J needs no admin), hidden.
    pub fn junction(link: &Path, target: &Path) {
        use std::os::windows::process::CommandExt;
        let out = Command::new(system_tool("cmd.exe"))
            .arg("/d")
            .arg("/c")
            .arg("mklink")
            .arg("/J")
            .arg(link)
            .arg(target)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "mklink /J {}: {}", link.display(), String::from_utf8_lossy(&out.stderr));
    }

    /// The fake runtime: a llama-bench that prints canned JSON, downloaded and hash-checked
    /// through the real path; its record goes into `v`. Returns its relative path.
    pub fn fake_runtime(home: &Path, name: &str, v: &mut Verified) -> String {
        let body = BENCH_OUT.to_vec();
        let (port, _) = file_server(body.clone());
        let rel = format!("bin/b1/{name}");
        let (_, rec) = download(&Approved::by_window(&seal(), Action::Download(req(port, &body, &hex(&body), &rel))), home, Duration::from_secs(30)).unwrap();
        v.extend(rec);
        rel
    }

    fn toml_ok(cfg: &ServerToml, home: &Path, v: &Verified) -> Result<(PathBuf, String), String> {
        write_server_toml(&Approved::by_window(&seal(), Action::ServerToml(cfg.clone())), home, v)
    }

    #[test]
    fn download_checks_the_sha256_and_deletes_a_mismatch() {
        let home = scratch("dl");
        let body = b"fake gguf bytes 0123456789".to_vec();
        let (port, hits) = file_server(body.clone());
        let ok = Approved::by_window(&seal(), Action::Download(req(port, &body, &hex(&body), "models/a.gguf")));
        let (p, rec) = download(&ok, &home, Duration::from_secs(30)).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), body);
        assert_eq!(p, local_dir(&home).join("models").join("a.gguf"));
        // The approved hash is what gets recorded.
        assert_eq!(verified_hash(&rec, &p), Some(hex(&body)));
        // A wrong hash: nothing is left behind, not even the part file.
        let bad = Approved::by_window(&seal(), Action::Download(req(port, &body, &hex(b"other"), "bin/b2/llama-bench.cmd")));
        let e = download(&bad, &home, Duration::from_secs(30)).unwrap_err();
        assert!(e.contains("SHA-256 mismatch"), "{e}");
        assert!(!local_dir(&home).join("bin/b2/llama-bench.cmd").exists() && !local_dir(&home).join("bin/b2/llama-bench.cmd.part").exists());
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn download_sources_match_the_target() {
        let home = scratch("val");
        let sha = "a".repeat(64);
        let r = |url: &str, dest: &str| DownloadRequest { url: url.into(), sha256: sha.clone(), size: 10, dest: dest.into(), ..Default::default() };
        assert!(r("https://huggingface.co/x/y/resolve/main/m.gguf", "models/m.gguf").validate(&home).is_ok());
        assert!(r("https://github.com/ggml-org/llama.cpp/releases/download/b1/x.zip", "bin/b1/x.zip").validate(&home).is_ok());
        for (bad, dest) in [
            ("https://huggingface.co/x/y/resolve/main/llama-server.exe", "bin/b1/llama-server.exe"),
            ("https://github.com/someone/fork/releases/download/b1/x.zip", "bin/b1/x.zip"),
            ("https://github.com/ggml-org/llama.cpp/releases/download/b1/m.gguf", "models/m.gguf"),
            ("http://huggingface.co/m", "models/m"),
            ("https://evil.example/m", "models/m"),
            ("https://huggingface.co.evil.example/m", "models/m"),
            ("https://user@huggingface.co/m", "models/m"),
            ("https://github.com/ggml-org/llama.cpp/releases/download/../../evil/x.zip", "bin/x.zip"),
            ("file:///c:/x", "models/m"),
            ("http://127.0.0.2/m", "models/m"),
        ] {
            assert!(r(bad, dest).validate(&home).is_err(), "{bad} -> {dest}");
        }
        for bad in ["../x.gguf", "models/../../x", "C:/x.gguf", "/models/x", "models", "other/x", "models\\..\\..\\x"] {
            assert!(r("https://huggingface.co/m", bad).validate(&home).is_err(), "{bad}");
        }
        let mut short = r("https://huggingface.co/m", "models/m.gguf");
        short.sha256 = "abc".into();
        assert!(short.validate(&home).is_err());
        let mut ex = r("https://huggingface.co/m", "models/m.gguf");
        ex.extract = true;
        assert!(ex.validate(&home).is_err(), "extract only for a bin/ zip");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn executables_must_be_verified_downloads() {
        let home = scratch("vexe");
        let mut v = Verified::new();
        let rel = fake_runtime(&home, "llama-bench.cmd", &mut v);
        assert!(verified_exe(&home, &v, &rel).is_ok());
        // A file the agent dropped in bin/ itself, even with a forged record file under local-ai/.
        let other = local_dir(&home).join("bin/b1/other.cmd");
        std::fs::write(&other, "@echo hi\r\n").unwrap();
        std::fs::write(local_dir(&home).join("verified.json"), serde_json::json!({path_key(&other): sha256_file(&other).unwrap()}).to_string()).unwrap();
        assert!(verified_exe(&home, &v, "bin/b1/other.cmd").unwrap_err().contains("hash-checked"));
        // A verified file changed afterwards.
        std::fs::write(local_dir(&home).join(&rel), "@echo changed\r\n").unwrap();
        assert!(verified_exe(&home, &v, &rel).unwrap_err().contains("changed"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn a_runtime_zip_is_unzipped_and_every_file_verified() {
        let home = scratch("zip");
        // Build a zip with the system's tar (bsdtar) from a staging dir outside local-ai/.
        let stage = home.join("stage");
        std::fs::create_dir_all(&stage).unwrap();
        std::fs::write(stage.join("llama-server.exe"), b"not really an exe").unwrap();
        let zip = home.join("rt.zip");
        let mut c = Command::new(system_tool("tar.exe"));
        c.arg("-a").arg("-cf").arg(&zip).arg("-C").arg(&stage).arg("llama-server.exe");
        assert!(run_hidden(c, Duration::from_secs(30)).unwrap().0);
        let body = std::fs::read(&zip).unwrap();
        let (port, _) = file_server(body.clone());
        let mut r = req(port, &body, &hex(&body), "bin/b9/rt.zip");
        r.extract = true;
        let (_, rec) = download(&Approved::by_window(&seal(), Action::Download(r)), &home, Duration::from_secs(30)).unwrap();
        assert!(verified_exe(&home, &rec, "bin/b9/rt/llama-server.exe").is_ok());
        assert_eq!(rec.len(), 2, "the zip and its one file: {rec:?}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn server_toml_takes_only_allowlisted_flags_and_a_verified_exe() {
        let home = scratch("toml");
        let mut v = Verified::new();
        let exe = fake_runtime(&home, "llama-server.cmd", &mut v);
        let mut cfg = ServerToml {
            exe: exe.clone(),
            args: ["-m", "models/m q.gguf", "-c", "65536", "-ngl", "99", "-fa", "on", "-ctk", "q8_0", "--jinja", "-ot", "blk\\.(4|5)\\.ffn_.*_exps\\.=CPU"].map(String::from).to_vec(),
            idle_unload_s: 600,
            games: vec!["game.exe".into()],
            lock_dir: None,
            health_path: "/health".into(),
        };
        // Only an approved server.toml is written, and it is exactly what the card showed.
        let wrong = Approved::by_window(&seal(), Action::CacheCheck(CacheRun { port: 1, key: String::new(), model: String::new(), prompt: String::new() }));
        assert!(write_server_toml(&wrong, &home, &v).is_err());
        let card = Action::ServerToml(cfg.clone()).describe(&home, &v);
        let (p, _) = toml_ok(&cfg, &home, &v).unwrap();
        assert_eq!(p, local_dir(&home).join("server.toml"));
        let t = std::fs::read_to_string(&p).unwrap();
        assert!(card.ends_with(&t), "card: {card}\nfile: {t}");
        let keys: Vec<&str> = t.lines().filter(|l| !l.starts_with('#')).map(|l| l.split(" = ").next().unwrap()).collect();
        assert_eq!(keys, ["exe", "args", "idle_unload_s", "games", "lock_dir", "health_path"]);
        assert!(t.contains(&toml_str(&local_dir(&home).join("models/m q.gguf").to_string_lossy())), "-m made absolute: {t}");
        // No lock_dir given: the shared default.
        assert!(t.contains(&format!("lock_dir = {}", toml_str(&shared_lock_dir().to_string_lossy()))), "{t}");
        // Download, write-anywhere, network and supervisor flags; bad values; models outside models/.
        for bad in [
            &["-hf", "someone/repo"][..], &["--hf-repo", "x"], &["--model-url", "https://x"], &["-mu", "https://x"],
            &["--log-file", "C:/x.log"], &["--slot-save-path", "C:/x"], &["--rpc", "10.0.0.1:50052"],
            &["--host", "0.0.0.0"], &["--port", "1"], &["--api-key", "k"], &["--port=1"],
            &["-c", "64k"], &["-ctk", "evil"], &["-m", "../x.gguf"], &["-m", "bin/x.gguf"], &["-m", "C:/x.gguf"],
            &["-ot", "x=C:/y"], &["-c"],
        ] {
            let mut c = cfg.clone();
            c.args = bad.iter().map(|s| s.to_string()).collect();
            assert!(toml_ok(&c, &home, &v).is_err(), "{bad:?}");
        }
        // The exe must be a verified download under bin/, unchanged.
        for bad in ["../evil.exe", "C:/Windows/System32/cmd.exe", "bin/../../evil.exe", "\\\\server\\share\\x.exe", "bin/b1/unverified.exe"] {
            cfg.exe = bad.into();
            assert!(toml_ok(&cfg, &home, &v).is_err(), "{bad}");
        }
        cfg.exe = exe;
        let mut c = cfg.clone();
        c.games = vec!["C:/x/game.exe".into()];
        assert!(toml_ok(&c, &home, &v).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    /// An unzipped runtime folder holding a file that isn't in the zip's own listing (planted
    /// while it unzipped) is refused; one with exactly the listed files passes.
    #[test]
    fn extracted_files_must_be_in_the_zips_listing() {
        let home = scratch("listing");
        let dir = local_dir(&home).join("bin/b1/rt");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("llama-server.exe"), b"x").unwrap();
        std::fs::write(dir.join("sub/ggml.dll"), b"y").unwrap();
        let listed: std::collections::BTreeSet<String> = ["llama-server.exe", "sub", "sub/ggml.dll"].map(String::from).into();
        assert_eq!(check_extracted(&dir, &listed, &local_dir(&home)).unwrap().len(), 2);
        std::fs::write(dir.join("sub/planted.dll"), b"z").unwrap();
        let e = check_extracted(&dir, &listed, &local_dir(&home)).unwrap_err();
        assert!(e.contains("isn't in the zip"), "{e}");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// The supervisor's launch check: the approved file, unchanged; the verified exe; the
    /// allowlist and the lock folder again.
    #[test]
    fn launch_check_needs_the_approved_file_and_rechecks_everything() {
        let home = scratch("launch");
        let mut v = Verified::new();
        let exe = fake_runtime(&home, "llama-server.cmd", &mut v);
        let cfg = ServerToml { exe: exe.clone(), args: ["-m", "models/m.gguf", "-c", "65536"].map(String::from).to_vec(), idle_unload_s: 600, games: vec![], lock_dir: None, health_path: "/health".into() };
        let (p, sha) = toml_ok(&cfg, &home, &v).unwrap();
        assert_eq!(sha, sha256_file(&p).unwrap());
        let exe_abs = local_dir(&home).join(&exe);
        let args = check_flags(&home, &cfg.args, SERVER_FLAGS).unwrap();
        let bytes = std::fs::read(&p).unwrap();
        check_before_launch(&home, &v, &sha, &bytes, &exe_abs, &args, None).unwrap();
        // Nothing approved, or bytes someone edited (the check hashes what the caller parsed).
        assert!(check_before_launch(&home, &v, "", &bytes, &exe_abs, &args, None).is_err());
        let bad_args: Vec<String> = ["--log-file", "C:/x.log"].map(String::from).to_vec();
        assert!(check_before_launch(&home, &v, &sha, &bytes, &exe_abs, &bad_args, None).is_err(), "args re-checked");
        assert!(check_before_launch(&home, &v, &sha, &bytes, &exe_abs, &args, Some(Path::new(r"\\server\share\l"))).is_err(), "lock_dir re-checked");
        let edited = b"exe = \"C:/evil.exe\"\n";
        assert!(check_before_launch(&home, &v, &sha, edited, &exe_abs, &args, None).unwrap_err().contains("approved"));
        // The file on disk isn't read again: only the bytes passed in count.
        std::fs::write(&p, edited).unwrap();
        check_before_launch(&home, &v, &sha, &bytes, &exe_abs, &args, None).unwrap();
        std::fs::write(&exe_abs, "@echo swapped\r\n").unwrap();
        assert!(check_before_launch(&home, &v, &sha, &bytes, &exe_abs, &args, None).is_err(), "exe re-hashed");
        let _ = std::fs::remove_dir_all(&home);
    }

    /// §7.1: a shared local folder; UNC, relative, `..`, verbatim and links are refused.
    #[test]
    fn lock_dir_is_a_local_folder_without_links() {
        let home = scratch("lock");
        assert!(check_lock_dir(&shared_lock_dir()).is_ok(), "{}", shared_lock_dir().display());
        assert!(!shared_lock_dir().starts_with(&home));
        assert!(check_lock_dir(&home.join("locks")).is_ok());
        for bad in [r"\\server\share\locks", r"relative\locks", r"C:locks", r"C:\x\..\y", r"\\?\C:\locks", r"\locks"] {
            assert!(check_lock_dir(Path::new(bad)).is_err(), "{bad}");
        }
        // A junction (no admin needed) anywhere along the path.
        let target = home.join("real");
        std::fs::create_dir_all(&target).unwrap();
        let link = home.join("jn");
        let mut c = Command::new(system_tool("cmd.exe"));
        c.arg("/d").arg("/c").arg("mklink").arg("/J").arg(&link).arg(&target);
        if run_hidden(c, Duration::from_secs(20)).is_ok_and(|r| r.0) {
            assert!(check_lock_dir(&link.join("locks")).is_err(), "through a junction");
            let _ = std::fs::remove_dir(&link);
        } else {
            panic!("couldn't make a test junction");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn hardware_json_parses_and_tiers() {
        let one = r#"{"os":"Microsoft Windows 11 Pro","cpu":"Example CPU","cores":8,"ram":34359738368,"gpus":{"name":"Example GPU 16GB","vram":17095983104}}"#;
        let hw = parse_hardware(one).unwrap();
        assert_eq!((hw.cores, hw.ram_bytes, hw.gpus.len()), (8, 34359738368, 1));
        assert_eq!(tier(&hw), "T2");
        let two = r#"{"os":"x","cpu":"y","cores":4,"ram":1,"gpus":[{"name":"iGPU","vram":536870912},{"name":"RTX","vram":25769803776}]}"#;
        assert_eq!(tier(&parse_hardware(two).unwrap()), "T3");
        assert_eq!(tier(&parse_hardware(r#"{"gpus":[]}"#).unwrap()), "T0");
        assert!(parse_hardware("not json").is_err());
    }

    /// The real query (read-only, hidden). Ignored by default: it reads this PC.
    #[test]
    #[ignore]
    fn detect_hardware_live() {
        let hw = detect_hardware().unwrap();
        assert!(hw.cores > 0 && hw.ram_bytes > 0, "{hw:?}");
    }

    #[test]
    fn benchmark_runs_exactly_the_approved_verified_command() {
        let home = scratch("bench");
        let mut v = Verified::new();
        let exe = fake_runtime(&home, "llama-bench.cmd", &mut v);
        std::fs::create_dir_all(local_dir(&home).join("models")).unwrap();
        std::fs::write(local_dir(&home).join("models/m.gguf"), b"x").unwrap();
        let run = BenchRun::new(&home, &v, &exe, "models/m.gguf", &["-ngl".into(), "99".into()]).unwrap();
        let card = Action::Bench(run.clone()).describe(&home, &v);
        for part in [run.exe.to_string_lossy().as_ref(), run.gguf.to_string_lossy().as_ref(), "-ngl 99", "-o json", "at most 20 min"] {
            assert!(card.contains(part), "card lacks {part}: {card}");
        }
        let b = benchmark(&Approved::by_window(&seal(), Action::Bench(run.clone())), &home, &v).unwrap();
        assert_eq!(b.pp, vec![(512, 420.5)]);
        assert_eq!(b.tg, vec![(128, 37.2)]);
        // Not llama-bench, not verified, a bad flag, a model outside models/.
        std::fs::write(local_dir(&home).join("bin/b1/llama-bench2.cmd"), "@echo x\r\n").unwrap();
        assert!(BenchRun::new(&home, &v, "bin/b1/llama-bench2.cmd", "models/m.gguf", &[]).is_err());
        assert!(BenchRun::new(&home, &v, &exe, "models/m.gguf", &["--log-file".into(), "x".into()]).is_err());
        assert!(BenchRun::new(&home, &v, &exe, "../m.gguf", &[]).is_err());
        let srv = fake_runtime(&home, "llama-server.cmd", &mut v);
        assert!(BenchRun::new(&home, &v, &srv, "models/m.gguf", &[]).is_err());
        // The exe is swapped after approval for one that also prints valid bench JSON: only
        // the re-hash can refuse it.
        let mut swapped = BENCH_OUT.to_vec();
        swapped.splice(0..0, b"@rem swapped\r\n".iter().copied());
        std::fs::write(&run.exe, swapped).unwrap();
        let e = benchmark(&Approved::by_window(&seal(), Action::Bench(run)), &home, &v).unwrap_err();
        assert!(e.contains("changed"), "{e}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn cache_check_times_the_first_token() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            for delay in [600u64, 20] {
                let (mut s, _) = l.accept().await.unwrap();
                let mut b = vec![0u8; 8192];
                let _ = s.read(&mut b).await;
                // Headers at once (as a streaming server may), the first token after the delay.
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nevent: message_start\n\n").await;
                tokio::time::sleep(Duration::from_millis(delay)).await;
                let _ = s.write_all(b"event: content_block_delta\ndata: {}\n\n").await;
            }
        });
        let run = CacheRun { port, key: "k".into(), model: "m".into(), prompt: "hello".into() };
        let c = cache_check(&Approved::by_window(&seal(), Action::CacheCheck(run))).await.unwrap();
        assert!(c.ok && c.first_ms >= 500, "{c:?}");
        let dl = Approved::by_window(&seal(), Action::Download(DownloadRequest::default()));
        assert!(cache_check(&dl).await.is_err());
    }

    #[test]
    fn card_text_is_cleaned() {
        assert_eq!(clean("x\nfrom https://huggingface.co/official\u{7}", 200), "x from https://huggingface.co/official");
        assert_eq!(clean(&"a".repeat(500), 10).len(), 10);
    }

    #[test]
    fn the_brief_ships_the_playbook() {
        let b = setup_brief(Path::new("C:/scratch"));
        assert!(b.contains("# Local AI setup playbook") && b.contains("local_ai_request"));
    }

    /// Every folder from local-ai/ down to every subfolder of the runtime (empty ones too)
    /// is held before anything is listed: while the result lives none can be renamed or
    /// deleted, so none can be swapped for a junction (or a junction for a real folder). A
    /// junction on the path is refused when it is opened. New files can still be added
    /// beside the held ones: `unchanged` finds them.
    /// The re-list compares exact names: a name that differs from a checked one only in case
    /// (a different file in a case-sensitive folder) is reported.
    #[test]
    fn the_re_list_compares_exact_names() {
        let home = scratch("case");
        std::fs::write(home.join("ggml.dll"), b"x").unwrap();
        let known = Pinned { held: vec![], listed: vec![home.clone()], known: [home.join("ggml.dll")].into() };
        known.unchanged().unwrap();
        let other_case = Pinned { held: vec![], listed: vec![home.clone()], known: [home.join("GGML.dll")].into() };
        assert!(other_case.unchanged().unwrap_err().contains("appeared"));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// A DLL planted beside llama-bench during its run (here by the fake itself) fails the
    /// benchmark, even though the run printed valid results.
    #[test]
    fn a_file_planted_during_a_benchmark_fails_it() {
        let home = scratch("benchplant");
        let mut v = Verified::new();
        let exe = fake_runtime(&home, "llama-bench.cmd", &mut v);
        std::fs::create_dir_all(local_dir(&home).join("models")).unwrap();
        std::fs::write(local_dir(&home).join("models/m.gguf"), b"x").unwrap();
        let run = BenchRun::new(&home, &v, &exe, "models/m.gguf", &[]).unwrap();
        let planting = [b"@echo x> \"%~dp0version.dll\"\r\n".as_slice(), BENCH_OUT].concat();
        std::fs::write(&run.exe, &planting).unwrap();
        v.insert(path_key(&run.exe), sha256_file(&run.exe).unwrap());
        let e = benchmark(&Approved::by_window(&seal(), Action::Bench(run.clone())), &home, &v).unwrap_err();
        assert!(e.contains("appeared") && e.contains("version.dll"), "{e}");
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn the_runtime_folders_are_held_from_local_ai_down() {
        let home = scratch("hold");
        let local = local_dir(&home);
        let dir = local.join("bin").join("b1");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let (exe, dll) = (dir.join("llama-server.exe"), dir.join("ggml.dll"));
        std::fs::write(&exe, b"exe bytes").unwrap();
        std::fs::write(&dll, b"dll bytes").unwrap();
        let mut v = Verified::new();
        for f in [&exe, &dll] {
            v.insert(path_key(f), sha256_file(f).unwrap());
        }
        let held = verified_runtime(&home, &v, &exe).unwrap();
        for d in [local.clone(), local.join("bin"), dir.clone(), dir.join("sub")] {
            assert!(std::fs::rename(&d, d.with_file_name("moved")).is_err(), "{} could be renamed while held", d.display());
        }
        assert!(std::fs::remove_dir(dir.join("sub")).is_err(), "an empty subfolder could be deleted while held");
        held.unchanged().unwrap();
        for planted in [dir.join("version.dll"), dir.join("sub").join("x.dll")] {
            std::fs::write(&planted, b"planted").unwrap();
            assert!(held.unchanged().unwrap_err().contains("appeared"), "{}", planted.display());
            std::fs::remove_file(&planted).unwrap();
        }
        drop(held);
        // Released, the exe's folder is swapped for a junction to an identical copy: refused.
        let copy = local.join("copy");
        std::fs::create_dir_all(copy.join("sub")).unwrap();
        for f in [&exe, &dll] {
            std::fs::copy(f, copy.join(f.file_name().unwrap())).unwrap();
        }
        std::fs::rename(&dir, local.join("bin").join("b1-real")).unwrap();
        junction(&dir, &copy);
        assert!(verified_runtime(&home, &v, &exe).unwrap_err().contains("junction"));
        std::fs::remove_dir(&dir).unwrap();
        let _ = std::fs::remove_dir_all(&home);
    }
}
