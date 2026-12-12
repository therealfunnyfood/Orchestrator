//! Review packets (docs/review-packet-protocol.md): the orchestrator opens a packet
//! (`review_open`), binds it to a new reviewer thread at spawn (`spawn_thread review=<id>`),
//! and the reviewer records its verdict with `review_verdict`.
//!
//! The store (`Store::reviews`) is the only authority for a packet's binding, state, verdict,
//! findings, hashes and log. Files in the packet folder (`CONTEXT.md`, `verdict.md`) are copies
//! for people: the reviewer has Bash and can write anything in the workspace, so nothing here is
//! ever read back.
//!
//! Every file the app writes for a packet goes through `safe_write`/`safe_append`: each path
//! component below the workspace is checked for reparse points (junctions, links), the file is
//! opened, and its handle's final path must be the expected path inside the workspace before
//! any byte is written (closes a check-then-swap race).

use serde::{Deserialize, Serialize};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Component, Path, PathBuf};

/// The packet folder, relative to the workspace.
pub const DIR: &str = ".orchestrator/reviews";
/// Packet kinds: a fresh review, a diff-only re-review, a plan review.
pub const KINDS: [&str; 3] = ["fresh", "rereview", "plan"];
/// Verdicts, longest first so a prefix match picks the right one.
pub const VERDICTS: [&str; 3] = ["PASS-WITH-NITS", "FIX-REQUIRED", "PASS"];
/// Closed packets kept in the store (the oldest go first).
pub const KEEP_CLOSED: usize = 100;
const MAX_VERDICT_BYTES: usize = 8_000;
const MAX_FIELD: usize = 2_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Packet {
    pub id: String,
    pub workspace: String,
    pub kind: String,
    pub range: String,
    pub worktree: String,
    pub plan: String,
    pub area: String,
    /// Prior findings (a re-review checks these).
    pub findings: Vec<String>,
    pub hashes: Vec<String>,
    /// `docs/review-log-<area>.md` or "" (no log line).
    pub log: String,
    pub opened_at: f64,
    /// The bound thread's row: (name, created_at). A later thread reusing the name doesn't match.
    pub bound_name: String,
    pub bound_created_at: f64,
    pub closed: bool,
    pub closed_at: f64,
    pub verdict: String,
    pub verdict_text: String,
    /// Why the log line wasn't written ("" = written, or no log).
    pub log_failed: String,
}

impl Packet {
    pub fn bound(&self) -> bool {
        !self.bound_name.is_empty()
    }

    pub fn bound_to(&self, name: &str, created_at: f64) -> bool {
        self.bound() && self.bound_name == name && self.bound_created_at == created_at
    }

    /// The role a packet's reviewer gets.
    pub fn role(&self) -> &'static str {
        if self.kind == "plan" { "plan-reviewer" } else { "reviewer" }
    }

    /// Its folder, relative to the workspace.
    pub fn rel_dir(&self) -> String {
        format!("{DIR}/{}", self.id)
    }
}

/// A trimmed field; a longer one than MAX_FIELD is refused (never cut).
fn field(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.len() > MAX_FIELD {
        return Err(format!("a field is too long (max {MAX_FIELD} bytes): point at a file instead"));
    }
    Ok(s.to_string())
}

fn fields(v: Vec<String>) -> Result<Vec<String>, String> {
    v.iter().map(|f| field(f)).filter(|f| !matches!(f, Ok(f) if f.is_empty())).collect()
}

