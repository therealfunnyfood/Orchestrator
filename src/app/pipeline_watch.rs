//! Content pipelines: the output-folder watch (P3, docs/pipeline-wave4-plan.md Slice 2).
//!
//! On each scan (the 30 s tick and the one after every `pipeline_update`), files that are new
//! in the `output_dir` of a stage that is working, in review or redo are appended to that
//! stage's outputs (`pipeline::add_outputs`). Polling only: no OS watcher, no thread.
//! - Only a stage whose `output_dir` has `{item}` is watched (a folder shared by items would
//!   hand one item's files to another). The folder comes only from `checked_dir` (refused:
//!   skipped); one level, never into a subfolder.
//! - Taken: a plain name (the preview's rules) with an extension the preview knows (and in the
//!   stage's `kinds`, if it has any), not listed by the stage (outputs, choices, evidence) and
//!   not one the agent removed; then opened by the preview's own check
//!   (`pipeline_preview::open_plain`: a regular file, no link or junction, one hard link).
//!   Skipped unopened: dotfiles, `~$*`, `*.tmp`, `*.part`, `*.crdownload`, and files changed
//!   less than 10 s ago (from the listing; still being written).
//! - Bounds per workspace per scan (`WatchBudget`, owned by the scan): ≤ 100 folders visited
//!   (round-robin: a cut scan leaves a cursor the next one starts at), ≤ 500 entries read per
//!   folder (a bigger folder is only read that far), ≤ 1,000 files opened. A folder whose
//!   modified time is unchanged is not read again unless its last listing skipped a young or
//!   temp file or ran out of budget (`pending`). ≤ `MAX_OUTPUTS` per stage. At most one
//!   `add_outputs` per pipeline per scan, only when something is new.
//! - The agent wins on removal: a path that leaves a stage's outputs (one the app added or
//!   the agent's own) is in its removed set and never added again. The sets live per
//!   pipeline in `<app data>/pipeline-watch/<sha256(floor_key)[..32]>.json`, so a restart
//!   doesn't forget them; a state file that can't be read stops the watch for that pipeline.

use super::App;
use crate::pipeline::{self, out_key, Item, Manifest, Stage, StageState, MAX_OUTPUTS};
use crate::pipeline_decide as pd;
use crate::pipeline_preview::{kind_of, listed, open_plain, plain_path, Kind};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const MAX_DIRS: usize = 100;
const MAX_ENTRIES: usize = 500;
const MAX_CHECKS: usize = 1000;
/// A file changed more recently than this may still be being written.
const SETTLE: Duration = Duration::from_secs(10);
const STATE_DIR: &str = "pipeline-watch";
/// A state file bigger than this isn't read (the watch stops for that pipeline) or written.
const MAX_STATE: usize = 8 * 1024 * 1024;
/// State files looked at by the first prune of a workspace after the app starts.
const MAX_SWEEP: usize = 10_000;

/// One workspace's watch: the round-robin cursor and the listing cache,
/// behind one lock (the scan after a `pipeline_update` and the 30 s tick can overlap).
#[derive(Default)]
pub(super) struct WatchState {
    /// (pipeline id, cell index) the next scan starts at, after a scan ran out of budget.
    cursor: Option<(String, usize)>,
    /// Bumped each time the cursor is set or cleared.
    gen: u64,
    /// `pipeline|item|stage` → the folder's modified time at its last listing.
    seen: HashMap<String, Listing>,
    /// Pipelines watched since the app started (pruned when their file is gone).
    ids: BTreeSet<String>,
    /// The state folder was swept for this workspace's leftovers since the app started.
    swept: bool,
    #[cfg(test)]
    listed: usize,
    #[cfg(test)]
    opened: usize,
}

