//! Content pipelines: the handoff trail (P23, docs/pipeline-wave4-plan.md Slice 5). Seam only
//! (S0): the scan, `decide_record` and the board's extras call these; Slice 5 fills them in.

use super::pipeline_app::Checked;
use super::App;
use crate::pipeline::Manifest;
use crate::pipeline_decide::Decision;
use serde_json::Value;

impl App {
    /// Note stage changes of pipeline `id` (the scan, after the stall scan).
    pub(super) fn pipeline_trail_observe(&self, _ws: &str, _id: &str, _m: &Manifest) {}

    /// Note the user's decision `d` on `c` (`decide_record`, before the decision is stored).
    pub(super) fn pipeline_trail_decision(&self, _c: &Checked, _d: &Decision) {}

    /// Forget the trails of `ws`'s pipelines not in `good` (the scan, after its loop).
    pub(super) fn pipeline_trail_prune(&self, _ws: &str, _good: &[String]) {}

    /// The board's `extras.trail` for pipeline `id`.
    pub(super) fn pipeline_trail(&self, _ws: &str, _id: &str, _m: &Manifest) -> Value {
        Value::Null
    }
}

#[cfg(test)]
#[path = "pipeline_trail_tests.rs"]
mod tests;
