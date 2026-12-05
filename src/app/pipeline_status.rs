//! Content pipelines: stalled-stage heads-ups (P25) and archived finished items (P30)
//! (docs/pipeline-wave3-plan.md Slice 4).
//!
//! A stall is judged on the app's own clock only: since the app first saw the cell working
//! (`pipeline_seen`, or its first look at a cell already working), never the manifest's
//! agent-written `started`. Its heads-up carries checked ids and app numbers, never agent
//! text (a stage label), and reaches no agent: no notification, no message.
//!
//! `pipeline_archive` comes only from the window over wry IPC (it needs a `WindowSeal`): never
//! an HTTP route or an MCP tool. Archiving only hides finished items; an archived item that
//! changes (no longer finished) shows on the board again. Needs you is unaffected.

use super::pipeline_eta::{percentile, MIN_RUNS};
use super::App;
use crate::needs::Need;
use crate::pipeline::{self, Manifest};
use crate::pipeline_decide as pd;
use crate::store::{now, same_path};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

/// The ref prefix of a stall heads-up: `pipeline-stall:<pid>/<item>/<stage>`.
pub const STALL_REF: &str = "pipeline-stall:";
/// A cell working for more than this many times its stage's median is stalled.
pub const STALL_TIMES: f64 = 3.0;
/// The most stall heads-ups open at once per workspace.
pub const MAX_STALLS: usize = 20;

fn stall_ref(pid: &str, item: &str, stage: &str) -> String {
    format!("{STALL_REF}{pid}/{item}/{stage}")
}

/// A stall heads-up of `ws` (kind, ref prefix and workspace all checked).
pub(super) fn is_stall(n: &Need, ws: &str) -> bool {
    n.kind == "heads_up" && n.ref_id.starts_with(STALL_REF) && same_path(&n.workspace, ws)
}

/// "25m", "2h", "3d": coarse, so the text changes rarely.
fn dur(secs: f64) -> String {
    let m = (secs / 60.0).floor().max(1.0) as u64;
    match m {
        m if m < 120 => format!("{m}m"),
        m if m < 48 * 60 => format!("{}h", m / 60),
        m => format!("{}d", m / (24 * 60)),
    }
}

/// One stalled cell, from checked ids and the app's numbers.
struct Stall {
    item: String,
    stage: String,
    since: f64,
    secs: f64,
    median: f64,
}

impl App {
    /// Raise or close the stalled-stage heads-ups of pipeline `id` in `ws` (the scan, after
    /// `pipeline_observe`).
    pub(super) fn pipeline_stall_scan(&self, ws: &str, id: &str, m: &Manifest) {
        self.pipeline_stall_scan_at(ws, id, m, now());
    }