/// One scan's budget: `pipeline_scan` owns it and hands it to each `pipeline_watch` and to
/// the prune, so overlapping scans never share one.
#[derive(Default)]
pub(super) struct WatchBudget {
    dirs: usize,
    checks: usize,
    /// It ran out: the cursor it left stays for the next scan.
    cut: bool,
    /// The cursor's `gen` when this scan first looked: its prune clears only a cursor nobody
    /// moved since.
    gen: Option<u64>,
}

struct Listing {
    mtime: SystemTime,
    pending: bool,
}

/// What the watch remembers of one pipeline (the state file).
#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Saved {
    /// `floor_key(ws, id)`: whose file this is (the prune checks it).
    key: String,
    /// item → stage → sets.
    #[serde(default)]
    cells: BTreeMap<String, BTreeMap<String, Sets>>,
}

#[derive(Default, Clone, PartialEq, Serialize, Deserialize)]
struct Sets {
    /// Outputs the app added that are still listed (the board's "found in folder" mark).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    added: Vec<String>,
    /// The stage's outputs in its folder at the last look.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    seen: Vec<String>,
    /// Paths that left the outputs: never added again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    removed: Vec<String>,
}

impl Sets {
    fn is_empty(&self) -> bool {
        self.added.is_empty() && self.seen.is_empty() && self.removed.is_empty()
    }
}

/// Watched: its `output_dir` names one folder per item.
fn watched(s: &Stage) -> bool {
    s.output_dir.as_deref().is_some_and(|d| d.contains("{item}"))
}

/// Stage `s`'s folder for item `item`, as written in outputs (relative to `root`).
fn rel_dir(s: &Stage, item: &str) -> String {
    s.output_dir.as_deref().unwrap_or("").replace("{item}", item).trim_end_matches(['/', '\\']).to_string()
}

/// `p` names a file directly in `dir` (both as `out_key`s).
fn in_dir(p: &str, dir: &str) -> bool {
    out_key(p).rsplit_once('/').is_some_and(|(d, _)| d == dir)
}

/// The stage kinds a file with extension `ext` counts as (none: the preview doesn't know it).
fn kinds_of(ext: &str) -> &'static [&'static str] {
    match kind_of(ext) {
        None => &[],
        Some(Kind::Image) => &["image"],
        Some(Kind::Av) if matches!(ext, "mp3" | "wav" | "ogg" | "m4a") => &["audio"],
        Some(Kind::Av) if ext == "webm" => &["video", "audio"],
        Some(Kind::Av) => &["video"],
        Some(Kind::Text) if ext == "json" => &["data", "text"],
        Some(Kind::Text) => &["text"],
    }
}

/// A name some program writes and renames later: skipped, and its folder read again.
fn temp_name(name: &str) -> bool {
    let n = name.to_lowercase();
    n.starts_with("~$") || [".tmp", ".part", ".crdownload"].iter().any(|x| n.ends_with(x))
}

fn state_path(data_dir: &Path, ws: &str, id: &str) -> PathBuf {
    data_dir.join(STATE_DIR).join(format!("{}.json", name_of(&pd::floor_key(ws, id))))
}

fn name_of(key: &str) -> String {
    // sha256(key)[..32] in hex: the first 16 bytes.
    Sha256::digest(key.as_bytes()).iter().take(16).map(|b| format!("{b:02x}")).collect()
}

/// The state file, `Ok(None)` if there is none; `Err` if it can't be trusted.
/// Only a regular file (no link) is read, and at most `MAX_STATE` bytes of it.
fn read_state(path: &Path) -> Result<Option<Saved>, ()> {
    use std::io::Read;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
    // A link is opened itself, not followed, so the handle's type says so.
    let f = match std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(()),
    };
    if !f.metadata().is_ok_and(|md| md.is_file()) {
        return Err(());
    }
    let mut bytes = vec![];
    f.take(MAX_STATE as u64 + 1).read_to_end(&mut bytes).map_err(|_| ())?;
    if bytes.len() > MAX_STATE {
        return Err(());
    }
    serde_json::from_slice(&bytes).map(Some).map_err(|_| ())
}

