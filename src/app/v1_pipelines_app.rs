//! 0.8.0: a workspace's pipelines as the phone gets them (docs/pipeline-wave5-plan.md, Slice 1):
//! built field by field from an allowlist (never the manifest serialised then pruned), agent
//! text scrubbed when built, each reviewable cell's files through `pipeline_decide::view_cell`
//! from the outputs `pd::cells` computed. File names are last components only; no PC path,
//! `root`, `output_dir`, problem sentence or decision note is ever in a body.
//!
//! Display only: hashes come from the cache like the window board's. The `etag` here is only
//! what a phone signs; the decision core recomputes it uncached (Slice 2a).

use super::pipeline_app::load_clean;
use super::{App, V1Ws};
use crate::api::v1::{err, Err1};
use crate::pipeline::{self, Manifest, StageState};
use crate::pipeline_decide::{self as pd, Cell};
use serde_json::{json, Map, Value};
use std::path::Path;

fn not_found() -> Err1 {
    App::pipeline_v1_none()
}

impl App {
    /// Every refusal of a board or a file: one answer, so an unknown pipeline, item, stage or
    /// slot, a broken file and a refused path can't be told apart.
    pub(crate) fn pipeline_v1_none() -> Err1 {
        err(404, "not_found", "no such pipeline or file")
    }

    /// `GET …/pipelines`: one row per pipeline file, `rev` its board's rev (`rev` gives it,
    /// as the board's GET would). A file with errors: only its id and how many problems it
    /// has (never their text).
    pub(crate) fn pipeline_v1_list(&self, w: &V1Ws, rev: &dyn Fn(&Value) -> String) -> Value {
        let rows: Vec<Value> = pipeline::list(Path::new(&w.path)).into_iter().map(|(id, p)| match p.manifest.filter(|_| p.errors.is_empty()) {
            None => json!({"id": id, "problems": p.errors.len()}),
            Some(m) => {
                let (board, waiting) = self.v1_board(w, &id, &m);
                json!({"id": id, "title": board["title"], "items": m.items.len(), "waiting": waiting, "problems": 0, "rev": rev(&board)})
            }
        }).collect();
        json!({"pipelines": rows})
    }

    /// The board of pipeline `pid` in `w` (its `{ws}` grant already checked): 404 for a
    /// pipeline that doesn't exist or loads with errors.
    pub(crate) fn pipeline_v1_view(&self, w: &V1Ws, pid: &str) -> Result<Value, Err1> {
        let m = load_clean(&w.path, pid).map_err(|_| not_found())?;
        Ok(self.v1_board(w, pid, &m).0)
    }

    /// The listed path a file slot names (`slot_path`) in the clean pipeline `pid`; None for
    /// anything else. The caller opens it only through `pipeline_preview::open`.
    pub(crate) fn pipeline_v1_slot(&self, w: &V1Ws, pid: &str, item: &str, stage: &str, slot: &str) -> Option<String> {
        let m = load_clean(&w.path, pid).ok()?;
        let st = m.items.iter().find(|i| i.id == item)?.stages.get(stage)?;
        slot_path(st, slot).map(str::to_string)
    }

    /// The board body and how many cells await the user's review.
    fn v1_board(&self, w: &V1Ws, pid: &str, m: &Manifest) -> (Value, usize) {
        let ws = w.path.as_str();
        let floors = self.pipeline_floors(ws, pid, m);
        let dirs = crate::api::v1_media::served_dirs(self);
        let cells = pd::cells(Path::new(ws), pid, m, &floors, &self.pipeline_decisions(ws, pid), &dirs, false);
        let waiting = cells.iter().filter(|c| c.state == "awaiting").count();
        let scrub = |s: &str| self.v1_scrub(s);
        let stages: Vec<Value> = m.stages.iter().map(|s| {
            let e = pd::effective(&floors, m, &s.id);
            json!({"id": s.id, "label": scrub(&s.label), "gate": e.gate, "needs": e.needs})
        }).collect();
        let items: Vec<Value> = m.items.iter().map(|it| {
            let mut row = Map::new();
            for s in &m.stages {
                let st = it.stages.get(&s.id);
                let cell = cells.iter().find(|c| c.item == it.id && c.stage == s.id);
                if st.is_some() || cell.is_some() {
                    row.insert(s.id.clone(), cell_json([pid, &it.id, &s.id], st, cell, &scrub));
                }
            }
            json!({"id": it.id, "title": scrub(&it.title), "cells": row})
        }).collect();
        let board = json!({"id": pid, "title": scrub(&m.title), "stages": stages, "items": items, "extras": self.v1_extras(ws, pid, m)});
        (board, waiting)
    }

