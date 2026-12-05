//! 0.8.0: one pipeline's board as the phone gets it (docs/pipeline-wave5-plan.md, Slice 1):
//! built from an allowlist, agent text scrubbed when built, each cell's files through
//! `pipeline_decide::view_cell`. Until Slice 1 there is no board: 404.

use super::{App, V1Ws};
use crate::api::v1::{err, Err1};
use serde_json::Value;

impl App {
    /// The board of pipeline `pid` in `w` (its `{ws}` grant already checked).
    pub(crate) fn pipeline_v1_view(&self, _w: &V1Ws, _pid: &str) -> Result<Value, Err1> {
        Err(err(404, "not_found", "no such pipeline"))
    }
}