/// A state file's name: 32 lowercase hex digits and `.json`.
fn state_name(n: &str) -> bool {
    n.strip_suffix(".json").is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// `t` (a FILETIME: 100 ns since 1601) is less than `SETTLE` ago, or in the future.
fn young(t: u64) -> bool {
    const TO_UNIX: u64 = 116_444_736_000_000_000;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() / 100).unwrap_or(0) as u64 + TO_UNIX;
    now < t.saturating_add(SETTLE.as_nanos() as u64 / 100)
}

/// Bring the sets in line with `m`: what left a stage's outputs is removed for good (at most
/// `MAX_OUTPUTS` per stage; a stage whose removed set is full takes nothing more), `added`
/// keeps only what is still listed, `seen` is the outputs now; stages and items gone, and
/// empty entries, are dropped.
fn reconcile(saved: &mut Saved, m: &Manifest) {
    let mut cells: BTreeMap<String, BTreeMap<String, Sets>> = BTreeMap::new();
    for it in &m.items {
        for s in m.stages.iter().filter(|s| watched(s)) {
            let dir = out_key(&rel_dir(s, &it.id));
            let outs: Vec<String> = it.stages.get(&s.id).map(|st| st.outputs.iter().filter(|o| in_dir(o, &dir)).cloned().collect()).unwrap_or_default();
            let keys: HashSet<String> = outs.iter().map(|o| out_key(o)).collect();
            let mut sets = saved.cells.get_mut(&it.id).and_then(|c| c.remove(&s.id)).unwrap_or_default();
            for gone in sets.seen.iter().filter(|p| !keys.contains(&out_key(p))) {
                if sets.removed.len() < MAX_OUTPUTS && !sets.removed.iter().any(|r| out_key(r) == out_key(gone)) {
                    sets.removed.push(gone.clone());
                }
            }
            sets.added.retain(|p| keys.contains(&out_key(p)));
            sets.seen = outs;
            if !sets.is_empty() {
                cells.entry(it.id.clone()).or_default().insert(s.id.clone(), sets);
            }
        }
    }
    saved.cells = cells;
}

/// What one folder listing found.
#[derive(Default)]
struct Found {
    taken: Vec<String>,
    /// Read it again next scan even if unchanged.
    pending: bool,
    /// The scan's file-check budget ran out with files left here.
    cut: bool,
    #[cfg(test)]
    listed: usize,
    #[cfg(test)]
    opened: usize,
}

/// List one folder (`dir`, checked) of cell `(it, s, st)` within the scan's budget;
/// `(ws, root)` locate the paths it builds.
fn list_dir(b: &mut WatchBudget, (ws, root): (&Path, Option<&str>), (it, s, st): (&Item, &Stage, &StageState), sets: &Sets, dir: &Path, dirs: &pd::Dirs) -> Found {
    let mut f = Found::default();
    let Ok(rd) = std::fs::read_dir(dir) else {
        f.pending = true;
        return f;
    };
    #[cfg(test)]
    {
        f.listed += 1;
    }
    let rel = rel_dir(s, &it.id);
    let known: HashSet<String> = listed(st).chain(sets.removed.iter().map(String::as_str)).map(out_key).collect();
    let room = MAX_OUTPUTS - st.outputs.len();
    let now = SystemTime::now();
    for e in rd.take(MAX_ENTRIES) {
        let Ok(e) = e else {
            f.pending = true;
            continue;
        };
        let Some(name) = e.file_name().to_str().map(str::to_string) else { continue };
        if temp_name(&name) {
            f.pending = true;
            continue;
        }
        if name.starts_with('.') || !e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let ext = Path::new(&name).extension().and_then(|x| x.to_str()).unwrap_or("").to_lowercase();
        let kinds = kinds_of(&ext);
        if kinds.is_empty() || (!s.kinds.is_empty() && !kinds.iter().any(|k| s.kinds.iter().any(|x| x == k))) {
            continue;
        }
        let path = format!("{rel}/{name}");
        if !plain_path(&path) || known.contains(&out_key(&path)) || f.taken.iter().any(|t| out_key(t) == out_key(&path)) {
            continue;
        }
        // Still being written (or dated in the future): not yet.
        let settled = e.metadata().and_then(|md| md.modified()).ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|d| d >= SETTLE);
        if !settled {
            f.pending = true;
            continue;
        }
        if f.taken.len() >= room {
            // Full: what is left is read again when the agent frees room.
            f.pending = true;
            break;
        }
        if b.checks >= MAX_CHECKS {
            f.pending = true;
            f.cut = true;
            break;
        }
        b.checks += 1;
        #[cfg(test)]
        {
            f.opened += 1;
        }
        // The listing can show a time from before a write still going on (Windows updates
        // it when the writer closes): the open handle's time decides. A file that can't be
        // opened now (a writer that shares nothing) is tried again too.
        match open_plain(ws, root, &path, &dirs.0, &dirs.1) {
            Some(c) if !young(c.mtime) => f.taken.push(path),
            _ => f.pending = true,
        }
    }
    f
}

