//! Content pipelines: stage timings and per-item progress + ETA (docs/pipeline-wave2-plan.md,
//! slice 2). Seam only for now: no timings are recorded and there is no ETA yet.

use super::App;
use crate::pipeline::Manifest;
use serde_json::Value;

impl App {
    /// Called by `pipeline_scan` for every pipeline file with no errors, before its cells are
    /// checked: records stage timings as the app sees them change. Nothing yet.
    pub(super) fn pipeline_observe(&self, _ws: &str, _file_id: &str, _m: &Manifest) {}

    /// Per item progress and ETA for the board's `extras.eta`. Null until timings exist.
    pub(super) fn pipeline_eta(&self, _ws: &str, _file_id: &str, _m: &Manifest) -> Value {
        Value::Null
    }
}
