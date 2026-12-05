//! Content pipelines: the previous take of a stage, kept on a redo for "Compare with previous
//! take" (P12, docs/pipeline-wave3-plan.md Slice 2).
//!
//! `pipeline_take` runs first on the redo path (before the note is sent) and stays bounded and
//! best-effort: it copies the stage's image and text outputs (each opened with
//! `pipeline_preview::open_plain` and read from that checked handle, at most `TAKE_MAX` in
//! all) into `<app data>/pipeline-takes/<sha256(decision key)[..32]>/` as `0.<ext>`, `1.<ext>`…
//! plus `take.json`. The SHA-256 of each file is taken from the bytes read off the source
//! handle; the copy is read back and must match it, else no take is kept (never half a take).
//! Audio and video aren't kept. No eviction, pruning or folder walk happens here.
//!
//! `pipeline_takes_tidy` runs last, only starting a background thread (one per takes folder at
//! a time): it prunes takes older than `AGE_MAX` or of pipelines (items, stages) no longer in
//! their file, then evicts the oldest past `FOLDER_MAX`. It never touches a folder written in
//! the last `FRESH` seconds (a take being written).
//!
//! `serve_take` serves one file of a take: the name is rebuilt from the index in `take.json`
//! (never a client path), the file is checked on the handle (regular, no link, one hard link,
//! its final path the path itself, inside the takes folder) and its bytes must match the
//! SHA-256 stored at copy time, on every serve. Every refusal is the same 404. Trusted: the
//! bytes read at redo time and the hashes in `take.json`; anything on disk is re-checked.

use super::App;
use crate::api::v1_media::{self, Checked};
use crate::phone::sha256_hex_bytes;
use crate::pipeline::{self, Manifest};
use crate::pipeline_decide as pd;
use crate::pipeline_preview::{self as pp, Kind};
use crate::store::now;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The takes folder, in the app's data dir.
pub(super) const DIR: &str = "pipeline-takes";
/// The most one take copies, in bytes (past it no take is kept).
pub(super) const TAKE_MAX: u64 = 50 * 1024 * 1024;
/// The whole takes folder; the tidy evicts the oldest takes past it.
pub(super) const FOLDER_MAX: u64 = 1024 * 1024 * 1024;
/// Takes older than this (seconds) are pruned.
const AGE_MAX: f64 = 90.0 * 86400.0;
/// The tidy skips a folder written in the last `FRESH` seconds.
const FRESH: u64 = 60;
const META: &str = "take.json";
const META_MAX: u64 = 256 * 1024;

/// `take.json`: whose take it is (so the tidy can find takes of deleted pipelines), the
/// outputs kept (file `i` is `<i>.<exts[i]>`, its SHA-256 `sha256[i]`), those not kept
/// (audio and video) and when.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Take {
    workspace: String,
    pipeline: String,
    item: String,
    stage: String,
    paths: Vec<String>,
    exts: Vec<String>,
    sha256: Vec<String>,
    not_kept: Vec<String>,
    at: f64,
}

impl Take {
    /// The take is whole and its folder is the one its cell keys to.
    fn is_for(&self, name: &str) -> bool {
        let n = self.paths.len();
        self.exts.len() == n && self.sha256.len() == n && n > 0 && folder_name(&self.workspace, &self.pipeline, &self.item, &self.stage) == name
    }
}

/// A cell's takes folder name: the first 32 hex digits of the SHA-256 of its decision key
/// (workspace key, pipeline, item, stage).
fn folder_name(ws: &str, pid: &str, item: &str, stage: &str) -> String {
    crate::phone::sha256_hex(&pd::decision_key(ws, pid, item, stage))[..32].to_string()
}

/// All of a checked file, if it is at most `max` bytes.
fn read_capped(c: &Checked, max: u64) -> Option<Vec<u8>> {
    let mut buf = Vec::new();
    (&c.file).take(max + 1).read_to_end(&mut buf).ok()?;
    (buf.len() as u64 <= max).then_some(buf)
}

