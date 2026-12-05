//! Content pipelines: stalled-stage heads-ups (P25) and archived finished items (P30)
//! (docs/pipeline-wave3-plan.md Slice 4). A stub from the seam commit (S0): Slice 4 builds it.
//!
//! `pipeline_archive` comes only from the window over wry IPC (it needs a `WindowSeal`): never
//! an HTTP route or an MCP tool.

use super::App;
use crate::pipeline::Manifest;
use serde_json::Value;
use std::sync::Arc;

impl App {
    /// Raise or close the stalled-stage heads-ups of pipeline `id` in `ws` (the scan, after
    /// `pipeline_observe`).
    pub(super) fn pipeline_stall_scan(&self, _ws: &str, _id: &str, _m: &Manifest) {}

    /// Close the heads-ups of `ws`'s pipelines not in `good` (the scan, after its loop).
    pub(super) fn pipeline_stall_prune(&self, _ws: &str, _good: &[String]) {}

    /// `extras.status`: `{stalled, archived, finished}` of pipeline `id`.
    pub(super) fn pipeline_status(&self, _ws: &str, _id: &str, _m: &Manifest) -> Value {
        Value::Null
    }

    /// The window's Archive / Unarchive of finished items (IPC op "pipeline_archive"):
    /// `{pipeline, items: [ids], archived: bool}`.
    pub fn pipeline_archive(self: &Arc<Self>, _w: &crate::WindowSeal, _args: &Value) -> Result<Value, String> {
        Err("not built yet".into())
    }
}

#[cfg(test)]
#[path = "pipeline_status_tests.rs"]
mod tests;