    /// `pipeline_stall_scan` at the time `t`. A cell is stalled when it has been working, by
    /// the app's clock, for more than `STALL_TIMES` × its stage's median with at least
    /// `MIN_RUNS` runs. Its heads-up closes when the cell leaves working; one the user
    /// dismissed isn't raised again for the same start.
    fn pipeline_stall_scan_at(&self, ws: &str, id: &str, m: &Manifest, t: f64) {
        let key = pd::floor_key(ws, id);
        let mut working: HashSet<String> = HashSet::new();
        let mut stalled: Vec<Stall> = vec![];
        {
            let mut guard = self.store.lock().unwrap();
            let st = &mut *guard;
            let seen = st.pipeline_seen.get(&key).map(|p| &p.1);
            let old = st.pipeline_first_look.remove(&key).unwrap_or_default();
            let mut first: HashMap<String, f64> = HashMap::new();
            let timing = st.pipeline_timing.get(&key);
            for it in &m.items {
                for s in &m.stages {
                    if it.stages.get(&s.id).is_none_or(|c| c.status != "working") {
                        continue;
                    }
                    working.insert(stall_ref(id, &it.id, &s.id));
                    let k = format!("{}|{}", it.id, s.id);
                    let since = match seen.and_then(|x| x.get(&k)) {
                        Some((p, Some(since))) if p == "working" => *since,
                        // Already working at the app's first look: count from that look.
                        _ => *first.entry(k.clone()).or_insert_with(|| old.get(&k).copied().unwrap_or(t)),
                    };
                    let Some(runs) = timing.and_then(|x| x.get(&s.id)).filter(|r| r.len() >= MIN_RUNS) else { continue };
                    let mut r = runs.clone();
                    r.sort_by(f32::total_cmp);
                    let median = f64::from(percentile(&r, 0.5));
                    let secs = t - since;
                    if median > 0.0 && secs > STALL_TIMES * median {
                        stalled.push(Stall { item: it.id.clone(), stage: s.id.clone(), since, secs, median });
                    }
                }
            }
            if !first.is_empty() {
                st.pipeline_first_look.insert(key.clone(), first);
            }
            // Pipelines the scan no longer sees (pipeline_seen forgets them) are forgotten here too.
            let gone: Vec<String> = st.pipeline_first_look.keys().filter(|k| !st.pipeline_seen.contains_key(*k)).cloned().collect();
            for k in gone {
                st.pipeline_first_look.remove(&k);
            }
        }
        let prefix = format!("{STALL_REF}{id}/");
        let prefix = prefix.as_str();
        let (mine, mut open): (Vec<Need>, usize) = {
            let st = self.store.lock().unwrap();
            let ws_stalls = st.needs.iter().filter(|n| is_stall(n, ws));
            (ws_stalls.clone().filter(|n| n.ref_id.starts_with(prefix)).cloned().collect(), ws_stalls.filter(|n| n.status == "open").count())
        };
        let mut changed = false;
        for n in mine.iter().filter(|n| n.status == "open" && !working.contains(&n.ref_id)) {
            self.close_need(&n.id, "done", "app", "no longer working");
        }
        for s in stalled {
            let r = stall_ref(id, &s.item, &s.stage);
            let at = format!("{id}/{}/{}", s.item, s.stage);
            let tldr = format!("{at} has been working {}; it usually takes {}.", dur(s.secs), dur(s.median));
            let info = json!({"pipeline": id, "item": s.item, "stage": s.stage, "since": s.since});
            if let Some(n) = mine.iter().find(|n| n.ref_id == r && n.status == "open") {
                if n.tldr != tldr || n.pipeline != info {
                    self.need_update(&n.id, |x| {
                        x.tldr = tldr;
                        x.pipeline = info;
                    });
                    changed = true;
                }
                continue;
            }
            if mine.iter().any(|n| n.ref_id == r && n.closed_by == "user" && n.pipeline["since"].as_f64() == Some(s.since)) {
                continue;
            }
            if open >= MAX_STALLS {
                continue;
            }
            open += 1;
            self.need_add(Need {
                workspace: ws.into(), kind: "heads_up".into(), title: format!("{at} seems stalled"), tldr,
                why: "The app saw this stage working for more than 3 times its usual time. Check on whoever works on it. This closes by itself when the stage moves on.".into(),
                priority: "today".into(), source: "app".into(), ref_id: r, pipeline: info,
                ..Default::default()
            });
        }
        if changed {
            self.needs_changed(ws);
        }
    }

    /// Close the heads-ups of `ws`'s pipelines not in `good` (the scan, after its loop).
    pub(super) fn pipeline_stall_prune(&self, ws: &str, good: &[String]) {
        let stale: Vec<String> = self.store.lock().unwrap().needs.iter()
            .filter(|n| is_stall(n, ws) && n.status == "open" && !good.iter().any(|g| n.pipeline["pipeline"].as_str() == Some(g)))
            .map(|n| n.id.clone()).collect();
        for id in stale {
            self.close_need(&id, "done", "app", "its pipeline file is gone or has problems");
        }
    }

    /// The items of pipeline `id` that are finished: every stage done or skipped in the
    /// file, and every done stage the user reviews approved (or picked) by the app's
    /// decisions, every done check stage passed or overridden (P20). A skipped stage only
    /// counts as skipped, never as approved. `recheck`:
    /// rehash approved outputs without the cache.
    fn pipeline_finished(&self, ws: &str, id: &str, m: &Manifest, recheck: bool) -> Vec<String> {
        let floors = self.pipeline_floors(ws, id, m);
        let dirs = crate::api::v1_media::served_dirs(self);
        let approved: HashSet<(String, String)> = pd::cells(Path::new(ws), id, m, &floors, &self.pipeline_decisions(ws, id), &dirs, recheck)
            .into_iter().filter(|c| c.state == "approved").map(|c| (c.item, c.stage)).collect();
        let gate: HashMap<&str, String> = m.stages.iter().map(|s| (s.id.as_str(), pd::effective(&floors, m, &s.id).gate)).collect();
        m.items.iter().filter(|it| m.stages.iter().all(|s| match it.stages.get(&s.id) {
            Some(c) if c.status == "skipped" => true,
            Some(c) if c.status == "done" => match gate[s.id.as_str()].as_str() {
                "user" => approved.contains(&(it.id.clone(), s.id.clone())),
                "check" => pd::check_passed(c) || approved.contains(&(it.id.clone(), s.id.clone())),
                _ => true,
            },
            _ => false,
        })).map(|it| it.id.clone()).collect()
    }