/// Open `p` checked on the handle (regular, no link or junction, one hard link, its final
/// path the path itself) and only if that final path is inside `base_key` (a `pp::key`).
fn open_inside(base_key: &str, p: &Path) -> Option<Checked> {
    v1_media::open_attachment(p, &[], &[]).filter(|c| pp::within(base_key, &c.key))
}

/// The takes folder as a comparison key (canonical), or None if it doesn't exist.
fn base_key(base: &Path) -> Option<String> {
    Some(pp::key(&base.canonicalize().ok()?))
}

/// A takes folder's `take.json`, checked like a take file.
fn read_meta(base_key: &str, dir: &Path) -> Option<Take> {
    let c = open_inside(base_key, &dir.join(META))?;
    serde_json::from_slice(&read_capped(&c, META_MAX)?).ok()
}

/// The size cap of a kept kind, None for one that isn't kept (audio, video, other).
fn kept_max(ext: &str) -> Option<u64> {
    match pp::kind_of(ext)? {
        Kind::Image => Some(pp::IMAGE_MAX),
        Kind::Text => Some(pp::TEXT_MAX),
        Kind::Av => None,
    }
}

/// Copy the kept outputs of `t`'s cell into the new folder `tmp` (`tmp_key` its key) and
/// write its `take.json`. `outputs`: each output with the SHA-256 decide_checked took of it.
/// None: keep no take.
fn write_take(tmp: &Path, tmp_key: &str, mut t: Take, root: Option<&str>, outputs: &[(&String, &String)], dirs: &[PathBuf], own: &[PathBuf]) -> Option<()> {
    let mut total = 0u64;
    for &(p, seen) in outputs {
        if t.paths.contains(p) || t.not_kept.contains(p) {
            continue;
        }
        let ext = Path::new(p).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
        let Some(max) = kept_max(&ext) else {
            t.not_kept.push(p.clone());
            continue;
        };
        let c = pp::open_plain(Path::new(&t.workspace), root, p, dirs, own)?;
        if c.size > max || total + c.size > TAKE_MAX {
            return None;
        }
        let bytes = read_capped(&c, max)?;
        total += bytes.len() as u64;
        if total > TAKE_MAX {
            return None;
        }
        // The hash of the bytes read off the source handle: what the copy must be.
        let sha = sha256_hex_bytes(&bytes);
        // And the bytes decide_checked hashed (the ones the user redid): a file changed in
        // between keeps no take.
        if sha != *seen {
            return None;
        }
        let file = tmp.join(format!("{}.{ext}", t.paths.len()));
        std::fs::write(&file, &bytes).ok()?;
        drop(bytes);
        #[cfg(test)]
        tests::tamper(&file);
        let back = read_capped(&open_inside(tmp_key, &file)?, max)?;
        if sha256_hex_bytes(&back) != sha {
            return None;
        }
        t.paths.push(p.clone());
        t.exts.push(ext);
        t.sha256.push(sha);
    }
    if t.paths.is_empty() {
        return None;
    }
    std::fs::write(tmp.join(META), serde_json::to_vec(&t).ok()?).ok()
}

/// A folder's direct files' total size (links and folders count nothing).
fn dir_size(dir: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(dir) else { return 0 };
    rd.flatten().filter_map(|e| std::fs::symlink_metadata(e.path()).ok()).filter(|m| m.is_file()).map(|m| m.len()).sum()
}

/// The take's pipeline, item or stage is no longer in its file (or its workspace is gone).
/// An unreadable or invalid file keeps the take (it may be mid-edit).
fn gone(t: &Take) -> bool {
    let ws = Path::new(&t.workspace);
    if t.workspace.is_empty() || !ws.is_dir() {
        return true;
    }
    match pipeline::load(ws, &t.pipeline) {
        Err(e) => e.starts_with("no pipeline"),
        Ok(p) => p.manifest.is_some_and(|m| !m.items.iter().any(|i| i.id == t.item && i.stages.contains_key(&t.stage))),
    }
}

