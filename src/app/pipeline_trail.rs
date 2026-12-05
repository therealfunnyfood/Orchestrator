//! Content pipelines: the handoff trail (P23, docs/pipeline-wave4-plan.md Slice 5).
//!
//! The app's own record of who handed what to whom, not the manifest's (it has no history).
//! Each scan compares a cell's status with the one the app saw at its last scan; a change
//! appends `{at (app clock), stage, status, agent?}`; a cell missing at the last scan of an
//! item seen then was "todo". The first look at an item records
//! nothing (the seen statuses live in memory only, so a restart can't invent a change). The
//! user's decisions append `{at, stage, verdict, source}`. Only checked ids and the app's own
//! words are kept: an `agent` that isn't a checked id is dropped, and no notes, labels or
//! paths are stored.
//!
//! One file per pipeline, `<app data>/pipeline-trail/<sha256(floor_key)[..32]>.json`, shaped
//! `{item: [events]}`: at most `MAX_PER_ITEM` events per item and `MAX_BYTES` per file (the
//! oldest events go first), items no longer in the manifest dropped. Written at most once per
//! pipeline per scan, and only when it changed.

use super::pipeline_app::Checked;
use super::App;
use crate::pipeline::{self, Manifest};
use crate::pipeline_decide::{self as pd, Decision};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;

/// The most events kept per item.
pub const MAX_PER_ITEM: usize = 30;
/// The most bytes a trail file holds.
pub const MAX_BYTES: usize = 256 * 1024;
/// The trail folder in the app's data dir.
const DIR: &str = "pipeline-trail";

/// One handoff: a status change (`status`, `agent`) or a decision (`verdict`, `source`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
struct Event {
    at: f64,
    stage: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verdict: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    source: Option<String>,
}

type Trail = BTreeMap<String, Vec<Event>>;

/// Trail files are read, changed and written whole: one at a time (the scan and a decision).
static FILES: Mutex<()> = Mutex::new(());