    /// `extras.status`: `{stalled: ["item/stage"], archived: [ids archived and still
    /// finished], finished: [ids]}` of pipeline `id`.
    pub(super) fn pipeline_status(&self, ws: &str, id: &str, m: &Manifest) -> Value {
        let finished = self.pipeline_finished(ws, id, m, false);
        let st = self.store.lock().unwrap();
        let stalled: Vec<String> = st.needs.iter()
            .filter(|n| is_stall(n, ws) && n.status == "open" && n.pipeline["pipeline"].as_str() == Some(id))
            .map(|n| format!("{}/{}", n.pipeline["item"].as_str().unwrap_or(""), n.pipeline["stage"].as_str().unwrap_or(""))).collect();
        let archived: Vec<&String> = st.pipeline_archived.get(&pd::floor_key(ws, id))
            .map(|a| a.iter().filter(|i| finished.contains(i)).collect()).unwrap_or_default();
        json!({"stalled": stalled, "archived": archived, "finished": finished})
    }

    /// The window's Archive / Unarchive of finished items (IPC op "pipeline_archive"):
    /// `{pipeline, items: [ids], archived: bool}`. Archiving refuses any item not finished;
    /// unarchiving is always allowed. Ids are checked and must be in the clean manifest.
    pub fn pipeline_archive(self: &Arc<Self>, _w: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let ws = self.workspace();
        let pid = args.get("pipeline").and_then(Value::as_str).unwrap_or("");
        pipeline::check_id("pipeline id", pid)?;
        let archived = args.get("archived").and_then(Value::as_bool).ok_or("archived must be true or false")?;
        let items: Vec<&str> = args.get("items").and_then(Value::as_array).ok_or("items must be a list of item ids")?
            .iter().map(|v| v.as_str().ok_or("items must be a list of item ids")).collect::<Result<_, _>>()?;
        if items.is_empty() || items.len() > pipeline::MAX_ITEMS {
            return Err(format!("give 1 to {} item ids", pipeline::MAX_ITEMS));
        }
        for i in &items {
            pipeline::check_id("item id", i)?;
        }
        let p = pipeline::load(Path::new(&ws), pid)?;
        let m = p.manifest.filter(|_| p.errors.is_empty()).ok_or(format!("pipeline {pid} has problems in its file; fix them first"))?;
        if let Some(i) = items.iter().find(|i| !m.items.iter().any(|it| it.id == **i)) {
            return Err(format!("no item {i} in {pid}"));
        }
        if archived {
            let finished = self.pipeline_finished(&ws, pid, &m, true);
            if let Some(i) = items.iter().find(|i| !finished.iter().any(|f| f == *i)) {
                return Err(format!("{i} isn't finished: only items with every stage done or skipped (and approved where you review it) can be archived"));
            }
        }
        let key = pd::floor_key(&ws, pid);
        let mut st = self.store.lock().unwrap();
        if archived && !st.pipeline_archived.contains_key(&key) && st.pipeline_archived.len() >= pd::MAX_FLOOR_PIPELINES {
            return Err("the app keeps no more archived pipelines (its list is full)".into());
        }
        let set = st.pipeline_archived.entry(key.clone()).or_default();
        // Items no longer in the file are dropped, and only the file's items are added: at
        // most MAX_ITEMS (a clean manifest has no more).
        set.retain(|x| m.items.iter().any(|it| it.id == *x));
        for i in &items {
            if archived {
                set.insert(i.to_string());
            } else {
                set.remove(*i);
            }
        }
        let out: BTreeSet<String> = set.clone();
        if out.is_empty() {
            st.pipeline_archived.remove(&key);
        }
        st.save();
        Ok(json!({"pipeline": pid, "archived": out}))
    }
}

#[cfg(test)]
#[path = "pipeline_status_tests.rs"]
mod tests;