/// `md` is a plain folder: not a link or junction (never followed).
fn plain_dir(md: &std::fs::Metadata) -> bool {
    md.is_dir() && !md.file_type().is_symlink()
}

/// A folder written in the last `FRESH` seconds (or whose time can't be read).
fn fresh(md: &std::fs::Metadata) -> bool {
    md.modified().ok().and_then(|m| m.elapsed().ok()).is_none_or(|age| age.as_secs() < FRESH)
}

/// The tidy's work on the takes folder `base`: skip folders written in the last `FRESH`
/// seconds; remove leftovers, unreadable takes, takes older than `AGE_MAX` and takes whose
/// pipeline/item/stage is gone; then evict the oldest until the whole is at most `cap` bytes.
fn tidy(base: &Path, cap: u64, now: f64) {
    let (Some(bkey), Ok(rd)) = (base_key(base), std::fs::read_dir(base)) else { return };
    let mut total = 0u64;
    let mut old: Vec<(f64, u64, PathBuf)> = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        // Only plain folders: a link or junction isn't the app's and is never followed.
        let Ok(md) = std::fs::symlink_metadata(&p) else { continue };
        if !plain_dir(&md) {
            continue;
        }
        let size = dir_size(&p);
        if fresh(&md) {
            total += size;
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        match read_meta(&bkey, &p).filter(|t| t.is_for(&name)) {
            Some(t) if now - t.at <= AGE_MAX && !gone(&t) => {
                total += size;
                old.push((t.at, size, p));
            }
            _ => {
                let _ = std::fs::remove_dir_all(&p);
            }
        }
    }
    #[cfg(test)]
    tests::before_evict();
    old.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, size, p) in old {
        if total <= cap {
            break;
        }
        // A redo may have rewritten this cell's folder since the scan.
        if std::fs::symlink_metadata(&p).is_ok_and(|md| !fresh(&md)) && std::fs::remove_dir_all(&p).is_ok() {
            total -= size;
        }
    }
}

/// The takes folders being tidied now (one tidy per folder at a time).
static TIDYING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Takes `base` off `TIDYING` when the tidy ends, even by a panic.
struct Tidying(PathBuf);

impl Drop for Tidying {
    fn drop(&mut self) {
        TIDYING.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| d != &self.0);
    }
}

impl App {
    fn takes_dir(&self) -> PathBuf {
        self.paths.data_dir.join(DIR)
    }

    /// Keep a copy of the stage's image and text outputs before a redo (bounded, best-effort:
    /// any failure keeps no take and the redo goes on unchanged). `outputs`: each output with
    /// the SHA-256 decide_checked took of it. The new take replaces the cell's old one; a redo
    /// that keeps no take drops the old one too (it would be two redos old).
    pub(super) fn pipeline_take(&self, ws: &str, pid: &str, item: &str, stage: &str, root: Option<&str>, outputs: &[(&String, &String)]) {
        #[cfg(test)]
        tests::probe(self, "take");
        let base = self.takes_dir();
        if std::fs::create_dir_all(&base).is_err() {
            return;
        }
        let name = folder_name(ws, pid, item, stage);
        let tmp = base.join(format!("{name}.tmp-{:016x}", rand::random::<u64>()));
        if std::fs::create_dir(&tmp).is_err() {
            return;
        }
        let (dirs, own) = v1_media::served_dirs(self);
        let t = Take { workspace: ws.into(), pipeline: pid.into(), item: item.into(), stage: stage.into(), at: now(), ..Default::default() };
        let ok = base_key(&tmp).and_then(|k| write_take(&tmp, &k, t, root, outputs, &dirs, &own));
        let dest = base.join(&name);
        // The old take aside, then the new one in: if either fails, the new one is dropped.
        let aside = base.join(format!("{name}.old-{:016x}", rand::random::<u64>()));
        let swapped = ok.is_some() && (!dest.exists() || std::fs::rename(&dest, &aside).is_ok()) && std::fs::rename(&tmp, &dest).is_ok();
        if !swapped {
            let _ = std::fs::remove_dir_all(&tmp);
            // take.json first: a folder without it is never listed or served. Only a plain
            // folder: a link or junction planted there is never followed (left as is).
            if std::fs::symlink_metadata(&dest).is_ok_and(|md| plain_dir(&md)) {
                let _ = std::fs::remove_file(dest.join(META));
                let _ = std::fs::remove_dir_all(&dest);
            }
        }
        let _ = std::fs::remove_dir_all(&aside);
    }

