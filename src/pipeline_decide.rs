//! App-owned pipeline state (docs/content-pipeline-design.md §3, §4; protocol "Decisions are
//! not in the file"): the user's decisions per item/stage and the gate floor per stage. Both
//! live in the app's data (`Store`), never in the manifest an agent can write, and both are
//! keyed by the pipeline's FILE id (`<id>.json`), never the `id` written inside it.
//!
//! - A **decision** (approved / redo + note) is bound to an output fingerprint: a SHA-256
//!   over the stage's listed outputs and each one's bytes. If any byte or the list changes,
//!   the decision is void and the stage waits for review again. An output that isn't a plain
//!   file (the preview's checks: no link or junction, one hard link, no folder, inside the
//!   workspace) or is over `HASH_MAX` can't be approved (fail closed).
//! - The **gate floor** is the strictest gate the app has seen for a stage id of a pipeline
//!   (kept even if the file is deleted and recreated), plus every `needs` dependency it has
//!   seen. The effective gate is the stricter of the floor and the file. In a pipeline the
//!   app has never seen, a stage starts at the file's "user" or "check" (never "auto"); once
//!   the pipeline has floors, every new stage id starts at "user". The user's own gate per
//!   stage (`StageFloor::user`, set in the window) overrides both, looser or stricter.
//!
//! Pure functions over the store's maps (plus a hash cache); the app (app/pipeline_app.rs)
//! owns the locking, the Needs-you entries and the IPC op.

use crate::pipeline::{Manifest, StageState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The longest redo note (characters).
pub const MAX_NOTE: usize = 2000;
/// Caps on the app's own maps (oldest decisions go first; a stage without a floor entry
/// still gets the fail-closed default, so a full map never loosens anything).
pub const MAX_DECISIONS: usize = 20_000;
pub const MAX_FLOOR_PIPELINES: usize = 2_000;
pub const MAX_FLOOR_STAGES: usize = 200;
/// The largest output hashed (the largest the preview serves): bigger can't be approved.
pub const HASH_MAX: u64 = crate::api::v1_media::MEDIA_FILE_MAX;
/// A cached hash is used at most this long, even if the file's stamp is unchanged.
const CACHE_AGE: Duration = Duration::from_secs(10 * 60);
const CACHE_MAX: usize = 10_000;

/// The app's data and config dirs, and its own media folders in them (v1_media::served_dirs).
pub type Dirs = (Vec<PathBuf>, Vec<PathBuf>);

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Decision {
    /// approved | redo | picked (P16: a pick approves the stage)
    pub verdict: String,
    /// Picked: the choice id (never its agent-written label or path).
    pub pick: String,
    pub note: String,
    /// `Outputs::fingerprint` of the outputs the user decided on.
    pub fingerprint: String,
    /// Approved: each output's SHA-256 then (the record of which bytes were approved; the
    /// fingerprint binds them).
    pub hashes: Vec<String>,
    pub at: f64,
    /// Where it was made: "window" (the phone's signed intent comes in wave 2).
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StageFloor {
    pub gate: String,
    pub needs: Vec<String>,
    /// The user's own gate for this stage (P18), set only in the window
    /// (`App::pipeline_set_gate`); when set it is the gate, looser or stricter than the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<String>,
}

/// The floors of one pipeline, by stage id.
pub type Floors = BTreeMap<String, StageFloor>;

/// A workspace path as a stable key part (case and trailing separators don't matter).
pub fn ws_key(ws: &str) -> String {
    ws.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase()
}

/// `file_id`: the pipeline's file name (`<id>.json`), never the id inside it.
pub fn floor_key(ws: &str, file_id: &str) -> String {
    format!("{}|{file_id}", ws_key(ws))
}

pub fn decision_key(ws: &str, file_id: &str, item: &str, stage: &str) -> String {
    format!("{}|{file_id}|{item}|{stage}", ws_key(ws))
}

/// The Needs-you entry's `ref_id` for one item/stage review.
pub fn review_ref(pipeline: &str, item: &str, stage: &str) -> String {
    format!("pipeline:{pipeline}/{item}/{stage}")
}

/// The stricter of two gates (unknown counts as "user": fail closed).
fn stricter<'a>(a: &'a str, b: &'a str) -> &'a str {
    if crate::pipeline::gate_rank(Some(a)) <= crate::pipeline::gate_rank(Some(b)) { a } else { b }
}

/// A stage's gate as the file says it, normalized to one of GATES (unknown: "user").
fn file_gate(g: Option<&str>) -> &'static str {
    crate::pipeline::GATES[crate::pipeline::gate_rank(g)]
}

/// The floor a stage id the app has never seen starts at: "user" if the app already knows
/// the pipeline or the workspace has floors (a renamed or recreated file is never new);
/// only in a workspace's first pipeline, the file's gate if it's "user" or "check".
fn first_floor(g: Option<&str>, known: bool) -> &'static str {
    match file_gate(g) {
        "check" if !known => "check",
        _ => "user",
    }
}

