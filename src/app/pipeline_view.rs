//! Content pipelines: the board's read-only extras beside the app's board state (`v["app"]`):
//! per-item progress and ETA (`pipeline_eta.rs`), who works on what (`pipeline_cast.rs`), the
//! previous takes kept on a redo (`pipeline_takes.rs`) and stalled / archived items
//! (`pipeline_status.rs`) and the handoff trail (`pipeline_trail.rs`).
//! Display only: nothing here decides, approves or loosens a gate.

use super::App;
use crate::pipeline::Manifest;
use serde_json::{json, Value};

impl App {
    /// `/api/pipelines/{id}`'s `extras` for the pipeline file `file_id` (a manifest with no
    /// errors only, like `pipeline_board`).
    pub fn pipeline_extras(&self, ws: &str, file_id: &str, m: &Manifest) -> Value {
        json!({
            "eta": self.pipeline_eta(ws, file_id, m),
            "cast": self.pipeline_cast(ws, file_id, m),
            "takes": self.pipeline_takes(ws, file_id, m),
            "status": self.pipeline_status(ws, file_id, m),
            "trail": self.pipeline_trail(ws, file_id, m),
            "watch": self.pipeline_watch_view(ws, file_id),
        })
    }
}
