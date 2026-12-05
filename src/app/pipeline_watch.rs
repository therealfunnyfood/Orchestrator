//! Content pipelines: the output-folder watch (P3, docs/pipeline-wave4-plan.md Slice 2).
//! Seam only (S0): the scan calls these; Slice 2 fills them in.

use super::App;
use crate::pipeline::Manifest;

impl App {
    /// Files new in a working, review or redo stage's `output_dir` added to its outputs.
    /// Called by the scan before anything else looks at pipeline `id`; `Some` replaces the
    /// manifest for the rest of that pipeline's scan.
    pub(super) fn pipeline_watch(&self, _ws: &str, _id: &str, _m: &Manifest) -> Option<Manifest> {
        None
    }

    /// Forget the watch state of `ws`'s pipelines not in `good` (the scan, after its loop).
    pub(super) fn pipeline_watch_prune(&self, _ws: &str, _good: &[String]) {}
}

#[cfg(test)]
#[path = "pipeline_watch_tests.rs"]
mod tests;