/// The stages a stage needs, as the file says (a missing `needs`: the previous stage).
fn file_needs(m: &Manifest, i: usize) -> Vec<String> {
    match &m.stages[i].needs {
        Some(n) => n.clone(),
        None if i > 0 => vec![m.stages[i - 1].id.clone()],
        None => vec![],
    }
}

/// Raise the floors with what the file says now. `ws_known`: the workspace already has
/// floors for some pipeline file (so a file the app hasn't seen starts every stage at
/// "user"). Returns whether anything changed (save).
pub fn ratchet(floors: &mut Floors, m: &Manifest, ws_known: bool) -> bool {
    let known = !floors.is_empty() || ws_known;
    let mut changed = false;
    for (i, s) in m.stages.iter().enumerate() {
        let needs = file_needs(m, i);
        let room = floors.len() < MAX_FLOOR_STAGES;
        match floors.get_mut(&s.id) {
            Some(f) => {
                let g = stricter(&f.gate, file_gate(s.gate.as_deref())).to_string();
                if g != f.gate {
                    f.gate = g;
                    changed = true;
                }
                for n in needs {
                    if !f.needs.contains(&n) && f.needs.len() < crate::pipeline::MAX_STAGES * 2 {
                        f.needs.push(n);
                        changed = true;
                    }
                }
            }
            None if room => {
                floors.insert(s.id.clone(), StageFloor { gate: first_floor(s.gate.as_deref(), known).into(), needs, user: None });
                changed = true;
            }
            None => {}
        }
    }
    changed
}

/// A stage's effective gate and needs: the user's own gate if set (P18), else the stricter
/// of the floor and the file (a stage with no floor entry is treated as "user", fail-closed).
pub fn effective(floors: &Floors, m: &Manifest, stage: &str) -> StageFloor {
    let Some(i) = m.stages.iter().position(|s| s.id == stage) else {
        return StageFloor { gate: "user".into(), needs: vec![], user: None };
    };
    let s = &m.stages[i];
    let mut needs = file_needs(m, i);
    let gate = match floors.get(stage) {
        Some(f) => {
            for n in &f.needs {
                if !needs.contains(n) {
                    needs.push(n.clone());
                }
            }
            match &f.user {
                // The user's own setting is the gate, whatever the file or the floor says.
                Some(u) => file_gate(Some(u)).to_string(),
                None => stricter(&f.gate, file_gate(s.gate.as_deref())).to_string(),
            }
        }
        // Never seen (`ratchet` adds every stage it has room for): the user's.
        None => "user".to_string(),
    };
    StageFloor { gate, needs, user: floors.get(stage).and_then(|f| f.user.clone()) }
}

/// A stage's listed outputs as they are now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outputs {
    /// SHA-256 over the list and each output's content hash (or why it has none).
    pub fingerprint: String,
    /// Each output's SHA-256 ("" when it has none).
    pub hashes: Vec<String>,
    /// Why these outputs can't be approved; None: they can.
    pub problem: Option<String>,
    /// A check stage's listed evidence file can't be shown (missing, refused, too big or
    /// unreadable): the app's own words, never blocking (`review_outputs`).
    pub evidence_problem: Option<&'static str>,
}

/// (size, creation, last write, change time, volume serial, file id) of an opened file: a
/// hash cached under the same stamp is reused by the board and for cells awaiting review
/// (the change time moves on every write and isn't set by the usual "touch" calls; a file
/// swapped in by a rename has another id). A deliberate reset of all the times is caught by
/// the Needs-you scan, which rehashes approved cells without the cache, and by Approve,
/// which always rehashes; CACHE_AGE bounds the rest.
pub(crate) type Stamp = (u64, i64, i64, i64, u64, [u8; 16]);
static CACHE: Mutex<Option<HashMap<String, (Stamp, String, Instant)>>> = Mutex::new(None);

