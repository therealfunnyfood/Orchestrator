//! Content pipelines: start a pipeline from a starter template (P4, docs/pipeline-wave4-plan.md
//! Slice 4). Window only: the op takes a `WindowSeal`, and is never an HTTP route or an MCP
//! tool. Seam only (S0): Slice 4 fills it in.

use super::App;
use serde_json::Value;
use std::sync::Arc;

impl App {
    /// The window's "Start from a template" (IPC op "pipeline_template").
    pub fn pipeline_template(self: &Arc<Self>, _w: &crate::WindowSeal, _args: &Value) -> Result<Value, String> {
        Err("not built yet".into())
    }
}

#[cfg(test)]
#[path = "pipeline_start_tests.rs"]
mod tests;