/// A new packet from `review_open`'s arguments (not yet given an id or a time).
pub fn new_packet(args: &serde_json::Value) -> Result<Packet, String> {
    let s = |k: &str| args.get(k).and_then(serde_json::Value::as_str).unwrap_or("");
    let strs = |k: &str| -> Vec<String> {
        args.get(k).and_then(serde_json::Value::as_array).map(|a| a.iter().filter_map(|v| v.as_str()).map(str::to_string).collect()).unwrap_or_default()
    };
    let (kind, range, worktree, plan, area, log) = (s("kind"), s("range"), s("worktree"), s("plan"), s("area"), s("log"));
    let (findings, hashes) = (strs("findings"), strs("hashes"));
    let kind = if kind.trim().is_empty() { "fresh" } else { kind.trim() };
    if !KINDS.contains(&kind) {
        return Err(format!("kind must be one of {}", KINDS.join(", ")));
    }
    if range.trim().is_empty() && plan.trim().is_empty() {
        return Err("give a range (commits) or a plan to review".into());
    }
    let log = log.trim();
    if !log.is_empty() {
        check_log_path(log)?;
    }
    if findings.len() > 50 || hashes.len() > 50 {
        return Err("at most 50 findings and 50 hashes".into());
    }
    Ok(Packet {
        kind: kind.into(),
        range: field(range)?,
        worktree: field(worktree)?,
        plan: field(plan)?,
        area: field(area)?,
        findings: fields(findings)?,
        hashes: fields(hashes)?,
        log: log.into(),
        ..Default::default()
    })
}

/// A log path is exactly `docs/review-log-<a-z0-9->.md` (relative, forward slashes): no
/// absolute path, drive letter, `..` or other file.
pub fn check_log_path(log: &str) -> Result<(), String> {
    let bad = || Err(format!("log must be docs/review-log-<area>.md (a-z, 0-9 and -), not {log}"));
    let Some(area) = log.strip_prefix("docs/review-log-").and_then(|r| r.strip_suffix(".md")) else {
        return bad();
    };
    if area.is_empty() || !area.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return bad();
    }
    Ok(())
}

/// Is `rel` (relative to `root`) free of reparse points in every component that exists, from
/// the workspace root down? A missing component is fine (it's made as a plain folder).
pub fn is_reparse_free(root: &Path, rel: &str) -> bool {
    let mut p = root.to_path_buf();
    for c in Path::new(rel).components() {
        match c {
            Component::Normal(n) => p.push(n),
            _ => return false,
        }
        match std::fs::symlink_metadata(&p) {
            Ok(m) if is_reparse(&m) => return false,
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return false,
        }
    }
    true
}