pub(crate) fn stamp(c: &crate::api::v1_media::Checked) -> Option<Stamp> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FileBasicInfo, FileIdInfo, GetFileInformationByHandleEx, FILE_BASIC_INFO, FILE_ID_INFO};
    let h = c.file.as_raw_handle();
    // SAFETY: zeroed is a valid FILE_BASIC_INFO and FILE_ID_INFO; the handle is open; each
    // size passed is its own struct's.
    let mut b: FILE_BASIC_INFO = unsafe { std::mem::zeroed() };
    let mut id: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetFileInformationByHandleEx(h, FileBasicInfo, &mut b as *mut _ as *mut _, std::mem::size_of::<FILE_BASIC_INFO>() as u32) != 0
            && GetFileInformationByHandleEx(h, FileIdInfo, &mut id as *mut _ as *mut _, std::mem::size_of::<FILE_ID_INFO>() as u32) != 0
    };
    ok.then_some((c.size, b.CreationTime, b.LastWriteTime, b.ChangeTime, id.VolumeSerialNumber, id.FileId.Identifier))
}

/// The SHA-256 of an opened, checked file (read from the handle itself, at most HASH_MAX).
/// `cached`: reuse a hash taken under the same stamp less than CACHE_AGE ago.
fn hash_file(c: &crate::api::v1_media::Checked, cached: bool) -> Option<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let st = stamp(c)?;
    if cached {
        let g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((s, h, t)) = g.as_ref().and_then(|m| m.get(&c.key)) {
            if *s == st && t.elapsed() < CACHE_AGE {
                return Some(h.clone());
            }
        }
    }
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    let mut f = (&c.file).take(HASH_MAX + 1);
    let mut n = 0u64;
    loop {
        let k = f.read(&mut buf).ok()?;
        if k == 0 {
            break;
        }
        n += k as u64;
        h.update(&buf[..k]);
    }
    if n != c.size || n > HASH_MAX {
        return None;
    }
    let hex: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let mut g = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() >= CACHE_MAX {
        m.clear();
    }
    m.insert(c.key.clone(), (st, hex.clone(), Instant::now()));
    Some(hex)
}

/// The stage's listed outputs now: each opened with the preview's checks
/// (`pipeline_preview::open_plain`) and hashed from the handle. `cached`: false at decide
/// time (always the bytes on disk), true for the board and the Needs-you scan.
pub fn outputs(ws: &Path, root: Option<&str>, list: &[String], dirs: &Dirs, cached: bool) -> Outputs {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(format!("outputs:{}\n", list.len()));
    let mut hashes = vec![];
    let mut problems = vec![];
    for o in list {
        let (what, hash) = match crate::pipeline_preview::open_plain(ws, root, o, &dirs.0, &dirs.1) {
            None => {
                problems.push(format!("{o}: not a plain file in the workspace (missing, a folder, a link or junction, or a second hard link)"));
                ("refused".to_string(), String::new())
            }
            Some(c) if c.size > HASH_MAX => {
                problems.push(format!("{o}: bigger than {} MB", HASH_MAX / (1024 * 1024)));
                (format!("too-large:{}", c.size), String::new())
            }
            Some(c) => match hash_file(&c, cached) {
                Some(x) => (format!("sha256:{x}"), x),
                None => {
                    problems.push(format!("{o}: can't be read"));
                    ("unreadable".to_string(), String::new())
                }
            },
        };
        hashes.push(hash);
        h.update(o.as_bytes());
        h.update([0]);
        h.update(what.as_bytes());
        h.update(b"\n");
    }
    let problem = (!problems.is_empty()).then(|| problems.join("; "));
    Outputs { fingerprint: h.finalize().iter().map(|b| format!("{b:02x}")).collect(), hashes, problem, evidence_problem: None }
}

/// What a stage's decision binds to (P16): with no choices, its outputs (`outputs`, so
/// earlier approvals stay valid); with choices, the outputs then each choice's file, and
/// the choices themselves (ids and labels, in order). `hashes`: outputs then choice files.
pub fn stage_outputs(ws: &Path, root: Option<&str>, st: &StageState, dirs: &Dirs, cached: bool) -> Outputs {
    use sha2::{Digest, Sha256};
    if st.choices.is_empty() {
        return outputs(ws, root, &st.outputs, dirs, cached);
    }
    let files: Vec<String> = st.outputs.iter().cloned().chain(st.choices.iter().filter_map(|c| c.path.clone())).collect();
    let mut o = outputs(ws, root, &files, dirs, cached);
    let mut h = Sha256::new();
    h.update(format!("choices:{}\n", st.choices.len()));
    for c in &st.choices {
        for part in [c.id.as_str(), c.label.as_str(), c.path.as_deref().unwrap_or("")] {
            h.update(part.as_bytes());
            h.update([0]);
        }
        h.update(b"\n");
    }
    h.update(o.fingerprint.as_bytes());
    o.fingerprint = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    o
}

