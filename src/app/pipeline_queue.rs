//! Content pipelines: the batch review queue (P17, docs/pipeline-wave3-plan.md Slice 1).
//!
//! Read-only (`GET /api/pipeline-queue`, the window's workspace only): the window decides what
//! it lists only through its one send site per op (`pipeSend`, `pipePick`) over IPC, with the
//! same seal, fingerprint check and STALE refusal as the board.

use super::App;
use crate::pipeline;
use crate::pipeline_decide as pd;
use crate::store::same_path;
use serde_json::{json, Value};
use std::path::Path;

impl App {
    /// The stages of `ws` waiting for the user's review, oldest first: `{items: [..]}`, each
    /// `{pipeline, item, stage, fingerprint, problem, outputs, choices: [{id, label, path}],
    /// waiting_since}`. Only clean pipeline files, only cells the board shows as awaiting (the
    /// effective gate is the user's); `waiting_since` is the open Needs-you entry's created
    /// time (null until the scan raised one). Labels and paths are agent text.
    pub(crate) fn pipeline_queue(&self, ws: &str) -> Value {
        let dirs = crate::api::v1_media::served_dirs(self);
        let mut items: Vec<Value> = vec![];
        for (id, p) in pipeline::list(Path::new(ws)) {
            let Some(m) = p.manifest.filter(|_| p.errors.is_empty()) else { continue };
            let floors = self.pipeline_floors(ws, &id, &m);
            for c in pd::cells(Path::new(ws), &id, &m, &floors, &self.pipeline_decisions(ws, &id), &dirs, false) {
                if c.state != "awaiting" {
                    continue;
                }
                let Some(st) = m.items.iter().find(|x| x.id == c.item).and_then(|x| x.stages.get(&c.stage)) else { continue };
                let choices: Vec<Value> = st.choices.iter().map(|x| json!({"id": x.id, "label": x.label, "path": x.path})).collect();
                items.push(json!({"pipeline": id, "item": c.item, "stage": c.stage, "fingerprint": c.fingerprint,
                    "problem": c.problem, "outputs": st.outputs, "choices": choices, "waiting_since": Value::Null}));
            }
        }
        {
            let st = self.store.lock().unwrap();
            for v in items.iter_mut() {
                let r = pd::review_ref(v["pipeline"].as_str().unwrap_or(""), v["item"].as_str().unwrap_or(""), v["stage"].as_str().unwrap_or(""));
                if let Some(n) = st.needs.iter().find(|n| n.kind == "pipeline" && n.status == "open" && n.ref_id == r && same_path(&n.workspace, ws)) {
                    v["waiting_since"] = json!(n.created_at);
                }
            }
        }
        // Oldest first; not yet raised (null) last.
        items.sort_by(|a, b| {
            let t = |v: &Value| v["waiting_since"].as_f64().unwrap_or(f64::INFINITY);
            t(a).total_cmp(&t(b))
        });
        json!({"items": items})
    }
}

#[cfg(test)]
#[path = "pipeline_queue_tests.rs"]
mod tests;
