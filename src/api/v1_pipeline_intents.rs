//! 0.8.0 signed pipeline stage decisions (docs/pipeline-wave5-plan.md, Slice 2b): Approve /
//! Redo (`pipeline_decide`) and Pick (`pipeline_pick`) on a user-gated stage, ids from the
//! path, checked against the cell's `etag`. Until Slice 2b both answer 404 before the
//! signature is checked, so no nonce is used and nothing is decided.

use super::v1::{err, R1};
use super::v1_intents::ICtx;

/// `POST …/pipelines/{pid}/items/{item}/stages/{stage}/decision`.
pub fn decide(_c: &ICtx) -> R1 {
    Err(err(404, "not_found", "no such stage"))
}

/// `POST …/pipelines/{pid}/items/{item}/stages/{stage}/pick`.
pub fn pick(_c: &ICtx) -> R1 {
    Err(err(404, "not_found", "no such stage"))
}