/// What a review decision on a stage binds to: `stage_outputs`, and for a check stage (P20)
/// also its evidence file, then its `check.result`, so an override binds to the verdict and
/// the evidence the user saw. The evidence goes into the fingerprint only: `hashes` stay the
/// outputs' (and choice files'), one each (takes pair them up). A user gate's fingerprint is
/// `stage_outputs`' own (earlier approvals stay valid).
pub fn review_outputs(ws: &Path, root: Option<&str>, st: &StageState, check: bool, dirs: &Dirs, cached: bool) -> Outputs {
    use sha2::{Digest, Sha256};
    let mut o = stage_outputs(ws, root, st, dirs, cached);
    if !check {
        return o;
    }
    let mut h = Sha256::new();
    h.update(b"check\n");
    h.update(o.fingerprint.as_bytes());
    match st.check.as_ref() {
        None => h.update(b"\nno-check\n"),
        Some(c) => {
            match &c.evidence {
                Some(e) => {
                    let ev = outputs(ws, root, std::slice::from_ref(e), dirs, cached);
                    h.update(b"\nevidence:");
                    h.update(ev.fingerprint.as_bytes());
                    if ev.problem.is_some() {
                        o.evidence_problem = Some(EVIDENCE_PROBLEM);
                    }
                }
                None => h.update(b"\nno-evidence"),
            }
            h.update(format!("\nresult:{}:", c.result.len()));
            h.update(c.result.as_bytes());
            h.update(b"\n");
        }
    }
    o.fingerprint = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    o
}

/// What a check cell says when its listed evidence file can't be shown.
pub const EVIDENCE_PROBLEM: &str = "The evidence file can't be shown (missing, not a plain file in the workspace, too big or unreadable): look at the check yourself before you override.";

/// A check stage passed (P20): ready, and the agent's `check.result` is exactly "pass" (not
/// "PASS", not "pass "). The app runs nothing; anything else waits for the user.
pub fn check_passed(st: &StageState) -> bool {
    ready(st) && st.check.as_ref().is_some_and(|c| c.result == "pass")
}

/// A check's result for the app's own messages: one of `CHECK_RESULTS`, else "no result"
/// (never the agent's text).
pub fn check_word(st: &StageState) -> &'static str {
    st.check.as_ref()
        .and_then(|c| crate::pipeline::CHECK_RESULTS.iter().find(|r| **r == c.result))
        .copied()
        .unwrap_or("no result")
}

/// A decision that approves the stage: Approve, or a pick (P16).
pub(crate) fn approves(d: &Decision) -> bool {
    d.verdict == "approved" || d.verdict == "picked"
}

/// Ready for the user's review: the agent says it's done or waiting for review.
pub fn ready(st: &StageState) -> bool {
    st.status == "review" || st.status == "done"
}

/// The review state of one user-gated cell: "approved" (approved or picked) or "redo" (`dec`
/// is a decision on these very outputs), "awaiting" (ready, no such decision) or "" (nothing to review).
pub fn state(st: Option<&StageState>, dec: Option<&Decision>) -> &'static str {
    match dec {
        Some(d) if approves(d) => "approved",
        Some(d) if d.verdict == "redo" => "redo",
        _ if st.is_some_and(ready) => "awaiting",
        _ => "",
    }
}

/// One cell the board and the Needs-you scan see.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    /// "user" or "check" (P20) for a reviewed stage; "" for a stage that is only blocked.
    pub kind: &'static str,
    pub item: String,
    pub stage: String,
    pub state: &'static str,
    pub fingerprint: String,
    /// Why the outputs can't be approved (a redo still can be asked).
    pub problem: Option<String>,
    /// A check's evidence file that is listed but can't be shown (P20), in the app's own
    /// words; it doesn't block an override.
    pub evidence_problem: Option<&'static str>,
    /// The decision on these very outputs, if any (a stale one is never here).
    pub decision: Option<Decision>,
    /// Needed stages that are user-gated or checks, and not approved (or passed) for this item.
    pub blocked_by: Vec<String>,
}

