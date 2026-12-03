//! Content pipelines: the cast (each role, its thread and what it works on) and the
//! ready-for-review notice (docs/pipeline-wave2-plan.md, slice 3). Seam only for now.

use super::App;
use crate::pipeline::Manifest;
use serde_json::Value;

impl App {
    /// Who works on what, for the board's `extras.cast`. Null for now.
    pub(super) fn pipeline_cast(&self, _ws: &str, _file_id: &str, _m: &Manifest) -> Value {
        Value::Null
    }

    /// Called by `pipeline_scan` with the refs of the review entries it raised in `ws` this
    /// scan (none re-raised). No notice yet.
    pub(super) fn pipeline_notify(&self, _ws: &str, _added: &[String]) {}
}

/// How many role colours the board has (`ui/app.css`, `/* pipe: cast */`).
pub const CAST_COLOURS: u64 = 8;

#[cfg(test)]
#[path = "pipeline_cast_tests.rs"]
mod tests;