/// The scan ran out at cell `k` of pipeline `id`: the next scan starts there. Only the first
/// cut of a scan sets the cursor (a later pipeline, with nothing left, mustn't move it).
fn cut_at(w: &mut WatchState, b: &mut WatchBudget, id: &str, k: usize) {
    if !b.cut {
        b.cut = true;
        w.cursor = Some((id.to_string(), k));
        w.gen += 1;
    }
}

impl App {
    fn watch_state(&self, ws: &str) -> Arc<Mutex<WatchState>> {
        self.pipeline_watch_state.lock().unwrap().entry(pd::ws_key(ws)).or_default().clone()
    }

    /// Files new in a working, review or redo stage's `output_dir` added to its outputs.
    /// Called by the scan before anything else looks at pipeline `id`; `Some` replaces the
    /// manifest for the rest of that pipeline's scan.
    /// `b`: this scan's budget (`pipeline_scan` owns it).
    pub(super) fn pipeline_watch(&self, ws: &str, id: &str, m: &Manifest, b: &mut WatchBudget) -> Option<Manifest> {
        if !m.stages.iter().any(watched) {
            return None;
        }
        let arc = self.watch_state(ws);
        let mut w = arc.lock().unwrap_or_else(|e| e.into_inner());
        w.ids.insert(id.to_string());
        // The file as it is now, under the watch lock: an overlapping scan's older copy must
        // not mark an output that is still listed as removed.
        let fresh = pipeline::load(Path::new(ws), id).ok().filter(|p| p.errors.is_empty()).and_then(|p| p.manifest)?;
        let m = &fresh;
        b.gen.get_or_insert(w.gen);
        let path = state_path(&self.paths.data_dir, ws, id);
        let key = pd::floor_key(ws, id);
        let Ok(saved) = read_state(&path).and_then(|s| match s {
            Some(s) if s.key != key => Err(()),
            s => Ok(s),
        }) else {
            eprintln!("pipeline watch: {} can't be read; {id} isn't watched", path.display());
            return None;
        };
        let before = saved.clone();
        let mut saved = saved.unwrap_or_else(|| Saved { key, ..Default::default() });
        reconcile(&mut saved, m);

        // The cells to look at, in board order; a cut scan's cursor says where to start.
        let cells: Vec<(&Item, &Stage, &StageState)> = m.items.iter()
            .flat_map(|it| m.stages.iter().filter(|s| watched(s)).filter_map(move |s| {
                it.stages.get(&s.id).filter(|st| pipeline::WATCHED.contains(&st.status.as_str())).map(|st| (it, s, st))
            })).collect();
        let keys: HashSet<String> = cells.iter().map(|(it, s, _)| format!("{id}|{}|{}", it.id, s.id)).collect();
        let prefix = format!("{id}|");
        w.seen.retain(|k, _| !k.starts_with(&prefix) || keys.contains(k));
        // From the cursor to the end, never wrapping: what comes before it waits for the next
        // round (a scan that isn't cut clears the cursor), so a big pipeline can't starve the rest.
        let n = cells.len();
        let from = match &w.cursor {
            Some((cid, k)) if cid == id => *k,
            Some((cid, _)) if id < cid.as_str() => n,
            _ => 0,
        };
        let dirs = crate::api::v1_media::served_dirs(self);
        let mut adds: Vec<(String, String, Vec<String>)> = vec![];
        for (k, &(it, s, st)) in cells.iter().enumerate().skip(from) {
            let none = Sets::default();
            let sets = saved.cells.get(&it.id).and_then(|c| c.get(&s.id)).unwrap_or(&none);
            if sets.removed.len() >= MAX_OUTPUTS || st.outputs.len() >= MAX_OUTPUTS {
                continue;
            }
            if b.dirs >= MAX_DIRS || b.checks >= MAX_CHECKS {
                cut_at(&mut w, b, id, k);
                break;
            }
            b.dirs += 1;
            let ck = format!("{id}|{}|{}", it.id, s.id);
            let Ok(dir) = super::pipeline_dir::checked_dir(ws, m, &it.id, &s.id, &dirs) else {
                w.seen.remove(&ck);
                continue;
            };
            let mtime = std::fs::metadata(&dir).and_then(|d| d.modified()).ok();
            if let (Some(c), Some(t)) = (w.seen.get(&ck), mtime) {
                if !c.pending && c.mtime == t {
                    continue;
                }
            }
            let f = list_dir(b, (Path::new(ws), m.root.as_deref()), (it, s, st), sets, &dir, &dirs);
            #[cfg(test)]
            {
                w.listed += f.listed;
                w.opened += f.opened;
            }
            match mtime {
                Some(t) => w.seen.insert(ck, Listing { mtime: t, pending: f.pending }),
                None => w.seen.remove(&ck),
            };
            if !f.taken.is_empty() {
                adds.push((it.id.clone(), s.id.clone(), f.taken));
            }
            if f.cut {
                cut_at(&mut w, b, id, k);
                break;
            }
        }

        let mut out = None;
        if !adds.is_empty() {
            match pipeline::add_outputs(Path::new(ws), id, &adds) {
                Ok(Some(m2)) => {
                    reconcile(&mut saved, &m2);
                    for (item, stage, paths) in &adds {
                        let Some(sets) = saved.cells.get_mut(item).and_then(|c| c.get_mut(stage)) else { continue };
                        for p in paths {
                            if sets.seen.contains(p) && !sets.added.contains(p) {
                                sets.added.push(p.clone());
                            }
                        }
                    }
                    self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": id}));
                    out = Some(m2);
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("pipeline watch: {id}: {e}");
                    // Not added: look again next scan.
                    for (item, stage, _) in &adds {
                        if let Some(l) = w.seen.get_mut(&format!("{id}|{item}|{stage}")) {
                            l.pending = true;
                        }
                    }
                }
            }
        }
        if before.as_ref() != Some(&saved) && !(before.is_none() && saved.cells.is_empty()) {
            self.watch_save(&path, &saved, before.is_none());
        }
        out
    }

