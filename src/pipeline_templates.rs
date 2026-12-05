//! Content pipelines: starter templates (P4, docs/pipeline-wave4-plan.md Slice 4). Pure data:
//! a template is a `pipeline::create` argument built from fixed text and checked ids.
//!
//! Every stage is gated by the user, or by a check (`gate: "check"`, which waits for the user
//! unless the agent's check passed); never `auto`. No roles (so no thread is bound), no
//! `root`; each stage writes to `items/{item}/<stage>`.

use serde_json::{json, Value};

/// One stage of a template: id, label, gate, kinds.
type StageDef = (&'static str, &'static str, &'static str, &'static [&'static str]);

/// One template: id, title, stages in order (each needs the one before it).
struct Template {
    id: &'static str,
    title: &'static str,
    stages: &'static [StageDef],
}

const TEMPLATES: [Template; 4] = [
    Template {
        id: "short-video",
        title: "Short video",
        stages: &[
            ("brief", "Brief", "user", &["text"]),
            ("script", "Script", "user", &["text"]),
            ("voice", "Voice", "user", &["audio"]),
            ("visuals", "Visuals", "user", &["image", "video"]),
            ("edit", "Edit", "user", &["video"]),
            ("final", "Final", "user", &["video"]),
        ],
    },
    Template {
        id: "podcast-episode",
        title: "Podcast episode",
        stages: &[
            ("outline", "Outline", "user", &["text"]),
            ("record", "Record", "user", &["audio"]),
            ("edit", "Edit", "user", &["audio"]),
            ("show-notes", "Show notes", "user", &["text"]),
        ],
    },
    Template {
        id: "blog-post",
        title: "Blog post",
        stages: &[
            ("outline", "Outline", "user", &["text"]),
            ("draft", "Draft", "user", &["text"]),
            ("images", "Images", "user", &["image"]),
            ("final", "Final", "user", &["text"]),
        ],
    },
    Template {
        id: "product-listing",
        title: "Product listing",
        stages: &[
            ("design", "Design", "user", &["image"]),
            ("rights-check", "Rights check", "check", &["text", "pdf"]),
            ("listing", "Listing", "user", &["text"]),
        ],
    },
];

fn find(id: &str) -> Option<&'static Template> {
    TEMPLATES.iter().find(|t| t.id == id)
}

/// The templates the window offers: `[{id, title, stages: [label, ...]}]` (fixed text only).
pub fn list() -> Value {
    Value::Array(TEMPLATES.iter().map(|t| json!({
        "id": t.id, "title": t.title, "stages": t.stages.iter().map(|s| s.1).collect::<Vec<_>>(),
    })).collect())
}

/// The `pipeline::create` arguments for template `id`, as pipeline `pipeline_id` titled
/// `title` (both checked by `create`); None for an unknown template.
pub fn args(id: &str, pipeline_id: &str, title: &str) -> Option<Value> {
    let t = find(id)?;
    let stages: Vec<Value> = t.stages.iter().map(|(sid, label, gate, kinds)| json!({
        "id": sid, "label": label, "gate": gate, "kinds": kinds, "output_dir": format!("items/{{item}}/{sid}"),
    })).collect();
    Some(json!({"pipeline": pipeline_id, "title": title, "stages": stages}))
}

/// Every template id (tests walk them all).
#[cfg(test)]
pub fn ids() -> Vec<&'static str> {
    TEMPLATES.iter().map(|t| t.id).collect()
}
