//! Content pipelines: one line about the workspace's pipelines in the phone digest (P26,
//! docs/pipeline-wave4-plan.md Slice 4). App numbers and checked ids only, never agent text.
//! Seam only (S0): Slice 4 fills it in.

use super::App;

impl App {
    /// The digest's pipeline line for `ws` since `since` (the previous digest); None for none.
    /// `send_digest` appends it to a digest that goes out anyway, never alone.
    pub(super) fn pipeline_digest_line(&self, _ws: &str, _since: f64) -> Option<String> {
        None
    }
}