    fn watch_save(&self, path: &Path, saved: &Saved, new: bool) {
        let text = match serde_json::to_vec(saved) {
            Ok(t) if t.len() <= MAX_STATE => t,
            _ => {
                eprintln!("pipeline watch: {} would be too big; not saved", path.display());
                return;
            }
        };
        if new {
            if let Some(d) = path.parent() {
                let _ = std::fs::create_dir_all(d);
            }
        }
        if let Err(e) = crate::durable::write_atomic(path, &text) {
            eprintln!("pipeline watch: can't write {}: {e}", path.display());
        }
    }

    /// Forget the watch state of `ws`'s pipelines not in `good` (the scan, after its loop):
    /// ends this scan's budget, and deletes the state file of each pipeline whose file is
    /// gone (a broken one keeps it). The first prune after the app starts also sweeps the
    /// state folder for this workspace's files (only names rebuilt from their `floor_key`).
    pub(super) fn pipeline_watch_prune(&self, ws: &str, good: &[String], b: &WatchBudget) {
        let arc = self.watch_state(ws);
        let mut w = arc.lock().unwrap_or_else(|e| e.into_inner());
        // This scan's budget ends here. It clears the cursor only if it didn't run out and
        // nobody moved the cursor since it started (an overlapping scan that ran out keeps it).
        let done = !b.cut && b.gen.is_none_or(|g| g == w.gen);
        if w.cursor.is_some() && (done || w.cursor.as_ref().is_some_and(|(id, _)| !good.contains(id))) {
            w.cursor = None;
            w.gen += 1;
        }
        w.seen.retain(|k, _| k.split('|').next().is_some_and(|id| good.iter().any(|g| g == id)));
        let file = |id: &str| Path::new(ws).join(crate::tasks::DIR).join(pipeline::SUBDIR).join(format!("{id}.json"));
        let gone = |id: &str| !good.iter().any(|g| g == id) && pipeline::check_id("", id).is_ok() && std::fs::symlink_metadata(file(id)).is_err();
        let mut drop: BTreeSet<String> = w.ids.iter().filter(|id| gone(id)).cloned().collect();
        if !w.swept {
            w.swept = true;
            let mine = format!("{}|", pd::ws_key(ws));
            let dir = self.paths.data_dir.join(STATE_DIR);
            for e in std::fs::read_dir(&dir).into_iter().flatten().take(MAX_SWEEP).flatten() {
                if !e.file_name().to_str().is_some_and(state_name) {
                    continue;
                }
                let Ok(Some(s)) = read_state(&e.path()) else { continue };
                let named = e.file_name().to_str() == Some(&format!("{}.json", name_of(&s.key)));
                if let Some(id) = s.key.strip_prefix(&mine).filter(|id| named && gone(id)) {
                    drop.insert(id.to_string());
                }
            }
        }
        for id in drop {
            let _ = std::fs::remove_file(state_path(&self.paths.data_dir, ws, &id));
            w.ids.remove(&id);
        }
    }

