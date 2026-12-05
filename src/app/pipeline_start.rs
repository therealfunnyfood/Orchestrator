//! Content pipelines: start a pipeline from a starter template (P4, docs/pipeline-wave4-plan.md
//! Slice 4). Window only: the op takes a `WindowSeal`, and is never an HTTP route or an MCP
//! tool. A template only creates: an id that already has a file is refused (`pipeline::create`),
//! never merged into or overwritten.

use super::App;
use serde_json::{json, Value};
use std::sync::Arc;

impl App {
    /// The window's "Start from a template" (IPC op "pipeline_template"): `{}` lists the
    /// templates; `{template, pipeline, title}` creates pipeline `pipeline` in this workspace.
    pub fn pipeline_template(self: &Arc<Self>, _w: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let template = s("template");
        if template.is_empty() {
            return Ok(json!({"templates": crate::pipeline_templates::list()}));
        }
        let ws = self.workspace();
        let (pid, title) = (s("pipeline"), s("title"));
        crate::pipeline::check_id("pipeline id", &pid)?;
        let a = crate::pipeline_templates::args(&template, &pid, title.trim()).ok_or(format!("no template {template:?}"))?;
        let (m, _) = crate::pipeline::create(std::path::Path::new(&ws), &a)?;
        // The gate floor learns the new file (it has no items yet, so nothing is hashed).
        self.pipeline_scan(&ws);
        self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": m.id}));
        Ok(json!({"pipeline": m.id}))
    }
}

#[cfg(test)]
#[path = "pipeline_start_tests.rs"]
mod tests;
