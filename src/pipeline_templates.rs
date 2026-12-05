//! Content pipelines: starter templates (P4, docs/pipeline-wave4-plan.md Slice 4). Pure data:
//! a template is a `pipeline::create` argument built from fixed text and checked ids.
//! Seam only (S0): Slice 4 fills these in.

use serde_json::{json, Value};

/// The templates the window offers: `[{id, title, ...}]`.
pub fn list() -> Value {
    json!([])
}

/// The `pipeline::create` arguments for template `id`, as pipeline `pipeline_id` titled
/// `title`; None for an unknown template.
pub fn args(_id: &str, _pipeline_id: &str, _title: &str) -> Option<Value> {
    None
}