fn is_reparse(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    m.file_type().is_symlink() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

/// The verdict from a reviewer's report: its first non-empty line starts with PASS,
/// PASS-WITH-NITS or FIX-REQUIRED. Returns (verdict, the report trimmed).
pub fn parse_verdict(text: &str) -> Result<(&'static str, String), String> {
    let text = text.trim();
    if text.len() > MAX_VERDICT_BYTES {
        return Err(format!("the verdict is too long (max {MAX_VERDICT_BYTES} bytes): keep it to the verdict line and one finding per line"));
    }
    let first = text.lines().next().unwrap_or("").trim().trim_start_matches(['*', '#', ' ']);
    let v = VERDICTS.iter().find(|v| {
        first.strip_prefix(**v).is_some_and(|rest| rest.is_empty() || !rest.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-'))
    });
    match v {
        Some(v) => Ok((v, text.to_string())),
        None => Err("the first line must start with PASS, PASS-WITH-NITS or FIX-REQUIRED".into()),
    }
}

/// CONTEXT.md, the reviewer's packet (what to read, what to do, how to report).
pub fn render(p: &Packet) -> String {
    let mut s = format!("# Review packet {}\n\n## Reads\n", p.id);
    let line = |s: &mut String, k: &str, v: &str| {
        if !v.is_empty() {
            s.push_str(&format!("- {k}: {v}\n"));
        }
    };
    line(&mut s, "Range", &p.range);
    line(&mut s, "Worktree", &p.worktree);
    line(&mut s, "Plan", &p.plan);
    line(&mut s, "Area", &p.area);
    line(&mut s, "Hashes", &p.hashes.join(", "));
    if !p.findings.is_empty() {
        s.push_str("- Prior findings to check:\n");
        for f in &p.findings {
            s.push_str(&format!("  - {f}\n"));
        }
    }
    s.push_str("- Checklist: docs/dev-playbook.md §3 and §12. Reading outside this packet is allowed.\n\n## Does\n");
    s.push_str(match p.kind.as_str() {
        "rereview" => "A diff-only re-review: check that each prior finding is fixed by the new commits and that the fix \
breaks nothing else. Don't re-review the rest.\n",
        "plan" => "Review the plan only, read-only: wrong assumptions and gaps, each with file:line.\n",
        _ => "A fresh review of the whole range: correctness, tests, the project's rules.\n",
    });
    s.push_str(&format!("\n## Writes\nYour verdict, once, with the review_verdict tool (id {}). It is the only way to record it: \
the app writes verdict.md and the log line itself. Don't write files here. You are single-turn: after the verdict, \
this packet is closed.\n", p.id));
    s.push_str("\n## Check\nThe verdict's first line is PASS, PASS-WITH-NITS or FIX-REQUIRED; then one finding per line \
(file:line, HIGH/MED/LOW, fix); then what you didn't review. At most 12 lines.\n");
    s
}

/// verdict.md, a copy of the store's record for people.
pub fn render_verdict(p: &Packet, thread: &str) -> String {
    format!("<!-- written by the app from its store; this file is never read back -->\n# {} verdict: {}\n\nThread: {thread}\n\n{}\n", p.id, p.verdict, p.verdict_text)
}

/// The log line for a closed packet.
pub fn log_line(p: &Packet, thread: &str, date: &str) -> String {
    let hashes = if p.hashes.is_empty() { p.range.clone() } else { p.hashes.join(",") };
    format!("- {date} {} {}: {} on {} ({}, {thread})\n", p.id, p.kind, p.verdict, hashes, p.area)
}

#[cfg(test)]
thread_local! {
    /// Tests: runs after the path checks, before the file is opened (the swap race).
    pub static BEFORE_OPEN: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// Tests: runs after the checks, right before a folder is made (the swap race).
    pub static BEFORE_MKDIR: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
    /// Tests: runs after the bytes are written, right before the rename; gets the temp file.
    pub static BEFORE_RENAME: std::cell::RefCell<Option<Box<dyn Fn(&Path)>>> = const { std::cell::RefCell::new(None) };
    /// Tests: runs after a refused handle check, right before the cleanup (a second swap).
    pub static BEFORE_CLEANUP: std::cell::RefCell<Option<Box<dyn Fn()>>> = const { std::cell::RefCell::new(None) };
}

fn before_cleanup() {
    #[cfg(test)]
    BEFORE_CLEANUP.with(|h| {
        if let Some(f) = h.borrow().as_ref() {
            f()
        }
    });
}

fn before_mkdir() {
    #[cfg(test)]
    BEFORE_MKDIR.with(|h| {
        if let Some(f) = h.borrow().as_ref() {
            f()
        }
    });
}

fn before_open() {
    #[cfg(test)]
    BEFORE_OPEN.with(|h| {
        if let Some(f) = h.borrow().as_ref() {
            f()
        }
    });
}

/// The opened file's final path (links and junctions resolved).
fn final_path(f: &std::fs::File) -> Option<PathBuf> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, VOLUME_NAME_DOS};
    let mut buf = vec![0u16; 2048];
    // SAFETY: the handle is open for the call; `buf` has the length passed.
    let n = unsafe { GetFinalPathNameByHandleW(f.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) } as usize;
    if n == 0 || n >= buf.len() {
        return None;
    }
    buf.truncate(n);
    Some(PathBuf::from(String::from_utf16_lossy(&buf)))
}

