//! App-owned pipeline state (docs/content-pipeline-design.md §3, §4; protocol "Decisions are
//! not in the file"): the user's decisions per item/stage and the gate floor per stage. Both
//! live in the app's data (`Store`), never in the manifest an agent can write.
//!
//! - A **decision** (approved / redo + note) is bound to an output fingerprint: the stage's
//!   listed outputs as they were when the user looked. If they change, the decision is void
//!   and the stage waits for review again.
//! - The **gate floor** is the strictest gate the app has seen for a stage id of a pipeline
//!   (kept even if the file is deleted and recreated), plus every `needs` dependency it has
//!   seen. The effective gate is the stricter of the floor and the file; a stage id the app
//!   hasn't seen starts at "user" unless the file says "user" or "check" (never "auto"). Only
//!   the user loosens a floor (in the window; not built yet).
//!
//! Pure functions over the store's maps; the app (app/pipeline_app.rs) owns the locking,
//! the Needs-you entries and the IPC op.

use crate::pipeline::{Manifest, StageState};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// The longest redo note (characters).
pub const MAX_NOTE: usize = 2000;
/// Caps on the app's own maps (oldest decisions go first; a stage without a floor entry
/// still gets the fail-closed default, so a full map never loosens anything).
pub const MAX_DECISIONS: usize = 20_000;
pub const MAX_FLOOR_PIPELINES: usize = 2_000;
pub const MAX_FLOOR_STAGES: usize = 200;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Decision {
    /// approved | redo
    pub verdict: String,
    pub note: String,
    /// `fingerprint()` of the outputs the user decided on.
    pub fingerprint: String,
    pub at: f64,
    /// Where it was made: "window" (the phone's signed intent comes in wave 2).
    pub source: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StageFloor {
    pub gate: String,
    pub needs: Vec<String>,
}

/// The floors of one pipeline, by stage id.
pub type Floors = BTreeMap<String, StageFloor>;

/// A workspace path as a stable key part (case and trailing separators don't matter).
pub fn ws_key(ws: &str) -> String {
    ws.trim_end_matches(['\\', '/']).replace('/', "\\").to_lowercase()
}

pub fn floor_key(ws: &str, pipeline: &str) -> String {
    format!("{}|{pipeline}", ws_key(ws))
}

pub fn decision_key(ws: &str, pipeline: &str, item: &str, stage: &str) -> String {
    format!("{}|{pipeline}|{item}|{stage}", ws_key(ws))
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

/// The floor a stage id the app has never seen starts at: the file's gate if it's "user" or
/// "check", else "user".
fn first_floor(g: Option<&str>) -> &'static str {
    match file_gate(g) {
        "check" => "check",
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

/// Raise the floors with what the file says now. Returns whether anything changed (save).
pub fn ratchet(floors: &mut Floors, m: &Manifest) -> bool {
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
                floors.insert(s.id.clone(), StageFloor { gate: first_floor(s.gate.as_deref()).into(), needs });
                changed = true;
            }
            None => {}
        }
    }
    changed
}

/// A stage's effective gate and needs: the stricter of the floor and the file (a stage with
/// no floor entry: the first-seen default).
pub fn effective(floors: &Floors, m: &Manifest, stage: &str) -> StageFloor {
    let Some(i) = m.stages.iter().position(|s| s.id == stage) else {
        return StageFloor { gate: "user".into(), needs: vec![] };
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
            stricter(&f.gate, file_gate(s.gate.as_deref())).to_string()
        }
        None => first_floor(s.gate.as_deref()).to_string(),
    };
    StageFloor { gate, needs }
}