    /// The board's "found in folder" marks for pipeline `id`: `{item: {stage: [paths]}}`,
    /// the outputs the watch added that are still listed (display only).
    pub(super) fn pipeline_watch_view(&self, ws: &str, id: &str) -> Value {
        let Ok(Some(s)) = read_state(&state_path(&self.paths.data_dir, ws, id)) else { return Value::Null };
        let mut out = serde_json::Map::new();
        for (item, stages) in s.cells {
            let marks: serde_json::Map<String, Value> = stages.into_iter().filter(|(_, x)| !x.added.is_empty()).map(|(st, x)| (st, json!(x.added))).collect();
            if !marks.is_empty() {
                out.insert(item, Value::Object(marks));
            }
        }
        Value::Object(out)
    }

    #[cfg(test)]
    pub(super) fn watch_cursor(&self, ws: &str) -> Option<(String, usize)> {
        self.watch_state(ws).lock().unwrap().cursor.clone()
    }

    #[cfg(test)]
    pub(super) fn watch_counts(&self, ws: &str) -> (usize, usize) {
        let arc = self.watch_state(ws);
        let w = arc.lock().unwrap();
        (w.listed, w.opened)
    }
}

#[cfg(test)]
#[path = "pipeline_watch_tests.rs"]
mod tests;