/// Delete the open file itself (gone when the handle closes), not whatever its path names now.
/// The handle must have been opened with DELETE access.
fn delete_by_handle(f: &std::fs::File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileDispositionInfo, SetFileInformationByHandle, FILE_DISPOSITION_INFO};
    let info = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the handle is open for the call; `info` is a live FILE_DISPOSITION_INFO of the size passed.
    unsafe { SetFileInformationByHandle(f.as_raw_handle(), FileDispositionInfo, (&raw const info).cast(), std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32) != 0 }
}

/// Rename the open file itself to `to` (replacing a file there), not whatever its old path
/// names now. The handle must have been opened with DELETE access.
fn rename_by_handle(f: &std::fs::File, to: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileRenameInfo, SetFileInformationByHandle, FILE_RENAME_INFO};
    let name: Vec<u16> = to.as_os_str().encode_wide().collect();
    let head = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
    let size = head + (name.len() + 1) * 2;
    // u64 words keep the buffer aligned for the struct's handle field.
    let mut buf = vec![0u64; size.div_ceil(8)];
    let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
    // SAFETY: `buf` is zeroed, aligned and `size` bytes long: the header plus the name and a
    // trailing NUL; the handle is open for the call.
    let ok = unsafe {
        (*info).Anonymous.ReplaceIfExists = true;
        (*info).FileNameLength = (name.len() * 2) as u32;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (&raw mut (*info).FileName).cast::<u16>(), name.len());
        SetFileInformationByHandle(f.as_raw_handle(), FileRenameInfo, info.cast_const().cast(), size as u32)
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Is the handle's final path exactly `want` (case-insensitive, as Windows paths are)?
fn handle_is(f: &std::fs::File, want: &Path) -> bool {
    final_path(f).is_some_and(|got| got.to_string_lossy().to_lowercase() == want.to_string_lossy().to_lowercase())
}

/// The checked, expected real path of `rel` in the workspace.
fn expected(ws: &Path, rel: &str) -> Result<PathBuf, String> {
    if !is_reparse_free(ws, rel) {
        return Err(format!("{rel}: a link or junction is in the path; nothing was written"));
    }
    let root = std::fs::canonicalize(ws).map_err(|e| format!("can't resolve the workspace: {e}"))?;
    let mut want = root.clone();
    for c in Path::new(rel).components() {
        want.push(c.as_os_str());
    }
    Ok(want)
}

/// Make `rel_dir` (plain folders), one component at a time: each existing one is checked for a
/// reparse point; each new one is checked on its own handle after it is made, and removed again
/// (only what this call made) if it landed outside the workspace.
fn make_dir(ws: &Path, rel_dir: &str) -> Result<(), String> {
    if !is_reparse_free(ws, rel_dir) {
        return Err(format!("{rel_dir}: a link or junction is in the path; nothing was written"));
    }
    let root = std::fs::canonicalize(ws).map_err(|e| format!("can't resolve the workspace: {e}"))?;
    let (mut at, mut want) = (ws.to_path_buf(), root);
    for c in Path::new(rel_dir).components() {
        at.push(c.as_os_str());
        want.push(c.as_os_str());
        match std::fs::symlink_metadata(&at) {
            Ok(m) if is_reparse(&m) => return Err(format!("{rel_dir}: a link or junction is in the path; nothing was written")),
            Ok(_) => continue,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("can't check {rel_dir}: {e}")),
        }
        before_mkdir();
        std::fs::create_dir(&at).map_err(|e| format!("can't create {rel_dir}: {e}"))?;
        if !dir_is(&at, &want) {
            let _ = std::fs::remove_dir(&at);
            return Err(format!("{rel_dir}: the folder changed into a link or junction; nothing was written"));
        }
    }
    Ok(())
}

/// Is the folder at `at`, opened by handle, really `want`?
fn dir_is(at: &Path, want: &Path) -> bool {
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(at).ok().is_some_and(|f| handle_is(&f, want))
}

