//! Content pipelines: the cast (each role, its thread and what it works on) and the
//! ready-for-review notice (docs/pipeline-wave2-plan.md, slice 3). Display and notice only:
//! nothing here decides, approves or loosens a gate.

use super::App;
use crate::pipeline::Manifest;
use crate::store::same_path;
use serde_json::{json, Value};

/// How many role colours the board has (`ui/app.css`, `/* pipe: cast */`).
pub const CAST_COLOURS: u64 = 8;

/// A stable colour index for a role id (FNV-1a, so it never changes between runs).
fn colour(id: &str) -> u64 {
    id.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3)) % CAST_COLOURS
}

impl App {
    /// Who works on what, for the board's `extras.cast`: per role `{id, label, thread, state:
    /// idle | working | unknown, item, stage, colour}`. The file names the thread, so it's
    /// named (and its state read) only if it's a thread of `ws`, as for a redo; else null and
    /// "unknown". `item`/`stage`: the first cell in the file's order with status working at a
    /// stage of that role (the manifest's word, display only).
    pub(super) fn pipeline_cast(&self, ws: &str, _file_id: &str, m: &Manifest) -> Value {
        let threads: Vec<(String, String)> = {
            let st = self.store.lock().unwrap();
            m.roles.iter().filter_map(|r| r.thread.as_ref())
                .filter_map(|t| st.get(t).filter(|row| same_path(&row.workspace, ws)).map(|row| (row.name.clone(), row.status.clone())))
                .collect()
        };
        let roles: Vec<Value> = m.roles.iter().map(|r| {
            let thread = r.thread.as_ref().and_then(|t| threads.iter().find(|(n, _)| n == t));
            let state = match thread {
                None => "unknown",
                Some((n, stored)) => match self.status_of(n, stored).as_str() {
                    "running" | "waiting" | "queued" => "working",
                    _ => "idle",
                },
            };
            let at = m.items.iter().find_map(|it| m.stages.iter()
                .filter(|s| s.role.as_deref() == Some(r.id.as_str()))
                .find(|s| it.stages.get(&s.id).is_some_and(|x| x.status == "working"))
                .map(|s| (it.id.clone(), s.id.clone())));
            json!({"id": r.id, "label": r.label, "thread": thread.map(|(n, _)| n), "state": state,
                "item": at.as_ref().map(|a| &a.0), "stage": at.as_ref().map(|a| &a.1), "colour": colour(&r.id)})
        }).collect();
        json!(roles)
    }

    /// Called by `pipeline_scan` with the refs of the review entries it raised in `ws` this
    /// scan (none re-raised): one notice for all of them, through `notify`, so the user's
    /// event choice, digests and busy mode apply.
    pub(super) fn pipeline_notify(&self, ws: &str, added: &[String]) {
        if added.is_empty() {
            return;
        }
        let mut names: Vec<&str> = vec![];
        for p in added.iter().filter_map(|r| r.strip_prefix("pipeline:").and_then(|x| x.split('/').next())) {
            if !names.contains(&p) {
                names.push(p);
            }
        }
        let n = added.len();
        let body = if n == 1 {
            format!("1 item in {} waits for your review", names.join(", "))
        } else {
            format!("{n} items in {} wait for your review", names.join(", "))
        };
        self.notify(ws, "pipeline_review", "Ready for your review", &body);
    }
}

#[cfg(test)]
#[path = "pipeline_cast_tests.rs"]
mod tests;