    /// The board's extras, rebuilt from an allowlist: per-item progress and ETA (no decision
    /// notes), stalled/archived/finished ids, and the trail with its agent names scrubbed.
    fn v1_extras(&self, ws: &str, pid: &str, m: &Manifest) -> Value {
        let eta = self.pipeline_eta(ws, pid, m);
        let status = self.pipeline_status(ws, pid, m);
        let trail = self.pipeline_trail(ws, pid, m);
        let fields = |v: &Value, keys: &[&str]| -> Value {
            keys.iter().filter_map(|k| v.get(*k).filter(|x| !x.is_object() && !x.is_array()).map(|x| (k.to_string(), x.clone()))).collect::<Map<_, _>>().into()
        };
        let each = |v: &Value, keys: &[&str]| -> Value {
            v.as_object().map(|o| o.iter().map(|(k, x)| (k.clone(), fields(x, keys))).collect::<Map<_, _>>()).unwrap_or_default().into()
        };
        let ids = |k: &str| -> Vec<Value> { status[k].as_array().into_iter().flatten().filter(|x| x.is_string()).cloned().collect() };
        let trail: Map<String, Value> = trail.as_object().into_iter().flatten().map(|(item, evs)| {
            let evs: Vec<Value> = evs.as_array().into_iter().flatten().map(|e| {
                let mut x = fields(e, &["at", "stage", "status", "verdict", "source"]);
                if let Some(a) = e["agent"].as_str() {
                    x["agent"] = json!(self.v1_scrub(a));
                }
                x
            }).collect();
            (item.clone(), json!(evs))
        }).collect();
        json!({
            "eta": {"stages": each(&eta["stages"], &["median", "runs"]), "items": each(&eta["items"], &["done", "total", "eta_lo", "eta_hi", "reviews"])},
            "status": {"stalled": ids("stalled"), "archived": ids("archived"), "finished": ids("finished")},
            "trail": trail,
        })
    }
}

/// One CELL: the stage's status (one of `pipeline::STATUSES`, else ""), and for a reviewable
/// cell its files, choices, check, decision, `approvable`, `view_fp` and `etag` from the
/// outputs `pd::cells` computed (`c.out`). Anything else (an auto stage, one only blocked)
/// shows no files and has no etag.
fn cell_json([pid, item, stage]: [&str; 3], st: Option<&StageState>, c: Option<&Cell>, scrub: &dyn Fn(&str) -> String) -> Value {
    let status = st.and_then(|s| pipeline::STATUSES.iter().find(|x| **x == s.status)).copied().unwrap_or("");
    let blocked_by = c.map(|c| c.blocked_by.clone()).unwrap_or_default();
    let reviewable = c.filter(|c| !c.kind.is_empty());
    let Some(c) = reviewable else {
        return json!({"status": status, "kind": "", "state": "", "files": [], "choices": [], "check": null, "blocked_by": blocked_by,
            "decided": null, "approvable": false, "view_fp": null, "etag": null});
    };
    let empty = StageState::default();
    let v = pd::view_cell(&c.out, st.unwrap_or(&empty), c.kind == "check", scrub);
    let decided = c.decision.as_ref().map(|d| json!({"verdict": d.verdict, "at_ms": pd::at_ms(d.at), "source": d.source,
        "pick": if d.verdict == "picked" { json!(d.pick) } else { Value::Null }}));
    json!({"status": status, "kind": c.kind, "state": c.state, "files": v.files, "choices": v.choices, "check": v.check, "blocked_by": blocked_by,
        "decided": decided, "approvable": v.approvable(), "view_fp": pd::view_fp(&v),
        "etag": pd::cell_etag([pid, item, stage], &v, status, c.kind, c.state, c.decision.as_ref())})
}

/// The path a stage lists under `slot`: `o<n>` output n (canonical decimal, at most three
/// digits), `c<choice id>` that choice's file, `e` the check's evidence. None for any other
/// slot or one that lists no file.
pub(crate) fn slot_path<'a>(st: &'a StageState, slot: &str) -> Option<&'a str> {
    if slot == "e" {
        return st.check.as_ref()?.evidence.as_deref();
    }
    if let Some(n) = slot.strip_prefix('o') {
        let i: usize = n.parse().ok().filter(|i: &usize| n.len() <= 3 && i.to_string() == n)?;
        return st.outputs.get(i).map(String::as_str);
    }
    let id = slot.strip_prefix('c')?;
    pipeline::check_id("choice id", id).ok()?;
    st.choices.iter().find(|c| c.id == id)?.path.as_deref()
}