/// The fingerprint of a stage's listed outputs: each path as listed, and what is there now
/// (regular file or not, size, modified and created times; links aren't followed). Any
/// change to the list or to a file's size or times gives a new fingerprint. A path the
/// pipeline rules refuse counts as "refused" (it never previews anyway).
pub fn fingerprint(ws: &Path, root: Option<&str>, outputs: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let nanos = |t: std::io::Result<std::time::SystemTime>| {
        t.ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos())
    };
    let mut h = Sha256::new();
    h.update(format!("outputs:{}\n", outputs.len()));
    for o in outputs {
        let what = match crate::pipeline::resolve(ws, root, o) {
            Err(_) => "refused".to_string(),
            Ok(p) => match std::fs::symlink_metadata(&p) {
                Err(_) => "missing".to_string(),
                Ok(md) => format!("{}:{}:{}:{}", if md.is_file() { "file" } else { "other" }, md.len(), nanos(md.modified()), nanos(md.created())),
            },
        };
        h.update(o.as_bytes());
        h.update([0]);
        h.update(what.as_bytes());
        h.update(b"\n");
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Ready for the user's review: the agent says it's done or waiting for review.
pub fn ready(st: &StageState) -> bool {
    st.status == "review" || st.status == "done"
}

/// The review state of one cell: "approved" or "redo" (a decision on these very outputs),
/// "awaiting" (user-gated, ready, no valid decision) or "" (nothing to review).
pub fn state(gate: &str, st: Option<&StageState>, dec: Option<&Decision>, fp: &str) -> &'static str {
    if gate != "user" {
        return "";
    }
    match dec.filter(|d| d.fingerprint == fp) {
        Some(d) if d.verdict == "approved" => "approved",
        Some(d) if d.verdict == "redo" => "redo",
        _ if st.is_some_and(ready) => "awaiting",
        _ => "",
    }
}

/// One cell the board and the Needs-you scan see.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub item: String,
    pub stage: String,
    pub state: &'static str,
    pub fingerprint: String,
    pub decision: Option<Decision>,
    /// Needed stages that are user-gated and not approved for this item.
    pub blocked_by: Vec<String>,
}

/// Every user-gated cell of a manifest with its state (floors already ratcheted).
pub fn cells(ws: &Path, m: &Manifest, floors: &Floors, decisions: &BTreeMap<String, Decision>) -> Vec<Cell> {
    let wss = ws.to_string_lossy();
    let eff: BTreeMap<&str, StageFloor> = m.stages.iter().map(|s| (s.id.as_str(), effective(floors, m, &s.id))).collect();
    let mut out = vec![];
    for it in &m.items {
        let mut approved: BTreeSet<&str> = BTreeSet::new();
        let mut row = vec![];
        for s in &m.stages {
            if eff[s.id.as_str()].gate != "user" {
                continue;
            }
            let st = it.stages.get(&s.id);
            let dec = decisions.get(&decision_key(&wss, &m.id, &it.id, &s.id));
            let fp = st.map(|st| fingerprint(ws, m.root.as_deref(), &st.outputs)).unwrap_or_default();
            let state = state("user", st, dec, &fp);
            if state == "approved" {
                approved.insert(s.id.as_str());
            }
            row.push(Cell { item: it.id.clone(), stage: s.id.clone(), state, fingerprint: fp, decision: dec.cloned(), blocked_by: vec![] });
        }
        // Every stage of this item (gated or not) that waits on an unapproved user gate.
        for s in &m.stages {
            let blocked: Vec<String> = eff[s.id.as_str()].needs.iter()
                .filter(|n| eff.get(n.as_str()).is_none_or(|e| e.gate == "user") && !approved.contains(n.as_str()))
                .cloned().collect();
            if blocked.is_empty() {
                continue;
            }
            match row.iter_mut().find(|c| c.stage == s.id) {
                Some(c) => c.blocked_by = blocked,
                None => row.push(Cell { item: it.id.clone(), stage: s.id.clone(), state: "", fingerprint: String::new(), decision: None, blocked_by: blocked }),
            }
        }
        out.extend(row);
    }
    out
}

/// What the board shows over the manifest: effective gates and needs per stage, and each
/// user-gated cell's review state from the app's data (never from the file).
pub fn board_json(ws: &Path, m: &Manifest, floors: &Floors, decisions: &BTreeMap<String, Decision>) -> Value {
    let gates: serde_json::Map<String, Value> = m.stages.iter().map(|s| {
        let e = effective(floors, m, &s.id);
        (s.id.clone(), json!({"gate": e.gate, "needs": e.needs}))
    }).collect();
    let cells: serde_json::Map<String, Value> = cells(ws, m, floors, decisions).into_iter().map(|c| {
        let d = c.decision.filter(|d| d.fingerprint == c.fingerprint);
        (format!("{}/{}", c.item, c.stage), json!({
            "state": c.state, "fingerprint": c.fingerprint, "blocked_by": c.blocked_by,
            "note": d.as_ref().map(|d| d.note.clone()), "at": d.as_ref().map(|d| d.at),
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
