//! Content pipelines, the app's side (docs/content-pipeline-design.md P13, §3, §4): the gate
//! floor, the review state the board shows, one Needs-you entry per stage waiting for the
//! user, and the user's Approve / Redo.
//!
//! Approve and Redo come only from the window over wry IPC (op "pipeline_decide", which needs
//! a `WindowSeal` only main.rs's window_entry can build): never over HTTP with the shared
//! token, never from an MCP tool. The phone's signed intent comes in wave 2.
//!
//! Everything is keyed by the pipeline's file id; a manifest that loads with errors (an `id`
//! that isn't its file name among them) gets no board state, no review entries and no
//! decisions. Hashing outputs can take a while: callers run these off the async workers.

use super::{orch_key, App};
use crate::needs::Need;
use crate::pipeline::{self, Manifest};
use crate::pipeline_decide::{self as pd, Decision, Floors};
use crate::store::{now, same_path};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

/// The refusal when the outputs changed since the board showed them.
pub const STALE: &str = "outputs changed, review again";

impl App {
    /// Raise the gate floors of the pipeline file `file_id` with what it says now (saved on
    /// change) and return them.
    pub fn pipeline_floors(&self, ws: &str, file_id: &str, m: &Manifest) -> Floors {
        let mut st = self.store.lock().unwrap();
        let key = pd::floor_key(ws, file_id);
        // A file the app hasn't seen, in a workspace with floors (a renamed or recreated
        // file, say): every stage starts at "user" (fail closed).
        let prefix = format!("{}|", pd::ws_key(ws));
        let ws_known = st.pipeline_floors.keys().any(|k| k.starts_with(&prefix));
        if !st.pipeline_floors.contains_key(&key) && st.pipeline_floors.len() >= pd::MAX_FLOOR_PIPELINES {
            // Full: nothing is kept, and every stage is the user's.
            let mut f = Floors::new();
            pd::ratchet(&mut f, m, true);
            return f;
        }
        let f = st.pipeline_floors.entry(key).or_default();
        let changed = pd::ratchet(f, m, ws_known);
        let out = f.clone();
        if changed {
            st.save();
        }
        out
    }

