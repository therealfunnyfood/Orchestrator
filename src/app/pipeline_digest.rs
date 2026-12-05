//! Content pipelines: one line about the workspace's pipelines in the phone digest (P26,
//! docs/pipeline-wave4-plan.md Slice 4). App numbers only, never agent text (no label, title,
//! note or path), and only this workspace's entries and decisions.

use super::pipeline_status::is_stall;
use super::App;
use crate::pipeline_decide as pd;
use crate::store::same_path;

impl App {
    /// The digest's pipeline line for `ws`: open reviews waiting on the user, stages approved
    /// or picked in (`since`, `until`] (`since`: the last digest that went out; `until`: this
    /// one, so a decision is never counted twice), open stall heads-ups. None when all are 0.
    /// `send_digest` appends it to a digest that goes out anyway, never alone.
    pub(super) fn pipeline_digest_line(&self, ws: &str, since: f64, until: f64) -> Option<String> {
        let (wait, approved, stalled) = {
            let st = self.store.lock().unwrap();
            let open = st.needs.iter().filter(|n| n.status == "open");
            let wait = open.clone().filter(|n| n.kind == "pipeline" && same_path(&n.workspace, ws)).count();
            let mine = format!("{}|", pd::ws_key(ws));
            let approved = st.pipeline_decisions.iter()
                .filter(|(k, d)| k.starts_with(&mine) && d.at > since && d.at <= until && pd::approves(d))
                .count();
            (wait, approved, open.filter(|n| is_stall(n, ws)).count())
        };
        let waits = if wait == 1 { "waits on you" } else { "wait on you" };
        let parts: Vec<String> = [(wait, waits), (approved, "approved since the last digest"), (stalled, "stalled")]
            .into_iter().filter(|(n, _)| *n > 0).map(|(n, what)| format!("{n} {what}")).collect();
        (!parts.is_empty()).then(|| format!("Pipelines: {}", parts.join(" · ")))
    }
}
