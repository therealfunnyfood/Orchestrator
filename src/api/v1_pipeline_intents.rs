//! 0.8.0 signed pipeline stage decisions (docs/pipeline-wave5-plan.md, Slice 2b): Approve /
//! Redo (`pipeline_decide`) and Pick (`pipeline_pick`) on a user-gated stage, ids from the
//! path, checked against the cell's `etag`.
//!
//! The order is §1.6's: `decide` on `{ws}` and the decisions switch, turned on under 0.8.0
//! or later (`decisions_reenable`), `chat` too for a Redo (all before the signature); the
//! signature over the string rebuilt from the path ids and the body's fields; then the
//! decision core (`App::pipeline_decide_by` / `pipeline_pick_by`), which checks the etag,
//! the stage and the choice inside the stage's lock and only then uses the nonce. These run
//! on a blocking thread (`v1_intents::handle`): they hash the stage's files.

use super::intents;
use super::routes::Scope;
use super::v1::{err, need_in, ok, Err1, R1};
use super::v1_intents::ICtx;
use crate::app::V1Ws;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DecideBody {
    verdict: String,
    etag: String,
    /// Signed exactly as sent (absent: ""); trimmed only for use, after the signature.
    #[serde(default)]
    note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PickBody {
    choice: String,
    etag: String,
}

/// `decide` on `{ws}`, the decisions switch, and the switch turned on under 0.8.0 or
/// later: one on from before doesn't cover pipeline stages until the window turns it on
/// again.
fn gate(c: &ICtx) -> Result<V1Ws, Err1> {
    let w = c.ws(Scope::Decide, true)?;
    if !c.app.phone_decide_pipelines_on(&w.path) {
        return Err(err(403, "decisions_reenable", format!("phone decisions in \"{}\" were turned on before pipeline stages could be decided from a phone: turn them off and on again in the Orchestrator window to include them", w.name)));
    }
    Ok(w)
}

/// The stage's ids, from the route's path (the body carries none).
fn ids<'a>(c: &'a ICtx) -> [&'a str; 3] {
    [c.p("pid"), c.p("item"), c.p("stage")]
}

/// `POST …/pipelines/{pid}/items/{item}/stages/{stage}/decision`.
pub fn decide(c: &ICtx) -> R1 {
    #[cfg(test)]
    hooks::ran(c.p("ws"));
    let w = gate(c)?;
    let b: DecideBody = c.body_as()?;
    // A redo's note reaches the role's thread as the user's words: chat too.
    if b.verdict == "redo" {
        need_in(c.client, &w, Scope::Chat)?;
    }
    let [pid, item, stage] = ids(c);
    let g = c.verify(Some(&w.id), intents::pipeline_decide_parts(pid, item, stage, &b.verdict, &b.etag, &b.note))?;
    ok(c.app.pipeline_decide_by(&w, [pid, item, stage], &b.verdict, &b.note, &b.etag, || c.consume(&g))?)
}

/// `POST …/pipelines/{pid}/items/{item}/stages/{stage}/pick`.
pub fn pick(c: &ICtx) -> R1 {
    #[cfg(test)]
    hooks::ran(c.p("ws"));
    let w = gate(c)?;
    let b: PickBody = c.body_as()?;
    let [pid, item, stage] = ids(c);
    let g = c.verify(Some(&w.id), intents::pipeline_pick_parts(pid, item, stage, &b.choice, &b.etag))?;
    ok(c.app.pipeline_pick_by(&w, [pid, item, stage], &b.choice, &b.etag, || c.consume(&g))?)
}

/// Test hook (v1_pipeline_intent_tests.rs): the thread each route last ran on, keyed by
/// the `{ws}` it was sent for, so parallel tests don't meet.
#[cfg(test)]
pub(super) mod hooks {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::thread::ThreadId;

    static RAN: Mutex<Option<HashMap<String, ThreadId>>> = Mutex::new(None);

    pub fn ran(ws: &str) {
        RAN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(ws.to_string(), std::thread::current().id());
    }

    pub fn ran_on(ws: &str) -> Option<ThreadId> {
        RAN.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(ws).copied())
    }
}