    /// The decisions of one pipeline file.
    pub(super) fn pipeline_decisions(&self, ws: &str, file_id: &str) -> BTreeMap<String, Decision> {
        let prefix = format!("{}|", pd::floor_key(ws, file_id));
        let st = self.store.lock().unwrap();
        st.pipeline_decisions.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)).map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// What the board shows over the pipeline file `file_id` (effective gates, each gated
    /// cell's review state): the app's data, never the file's. Null for a file with errors.
    pub fn pipeline_board(&self, ws: &str, file_id: &str, p: &pipeline::Parsed) -> Value {
        let Some(m) = p.manifest.as_ref().filter(|_| p.errors.is_empty()) else { return Value::Null };
        let floors = self.pipeline_floors(ws, file_id, m);
        let dirs = crate::api::v1_media::served_dirs(self);
        pd::board_json(Path::new(ws), file_id, m, &floors, &self.pipeline_decisions(ws, file_id), &dirs)
    }

    /// `pipeline_scan` for every open workspace (the 30 s tick, on a blocking thread).
    pub fn pipeline_scan_all(&self) {
        let mut wss: Vec<String> = self.store.lock().unwrap().open_workspaces.clone();
        wss.dedup_by(|a, b| same_path(a, b));
        for ws in wss {
            self.pipeline_scan(&ws);
        }
    }

    /// One open Needs-you entry per item/stage waiting for the user's review; entries whose
    /// stage no longer waits are closed. One the user closed (dismissed) isn't raised again
    /// until the outputs change; one the app closed is raised again when the stage waits.
    /// An open entry whose pipeline file is gone, renamed or broken stays open (only the
    /// user closes it), saying so. Approved cells are rehashed without the cache here.
    pub fn pipeline_scan(&self, ws: &str) {
        let dirs = crate::api::v1_media::served_dirs(self);
        let mut waiting: Vec<(String, Value, String)> = vec![];
        let mut good: Vec<String> = vec![];
        let mut watch = super::pipeline_watch::WatchBudget::default();
        for (id, p) in pipeline::list(Path::new(ws)) {
            let Some(m) = p.manifest.filter(|_| p.errors.is_empty()) else { continue };
            // The output-folder watch (P3) first: what it adds counts for the rest of this scan.
            let m = self.pipeline_watch(ws, &id, &m, &mut watch).unwrap_or(m);
            self.pipeline_observe(ws, &id, &m);
            self.pipeline_stall_scan(ws, &id, &m);
            self.pipeline_trail_observe(ws, &id, &m);
            good.push(id.clone());
            let floors = self.pipeline_floors(ws, &id, &m);
            for c in pd::cells(Path::new(ws), &id, &m, &floors, &self.pipeline_decisions(ws, &id), &dirs, true) {
                if c.state == "awaiting" {
                    // Ids and the app's own words only (a check's result word, never agent text).
                    let at = format!("{id}/{}/{}", c.item, c.stage);
                    let tldr = if c.kind == "check" {
                        let word = m.items.iter().find(|x| x.id == c.item).and_then(|x| x.stages.get(&c.stage)).map_or("no result", pd::check_word);
                        format!("{at} check: {word}. Look at the evidence, then override or ask for a redo.")
                    } else {
                        format!("{at} is ready for your review: approve it or ask for a redo on the board.")
                    };
                    waiting.push((pd::review_ref(&id, &c.item, &c.stage),
                        json!({"pipeline": id, "item": c.item, "stage": c.stage, "fingerprint": c.fingerprint}), tldr));
                }
            }
        }
        let mine: Vec<Need> = self.store.lock().unwrap().needs.iter()
            .filter(|n| n.kind == "pipeline" && same_path(&n.workspace, ws)).cloned().collect();
        for n in mine.iter().filter(|n| n.status == "open" && !waiting.iter().any(|(r, _, _)| *r == n.ref_id)) {
            let file = n.pipeline["pipeline"].as_str().unwrap_or("");
            if good.iter().any(|g| g == file) {
                self.close_need(&n.id, "done", "app", "no longer waiting for review");
                continue;
            }
            let tldr = format!("{file}.json was removed, renamed or broken while {}/{} waited for your review",
                n.pipeline["item"].as_str().unwrap_or(""), n.pipeline["stage"].as_str().unwrap_or(""));
            if n.tldr != tldr {
                self.need_update(&n.id, |x| {
                    x.tldr = tldr;
                    x.details = "Nothing was approved. Check the pipeline's file, then dismiss this.".into();
                    // No outputs to match: once the user dismisses it, the stage waiting
                    // again (the file back, even with the same outputs) raises a new entry.
                    x.pipeline["fingerprint"] = Value::Null;
                });
                self.needs_changed(ws);
            }
        }
        self.pipeline_stall_prune(ws, &good);
        self.pipeline_watch_prune(ws, &good, &watch);
        self.pipeline_trail_prune(ws, &good);
        let mut added: Vec<String> = vec![];
        for (r, info, tldr) in waiting {
            let at = format!("{}/{}/{}", info["pipeline"].as_str().unwrap_or(""), info["item"].as_str().unwrap_or(""), info["stage"].as_str().unwrap_or(""));
            if let Some(n) = mine.iter().find(|n| n.ref_id == r && n.status == "open") {
                // Its file is back (after being gone or broken): the normal text again.
                if n.tldr != tldr || n.pipeline != info {
                    self.need_update(&n.id, |x| {
                        x.tldr = tldr;
                        x.details = String::new();
                        x.pipeline = info;
                    });
                    self.needs_changed(ws);
                }
                continue;
            }
            if mine.iter().any(|n| n.ref_id == r && n.closed_by == "user" && n.pipeline["fingerprint"] == info["fingerprint"]) {
                continue;
            }
            added.push(r.clone());
            self.need_add(Need {
                workspace: ws.into(), kind: "pipeline".into(), title: format!("Review {at}"),
                tldr,
                priority: "today".into(), recommend: String::new(), source: orch_key(ws), ref_id: r, pipeline: info,
                ..Default::default()
            });
        }
        self.pipeline_notify(ws, &added);
    }

    /// The user's own gate for one stage (IPC op "pipeline_gate", P18): `{pipeline, stage,
    /// gate: "user" | "check" | "auto" | null}`. Set, it is the stage's gate whatever the file
    /// says (looser or stricter); null goes back to the floor. Kept in the app's data; the
    /// scan closes the review entries of a stage no longer gated by the user.
    pub fn pipeline_set_gate(self: &Arc<Self>, _window: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let ws = self.workspace();
        let (pid, stage) = (s("pipeline"), s("stage"));
        pipeline::check_id("pipeline id", &pid)?;
        pipeline::check_id("stage id", &stage)?;
        let gate = match args.get("gate") {
            None | Some(Value::Null) => None,
            Some(Value::String(g)) if pipeline::GATES.contains(&g.as_str()) => Some(g.clone()),
            _ => return Err(format!("gate must be one of {} or null", pipeline::GATES.join(", "))),
        };
        let m = load_clean(&ws, &pid)?;
        if !m.stages.iter().any(|x| x.id == stage) {
            return Err(format!("no stage {stage} in {pid}"));
        }
        self.pipeline_floors(&ws, &pid, &m);
        {
            let mut st = self.store.lock().unwrap();
            let f = st.pipeline_floors.get_mut(&pd::floor_key(&ws, &pid)).and_then(|f| f.get_mut(&stage))
                .ok_or("the app keeps no more pipeline settings (its list is full)")?;
            f.user = gate.clone();
            st.save();
        }
        self.pipeline_scan(&ws);
        self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
        Ok(json!({"gate": pd::effective(&self.pipeline_floors(&ws, &pid, &m), &m, &stage).gate, "user": gate}))
    }

    /// The checks every decision on one stage shares (the window's today; the caller holds
    /// the proof, so a signed phone intent can reuse them unchanged): ids, a manifest with no
    /// errors, the stage gated by the user, or a check that hasn't passed (P20), and ready, and
    /// its outputs (with its choices and their files, and a check's evidence and result)
    /// hashed afresh, matching the `fingerprint` the board showed; else nothing is decided
    /// (STALE). `clean`: every file must be a plain file under the cap (Approve,
    /// Pick; a Redo can still be asked).
    fn decide_checked(&self, args: &Value, clean: bool) -> Result<Checked, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let ws = self.workspace();
        let (pid, item, stage) = (s("pipeline"), s("item"), s("stage"));
        pipeline::check_id("pipeline id", &pid)?;
        pipeline::check_id("item id", &item)?;
        pipeline::check_id("stage id", &stage)?;
        let m = load_clean(&ws, &pid)?;
        let sdef = m.stages.iter().find(|x| x.id == stage).ok_or(format!("no stage {stage} in {pid}"))?;
        let it = m.items.iter().find(|x| x.id == item).ok_or(format!("no item {item} in {pid}"))?;
        let floors = self.pipeline_floors(&ws, &pid, &m);
        let check = match pd::effective(&floors, &m, &stage).gate.as_str() {
            "user" => false,
            "check" => true,
            _ => return Err(format!("{stage} isn't a stage you review")),
        };
        let st = it.stages.get(&stage).filter(|st| pd::ready(st)).ok_or(format!("{item}/{stage} isn't waiting for review"))?.clone();
        if check && pd::check_passed(&st) {
            return Err(format!("{item}/{stage} passed its check: nothing to review"));
        }
        let dirs = crate::api::v1_media::served_dirs(self);
        let out = pd::review_outputs(Path::new(&ws), m.root.as_deref(), &st, check, &dirs, false);
        if s("fingerprint") != out.fingerprint {
            self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
            return Err(STALE.into());
        }
        if clean {
            if let Some(why) = &out.problem {
                return Err(format!("can't approve: {why}"));
            }
        }
        // The role's thread, if it's a thread of this workspace (the file names it, so it's
        // never trusted across workspaces).
        let thread = sdef.role.as_ref()
            .and_then(|r| m.roles.iter().find(|x| &x.id == r))
            .and_then(|r| r.thread.clone())
            .filter(|t| self.store.lock().unwrap().get(t).is_some_and(|row| same_path(&row.workspace, &ws)));
        Ok(Checked { at: format!("{pid}/{item}/{stage}"), ws, pid, item, stage, root: m.root.clone(), st, out, thread, check })
    }

    /// Record a checked decision, close the stage's review entry (closed by the user, `why`)
    /// and refresh the board.
    fn decide_record(&self, c: &Checked, d: Decision, why: &str) {
        // The trail notes it before the store takes `d` (P23).
        self.pipeline_trail_decision(c, &d);
        {
            let mut stx = self.store.lock().unwrap();
            stx.pipeline_decisions.insert(pd::decision_key(&c.ws, &c.pid, &c.item, &c.stage), d);
            pd::trim(&mut stx.pipeline_decisions);
            stx.save();
        }
        let r = pd::review_ref(&c.pid, &c.item, &c.stage);
        let open: Vec<String> = self.store.lock().unwrap().needs.iter()
            .filter(|n| n.kind == "pipeline" && n.status == "open" && n.ref_id == r && same_path(&n.workspace, &c.ws)).map(|n| n.id.clone()).collect();
        for id in open {
            self.close_need(&id, "done", "user", why);
        }
        self.hub.broadcast(json!({"kind": "pipeline", "workspace": c.ws, "id": c.pid}));
    }

    /// The window's Approve / Redo on one stage of one item (IPC op "pipeline_decide"):
    /// `{pipeline, item, stage, verdict: "approve" | "redo", fingerprint, note}`. The
    /// fingerprint is the one the board showed; the outputs are hashed afresh, and if they
    /// changed since, nothing is recorded (STALE). Approve needs every output a plain file
    /// under the cap and a stage without choices (those are picked), and tells the
    /// orchestrator; on a check that hasn't passed (P20) it is an override, noted "override"
    /// unless the user typed a note. Redo first keeps a copy of the outputs (the previous
    /// take, bounded and best-effort), then delivers the note, as the user's words, to the stage's role thread
    /// (or the orchestrator), records it, and last starts the takes' background tidy.
    pub fn pipeline_decide(self: &Arc<Self>, _window: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let verdict = match args.get("verdict").and_then(Value::as_str).unwrap_or("") {
            "approve" => "approved",
            "redo" => "redo",
            _ => return Err("verdict must be approve or redo".into()),
        };
        let note = args.get("note").and_then(Value::as_str).unwrap_or("").trim().to_string();
        if verdict == "redo" && note.is_empty() {
            return Err("say what should change (a redo needs a note)".into());
        }
        if note.chars().count() > pd::MAX_NOTE {
            return Err(format!("the note is longer than {} characters", pd::MAX_NOTE));
        }
        let c = self.decide_checked(args, verdict == "approved")?;
        if verdict == "approved" && !c.st.choices.is_empty() {
            return Err(format!("{} has choices: pick one", c.at));
        }
        let orch = orch_key(&c.ws);
        if verdict == "redo" {
            // First, before the note can reach a fast agent that rewrites the outputs: never
            // fails the redo, and does nothing unbounded.
            // Each output with decide_checked's hash of it; fewer hashes than outputs: nothing
            // to check against, so no take (fail closed).
            let files: Vec<_> = if c.out.hashes.len() >= c.st.outputs.len() { c.st.outputs.iter().zip(&c.out.hashes).collect() } else { vec![] };
            self.pipeline_take(&c.ws, &c.pid, &c.item, &c.stage, c.root.as_deref(), &files);
            // The user's own words, to the role's thread; else, or if it can't take it, the
            // orchestrator. Delivered before anything is recorded.
            let text = format!("Redo {}: {note}", c.at);
            if c.thread.clone().is_none_or(|t| self.send_to_thread(&t, &text, "you", vec![], false).is_err()) {
                self.submit_orchestrator(&orch, &text, vec![], false);
            }
        }
        let hashes = if verdict == "approved" { c.out.hashes.clone() } else { vec![] };
        let note = if verdict == "approved" && c.check && note.is_empty() { "override".to_string() } else { note };
        self.decide_record(&c, Decision {
            verdict: verdict.into(), note, fingerprint: c.out.fingerprint.clone(), hashes, at: now(), source: "window".into(), ..Default::default()
        }, if verdict == "approved" { "approved" } else { "redo requested" });
        if verdict == "approved" {
            self.tell_agent(&orch, &c.ws, &format!("approved: {}", c.at));
        }
        if verdict == "redo" {
            // Last: only starts a background thread and returns at once.
            self.pipeline_takes_tidy();
        }
        Ok(json!({"state": verdict, "fingerprint": c.out.fingerprint}))
    }

    /// The window's pick of one choice on a stage that lists choices (IPC op
    /// "pipeline_pick", P16): `{pipeline, item, stage, choice, fingerprint}`, the same checks
    /// as Approve (`decide_checked`), and the choice must be one the file lists now. A pick
    /// approves the stage. The role's thread (or the orchestrator) is told the ids only,
    /// never the agent-written label or path, as the app's note.
    pub fn pipeline_pick(self: &Arc<Self>, _window: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let choice = args.get("choice").and_then(Value::as_str).unwrap_or("").to_string();
        pipeline::check_id("choice id", &choice)?;
        let c = self.decide_checked(args, true)?;
        if c.st.choices.is_empty() {
            return Err(format!("{} has no choices: approve it instead", c.at));
        }
        if !c.st.choices.iter().any(|x| x.id == choice) {
            return Err(format!("{} has no choice {choice}", c.at));
        }
        // A pick on a check that hasn't passed (P20) overrides it, like Approve.
        let note = if c.check { "override".to_string() } else { String::new() };
        self.decide_record(&c, Decision {
            verdict: "picked".into(), pick: choice.clone(), note, fingerprint: c.out.fingerprint.clone(), hashes: c.out.hashes.clone(),
            at: now(), source: "window".into(), ..Default::default()
        }, "picked");
        let to = c.thread.clone().unwrap_or_else(|| orch_key(&c.ws));
        self.tell_agent(&to, &c.ws, &format!("picked {choice} for {}", c.at));
        Ok(json!({"state": "approved", "pick": choice, "fingerprint": c.out.fingerprint}))
    }
}

/// The pipeline file `pid` of `ws`, only if it loads with no errors.
pub(super) fn load_clean(ws: &str, pid: &str) -> Result<Manifest, String> {
    let p = pipeline::load(Path::new(ws), pid)?;
    p.manifest.filter(|_| p.errors.is_empty()).ok_or(format!("pipeline {pid} has problems in its file; fix them first"))
}

/// One stage decision's checked inputs (`App::decide_checked`).
pub(super) struct Checked {
    pub(super) ws: String,
    pub(super) pid: String,
    pub(super) item: String,
    pub(super) stage: String,
    /// "pipeline/item/stage", for messages.
    pub(super) at: String,
    /// The manifest's `root` (outputs are relative to it).
    pub(super) root: Option<String>,
    pub(super) st: pipeline::StageState,
    pub(super) out: pd::Outputs,
    /// The stage role's thread, only if it's a thread of this workspace.
    pub(super) thread: Option<String>,
    /// A check stage that hasn't passed (P20): Approve is an override.
    pub(super) check: bool,
}

#[cfg(test)]
#[path = "pipeline_app_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pipeline_lock_tests.rs"]
mod lock_tests;