    /// Evict and prune kept takes on a background thread (a no-op while one still runs on
    /// this takes folder); returns at once.
    pub(super) fn pipeline_takes_tidy(self: &Arc<Self>) {
        #[cfg(test)]
        tests::probe(self, "tidy");
        let base = self.takes_dir();
        {
            let mut running = TIDYING.lock().unwrap_or_else(|e| e.into_inner());
            if running.contains(&base) {
                return;
            }
            running.push(base.clone());
        }
        let guard = Tidying(base);
        std::thread::spawn(move || {
            tidy(&guard.0, FOLDER_MAX, now());
            drop(guard);
        });
    }

    /// `extras.takes`: `{"item/stage": {paths, not_kept, at}}` for the cells of pipeline `pid`
    /// that have a previous take.
    pub(super) fn pipeline_takes(&self, ws: &str, pid: &str, m: &Manifest) -> Value {
        let base = self.takes_dir();
        let Some(bkey) = base_key(&base) else { return json!({}) };
        let mut out = serde_json::Map::new();
        for it in &m.items {
            for sid in it.stages.keys() {
                let name = folder_name(ws, pid, &it.id, sid);
                if let Some(t) = read_meta(&bkey, &base.join(&name)).filter(|t| t.is_for(&name)) {
                    out.insert(format!("{}/{sid}", it.id), json!({"paths": t.paths, "not_kept": t.not_kept, "at": t.at}));
                }
            }
        }
        Value::Object(out)
    }

    /// `GET /api/pipelines/{id}/take?item=&stage=&path=`: one file of a kept take (every
    /// refusal the same 404).
    pub(crate) fn serve_take(&self, ws: &str, pid: &str, item: &str, stage: &str, path: &str) -> Response {
        self.take_file(ws, pid, item, stage, path).unwrap_or_else(|| (StatusCode::NOT_FOUND, "no such file").into_response())
    }

    fn take_file(&self, ws: &str, pid: &str, item: &str, stage: &str, path: &str) -> Option<Response> {
        for (what, id) in [("pipeline id", pid), ("item id", item), ("stage id", stage)] {
            pipeline::check_id(what, id).ok()?;
        }
        let base = self.takes_dir();
        let bkey = base_key(&base)?;
        let name = folder_name(ws, pid, item, stage);
        let dir = base.join(&name);
        let t = read_meta(&bkey, &dir).filter(|t| t.is_for(&name))?;
        let i = t.paths.iter().position(|p| p == path)?;
        let ext = &t.exts[i];
        let max = kept_max(ext)?;
        // The name is the app's (index and an allowlisted extension), never the client's path.
        let c = open_inside(&bkey, &dir.join(format!("{i}.{ext}")))?;
        let bytes = read_capped(&c, max)?;
        if sha256_hex_bytes(&bytes) != t.sha256[i] {
            return None;
        }
        let ct = if pp::kind_of(ext)? == Kind::Text { "text/plain; charset=utf-8" } else { crate::web::mime_for(ext) };
        Some((StatusCode::OK, pp::headers(ct), bytes).into_response())
    }
}

#[cfg(test)]
#[path = "pipeline_takes_tests.rs"]
mod tests;
