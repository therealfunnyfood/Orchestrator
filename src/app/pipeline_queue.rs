//! Content pipelines: the batch review queue (P17, docs/pipeline-wave3-plan.md Slice 1). A stub
//! from the seam commit (S0): Slice 1 builds it.
//!
//! Read-only (`GET /api/pipeline-queue`, the window's workspace only): the window decides what
//! it lists only through its one send site per op (`pipeSend`, `pipePick`) over IPC.

use super::App;
use serde_json::{json, Value};

impl App {
    /// The stages of `ws` waiting for the user's review, oldest first: `{items: [..]}`.
    pub(crate) fn pipeline_queue(&self, _ws: &str) -> Value {
        json!({"items": []})
    }
}

#[cfg(test)]
#[path = "pipeline_queue_tests.rs"]
mod tests;