/// Replace `rel` (relative to `ws`) with `bytes`: a temp file next to it, checked on its handle
/// before any byte is written, then renamed over it. A file already there (hand-written) is
/// replaced, never read.
pub fn safe_write(ws: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let parent = Path::new(rel).parent().and_then(|p| p.to_str()).unwrap_or("").replace('\\', "/");
    make_dir(ws, &parent)?;
    let name = Path::new(rel).file_name().and_then(|n| n.to_str()).ok_or("bad file name")?;
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let tmp_rel = format!("{parent}/.{name}.{}-{seq}.tmp", std::process::id());
    let want_tmp = expected(ws, &tmp_rel)?;
    let want = expected(ws, rel)?;
    before_open();
    let tmp_path = ws.join(&tmp_rel);
    let mut f = std::fs::OpenOptions::new().write(true).create_new(true).access_mode(GENERIC_WRITE | DELETE).open(&tmp_path).map_err(|e| format!("can't write {rel}: {e}"))?;
    if !handle_is(&f, &want_tmp) {
        delete_by_handle(&f);
        return Err(format!("{rel}: the folder changed into a link or junction; nothing was written"));
    }
    // Written, and checked once more on the open handle before the rename.
    let done = f.write_all(bytes).and_then(|_| f.sync_all());
    #[cfg(test)]
    BEFORE_RENAME.with(|h| {
        if let Some(g) = h.borrow().as_ref() {
            g(&tmp_path)
        }
    });
    if done.is_ok() && !handle_is(&f, &want_tmp) {
        delete_by_handle(&f);
        return Err(format!("{rel}: the folder changed while writing; nothing was renamed into place"));
    }
    if let Err(e) = done.and_then(|_| rename_by_handle(&f, &ws.join(rel))) {
        delete_by_handle(&f);
        return Err(format!("can't write {rel}: {e}"));
    }
    drop(f);
    // The renamed file must be where it was meant to land.
    let landed = std::fs::File::open(ws.join(rel)).ok().is_some_and(|f| handle_is(&f, &want));
    if !landed {
        return Err(format!("{rel}: the folder changed while writing; check it by hand"));
    }
    Ok(())
}

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const DELETE: u32 = 0x0001_0000;
/// FILE_GENERIC_WRITE without FILE_WRITE_DATA: what std's append mode asks for.
const APPEND_ONLY: u32 = 0x0012_0114;

/// Append `line` to `rel` (relative to `ws`), keeping every earlier byte: opened in append
/// mode, checked on its handle before the write.
pub fn safe_append(ws: &Path, rel: &str, line: &str) -> Result<(), String> {
    let parent = Path::new(rel).parent().and_then(|p| p.to_str()).unwrap_or("").replace('\\', "/");
    make_dir(ws, &parent)?;
    let want = expected(ws, rel)?;
    before_open();
    let path = ws.join(rel);
    // An existing file is opened as it is; a missing one is made only here, so a refusal below
    // can remove exactly what this call made.
    let (mut f, made) = match std::fs::OpenOptions::new().read(true).append(true).open(&path) {
        Ok(f) => (f, false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // DELETE access, so a refusal removes this very file, not what the path names later.
            (std::fs::OpenOptions::new().read(true).append(true).create_new(true).access_mode(GENERIC_READ | APPEND_ONLY | DELETE).open(&path).map_err(|e| format!("can't open {rel}: {e}"))?, true)
        }
        Err(e) => return Err(format!("can't open {rel}: {e}")),
    };
    if !handle_is(&f, &want) {
        before_cleanup();
        if made {
            delete_by_handle(&f);
        }
        return Err(format!("{rel}: the path changed into a link or junction; nothing was written"));
    }
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut lead = "";
    if len > 0 {
        let mut last = [0u8; 1];
        if f.seek(SeekFrom::End(-1)).and_then(|_| f.read_exact(&mut last)).is_ok() && last[0] != b'\n' {
            lead = "\n";
        }
    }
    f.write_all(format!("{lead}{line}").as_bytes()).and_then(|_| f.sync_all()).map_err(|e| format!("can't append to {rel}: {e}"))
}
