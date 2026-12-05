//! Content pipelines: the previous take of a stage, kept on a redo for "Compare with previous
//! take" (P12, docs/pipeline-wave3-plan.md Slice 2). A stub from the seam commit (S0): Slice 2
//! builds it.
//!
//! `pipeline_take` runs first on the redo path (before the note is sent) and must stay
//! bounded and best-effort; `pipeline_takes_tidy` runs last, only starting a background thread.

use super::App;
use crate::pipeline::Manifest;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::Value;
use std::sync::Arc;

impl App {
    /// Keep a copy of the stage's image and text outputs before a redo (bounded, best-effort:
    /// any failure keeps no take and the redo goes on unchanged).
    pub(super) fn pipeline_take(&self, _ws: &str, _pid: &str, _item: &str, _stage: &str, _root: Option<&str>, _outputs: &[String]) {}

    /// Evict and prune kept takes on a background thread (a no-op while one still runs);
    /// returns at once.
    pub(super) fn pipeline_takes_tidy(self: &Arc<Self>) {}

    /// `extras.takes`: the cells of pipeline `pid` that have a previous take.
    pub(super) fn pipeline_takes(&self, _ws: &str, _pid: &str, _m: &Manifest) -> Value {
        Value::Null
    }

    /// `GET /api/pipelines/{id}/take?item=&stage=&path=`: one file of a kept take (every
    /// refusal the same 404).
    pub(crate) fn serve_take(&self, _ws: &str, _pid: &str, _item: &str, _stage: &str, _path: &str) -> Response {
        (StatusCode::NOT_FOUND, "no such file").into_response()
    }
}

#[cfg(test)]
#[path = "pipeline_takes_tests.rs"]
mod tests;
