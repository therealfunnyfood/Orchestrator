//! Content pipelines: one line about the workspace's pipelines in the phone digest (P26,
//! docs/pipeline-wave4-plan.md Slice 4). App numbers only, never agent text (no label, title,
//! note or path), and only this workspace's entries and decisions.

use super::pipeline_status::STALL_REF;
use super::App;
use crate::pipeline_decide as pd;
use crate::store::same_path;

impl App {
    /// The digest's pipeline line for `ws` since `since` (the last digest that went out): open
    /// reviews waiting on the user, stages approved or picked after `since`, open stall
    /// heads-ups. None when all are 0. `send_digest` appends it to a digest that goes out
    /// anyway, never alone.
    pub(super) fn pipeline_digest_line(&self, ws: &str, since: f64) -> Option<String> {
        let (wait, approved, stalled) = {
            let st = self.store.lock().unwrap();
            let open = |kind: &'static str| st.needs.iter().filter(move |n| n.kind == kind && n.status == "open" && same_path(&n.workspace, ws));
            let mine = format!("{}|", pd::ws_key(ws));
            let approved = st.pipeline_decisions.iter()
                .filter(|(k, d)| k.starts_with(&mine) && d.at > since && matches!(d.verdict.as_str(), "approved" | "picked"))
                .count();
            (open("pipeline").count(), approved, open("heads_up").filter(|n| n.ref_id.starts_with(STALL_REF)).count())
        };
        let waits = if wait == 1 { "waits on you" } else { "wait on you" };
        let parts: Vec<String> = [(wait, waits), (approved, "approved since the last digest"), (stalled, "stalled")]
            .into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        (!parts.is_empty()).then(|| format!("Pipelines: {}", parts.join(" · ")))
    }
}