/// Every cell the user reviews in the pipeline file `file_id` with its state (floors already
/// ratcheted): user-gated stages, and check stages that haven't passed (P20; a passed check
/// has no cell and counts as approved for `blocked_by`). Only for a manifest that loaded
/// with no errors. `recheck`: hash the outputs of approved cells afresh, without the cache
/// (the Needs-you scan); others use the cache.
pub fn cells(ws: &Path, file_id: &str, m: &Manifest, floors: &Floors, decisions: &BTreeMap<String, Decision>, dirs: &Dirs, recheck: bool) -> Vec<Cell> {
    let wss = ws.to_string_lossy();
    let eff: BTreeMap<&str, StageFloor> = m.stages.iter().map(|s| (s.id.as_str(), effective(floors, m, &s.id))).collect();
    let mut out = vec![];
    for it in &m.items {
        let mut approved: BTreeSet<&str> = BTreeSet::new();
        let mut row = vec![];
        for s in &m.stages {
            let kind = match eff[s.id.as_str()].gate.as_str() {
                "user" => "user",
                "check" => "check",
                _ => continue,
            };
            let st = it.stages.get(&s.id);
            // A passed check (P20) is nothing to review and frees the stages that need it.
            if kind == "check" && st.is_some_and(check_passed) {
                approved.insert(s.id.as_str());
                continue;
            }
            let stored = decisions.get(&decision_key(&wss, file_id, &it.id, &s.id));
            let cached = !(recheck && stored.is_some_and(approves));
            let now = st.map(|st| review_outputs(ws, m.root.as_deref(), st, kind == "check", dirs, cached)).unwrap_or_default();
            let dec = stored
                .filter(|d| d.fingerprint == now.fingerprint && (!approves(d) || now.problem.is_none()));
            let state = state(st, dec);
            if state == "approved" {
                approved.insert(s.id.as_str());
            }
            row.push(Cell { kind, item: it.id.clone(), stage: s.id.clone(), state, fingerprint: now.fingerprint, problem: now.problem, evidence_problem: now.evidence_problem, decision: dec.cloned(), blocked_by: vec![] });
        }
        // Every stage of this item (gated or not) that waits on an unapproved user gate or
        // a check that neither passed nor was overridden.
        for s in &m.stages {
            let blocked: Vec<String> = eff[s.id.as_str()].needs.iter()
                .filter(|n| eff.get(n.as_str()).is_none_or(|e| e.gate == "user" || e.gate == "check") && !approved.contains(n.as_str()))
                .cloned().collect();
            if blocked.is_empty() {
                continue;
            }
            match row.iter_mut().find(|c| c.stage == s.id) {
                Some(c) => c.blocked_by = blocked,
                None => row.push(Cell { kind: "", item: it.id.clone(), stage: s.id.clone(), state: "", fingerprint: String::new(), problem: None, evidence_problem: None, decision: None, blocked_by: blocked }),
            }
        }
        out.extend(row);
    }
    out
}

/// What the board shows over the manifest: effective gates and needs per stage (with the
/// user's own setting and the file's gate), and each
/// user-gated cell's review state from the app's data (never from the file).
pub fn board_json(ws: &Path, file_id: &str, m: &Manifest, floors: &Floors, decisions: &BTreeMap<String, Decision>, dirs: &Dirs) -> Value {
    let gates: serde_json::Map<String, Value> = m.stages.iter().map(|s| {
        let e = effective(floors, m, &s.id);
        (s.id.clone(), json!({"gate": e.gate, "needs": e.needs, "user": e.user, "file": file_gate(s.gate.as_deref())}))
    }).collect();
    let cells: serde_json::Map<String, Value> = cells(ws, file_id, m, floors, decisions, dirs, false).into_iter().map(|c| {
        (format!("{}/{}", c.item, c.stage), json!({
            "kind": c.kind, "state": c.state, "fingerprint": c.fingerprint, "problem": c.problem, "evidence_problem": c.evidence_problem, "blocked_by": c.blocked_by,
            "note": c.decision.as_ref().map(|d| d.note.clone()), "at": c.decision.as_ref().map(|d| d.at),
            "pick": c.decision.as_ref().filter(|d| d.verdict == "picked").map(|d| d.pick.clone()),
        }))
    }).collect();
    json!({"gates": gates, "cells": cells})
}

/// Keep the decisions map under its cap (the oldest go first).
pub fn trim(decisions: &mut BTreeMap<String, Decision>) {
    while decisions.len() > MAX_DECISIONS {
        let Some(k) = decisions.iter().min_by(|a, b| a.1.at.total_cmp(&b.1.at)).map(|(k, _)| k.clone()) else { break };
        decisions.remove(&k);
    }
}

#[cfg(test)]
#[path = "pipeline_decide_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pipeline_check_tests.rs"]
mod check_tests;