#[cfg(test)]
thread_local! {
    /// Trail files written (tests: one write per changed scan).
    pub(super) static WRITES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Trail files read.
    pub(super) static READS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Trail files the prune tried to remove.
    pub(super) static REMOVES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The file name of the trail of `floor_key`: 32 hex characters of its SHA-256.
fn file_name(floor_key: &str) -> String {
    let h = format!("{:x}", Sha256::digest(floor_key.as_bytes()));
    format!("{}.json", &h[..32])
}

/// Keep the newest `MAX_PER_ITEM` events per item, then drop the oldest events until the
/// file fits in `MAX_BYTES`, and items left with none.
fn cap(t: &mut Trail) {
    for ev in t.values_mut() {
        if ev.len() > MAX_PER_ITEM {
            ev.drain(..ev.len() - MAX_PER_ITEM);
        }
    }
    // An upper bound of the file's size: `{` `}`, per item `"id":[` `],`, per event its JSON and `,`.
    let size = |e: &Event| serde_json::to_string(e).map_or(0, |s| s.len()) + 1;
    let mut total = 2 + t.iter().map(|(k, ev)| k.len() + 6 + ev.iter().map(size).sum::<usize>()).sum::<usize>();
    if total > MAX_BYTES {
        let mut all: Vec<(f64, String, usize)> = t.iter()
            .flat_map(|(k, ev)| ev.iter().enumerate().map(move |(i, e)| (e.at, k.clone(), i))).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut drop: HashMap<String, usize> = HashMap::new();
        for (_, k, i) in all {
            if total <= MAX_BYTES {
                break;
            }
            total -= size(&t[&k][i]);
            *drop.entry(k).or_default() += 1;
        }
        for (k, n) in drop {
            // An item's events are in the order they were appended: its oldest come first.
            if let Some(ev) = t.get_mut(&k) {
                ev.sort_by(|a, b| a.at.total_cmp(&b.at));
                ev.drain(..n.min(ev.len()));
            }
        }
    }
    t.retain(|_, ev| !ev.is_empty());
}

impl App {
    /// The trail file of the pipeline `floor_key`.
    fn trail_file(&self, floor_key: &str) -> PathBuf {
        self.paths.data_dir.join(DIR).join(file_name(floor_key))
    }

    fn trail_path(&self, ws: &str, id: &str) -> PathBuf {
        self.trail_file(&pd::floor_key(ws, id))
    }

    /// The saved trail of pipeline `id` (empty if none or unreadable), checked item ids only.
    fn trail_load(&self, ws: &str, id: &str) -> Trail {
        #[cfg(test)]
        READS.with(|n| n.set(n.get() + 1));
        let mut t: Trail = std::fs::read(self.trail_path(ws, id)).ok()
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        t.retain(|k, _| pipeline::check_id("item id", k).is_ok());
        t
    }

    /// Change the trail of pipeline `id` with `f` (under `FILES`), capped, and write it when
    /// it changed. Only pipelines with a gate floor get a trail (none once the floors are
    /// full): floors are never forgotten, so the prune finds every trail file from them.
    fn trail_edit(&self, ws: &str, id: &str, f: impl FnOnce(&mut Trail)) {
        let _g = FILES.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut st = self.store.lock().unwrap();
            let key = pd::floor_key(ws, id);
            if !st.pipeline_floors.contains_key(&key) {
                return;
            }
            // It may get a file again: the prune looks at it again.
            st.pipeline_trail_pruned.remove(&key);
        }
        let old = self.trail_load(ws, id);
        let mut t = old.clone();
        f(&mut t);
        cap(&mut t);
        if t == old {
            return;
        }
        let path = self.trail_path(ws, id);
        let res = if t.is_empty() {
            std::fs::remove_file(&path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })
        } else {
            let bytes = serde_json::to_vec(&t).unwrap_or_default();
            std::fs::create_dir_all(self.paths.data_dir.join(DIR)).and_then(|_| crate::durable::write_atomic(&path, &bytes))
        };
        if let Err(e) = res {
            eprintln!("pipeline trail {id}: {e}");
        }
        #[cfg(test)]
        WRITES.with(|n| n.set(n.get() + 1));
    }

    /// Note stage changes of pipeline `id` (the scan, after the stall scan).
    pub(super) fn pipeline_trail_observe(&self, ws: &str, id: &str, m: &Manifest) {
        self.pipeline_trail_observe_at(ws, id, m, crate::store::now());
    }

    /// `pipeline_trail_observe` at the time `t`: each cell whose status differs from the one
    /// seen at the last scan appends an event; a cell seen for the first time appends none.
    fn pipeline_trail_observe_at(&self, ws: &str, id: &str, m: &Manifest, t: f64) {
        let key = pd::floor_key(ws, id);
        let mut events: Vec<(String, Event)> = vec![];
        // An item seen at the last scan and no longer in the file: its events go.
        let dropped = {
            let mut st = self.store.lock().unwrap();
            let old = st.pipeline_trail_seen.remove(&key).unwrap_or_default();
            let mut seen = HashMap::new();
            let todo = pipeline::todo();
            for it in &m.items {
                // Item markers are keyed `<item>|` with an empty stage part (real stage ids are
                // never empty, so they can't collide). Once an item is seen, a stage it had no
                // cell for counts as "todo", so the first status an update gives it is a change.
                let mark = format!("{}|", it.id);
                let known = old.contains_key(&mark);
                for s in &m.stages {
                    let Some(cell) = it.stages.get(&s.id) else { continue };
                    let k = format!("{}|{}", it.id, s.id);
                    let prev = old.get(&k).or(if known { Some(&todo) } else { None });
                    if prev.is_some_and(|p| *p != cell.status) {
                        let agent = cell.agent.clone().filter(|a| pipeline::check_id("agent", a).is_ok());
                        events.push((it.id.clone(), Event { at: t, stage: s.id.clone(), status: Some(cell.status.clone()), agent, verdict: None, source: None }));
                    }
                    seen.insert(k, cell.status.clone());
                }
                seen.insert(mark, String::new());
            }
            let dropped = old.keys().any(|k| !seen.contains_key(k) && k.split_once('|').is_some_and(|(i, _)| !m.items.iter().any(|it| it.id == i)));
            st.pipeline_trail_seen.insert(key, seen);
            // Pipelines the scan no longer sees (pipeline_seen forgets them) are forgotten here too.
            let st = &mut *st;
            st.pipeline_trail_seen.retain(|k, _| st.pipeline_seen.contains_key(k));
            dropped
        };
        // Nothing to add or drop: the file isn't read.
        if events.is_empty() && !dropped {
            return;
        }
        self.trail_edit(ws, id, |tr| {
            tr.retain(|k, _| m.items.iter().any(|it| it.id == *k));
            for (item, e) in events {
                tr.entry(item).or_default().push(e);
            }
        });
    }

    /// Note the user's decision `d` on `c` (`decide_record`, before the decision is stored).
    pub(super) fn pipeline_trail_decision(&self, c: &Checked, d: &Decision) {
        let e = Event { at: d.at, stage: c.stage.clone(), status: None, agent: None, verdict: Some(d.verdict.clone()), source: Some(d.source.clone()) };
        self.trail_edit(&c.ws, &c.pid, |tr| tr.entry(c.item.clone()).or_default().push(e));
    }

    /// Forget the trails of `ws`'s pipelines not in `good` (the scan, after its loop): the
    /// files whose names it rebuilds from this workspace's floor keys (every trail has one,
    /// see `trail_edit`), inside the trail folder only, each once until it's written again.
    pub(super) fn pipeline_trail_prune(&self, ws: &str, good: &[String]) {
        let prefix = format!("{}|", pd::ws_key(ws));
        // The floor keys (`ws_key|id`) of this workspace's pipelines that are gone.
        let gone = |k: &String| k.strip_prefix(&prefix).is_some_and(|id| !good.iter().any(|g| g == id));
        let stale: Vec<String> = {
            let mut st = self.store.lock().unwrap();
            let st = &mut *st;
            st.pipeline_trail_seen.retain(|k, _| !gone(k));
            let keys: Vec<String> = st.pipeline_floors.keys().filter(|k| gone(k) && !st.pipeline_trail_pruned.contains(*k)).cloned().collect();
            st.pipeline_trail_pruned.extend(keys.iter().cloned());
            keys
        };
        let _g = FILES.lock().unwrap_or_else(|e| e.into_inner());
        for key in stale {
            let _ = std::fs::remove_file(self.trail_file(&key));
            #[cfg(test)]
            REMOVES.with(|n| n.set(n.get() + 1));
        }
    }

    /// The board's `extras.trail` for pipeline `id`: `{item: [events]}`, items of `m` only.
    pub(super) fn pipeline_trail(&self, ws: &str, id: &str, m: &Manifest) -> Value {
        let mut t = self.trail_load(ws, id);
        t.retain(|k, _| m.items.iter().any(|it| it.id == *k));
        serde_json::to_value(t).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
#[path = "pipeline_trail_tests.rs"]
mod tests;
