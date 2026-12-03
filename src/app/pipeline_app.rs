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
    fn pipeline_decisions(&self, ws: &str, file_id: &str) -> BTreeMap<String, Decision> {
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
        let mut waiting: Vec<(String, Value)> = vec![];
        let mut good: Vec<String> = vec![];
        for (id, p) in pipeline::list(Path::new(ws)) {
            let Some(m) = p.manifest.filter(|_| p.errors.is_empty()) else { continue };
            self.pipeline_observe(ws, &id, &m);
            good.push(id.clone());
            let floors = self.pipeline_floors(ws, &id, &m);
            for c in pd::cells(Path::new(ws), &id, &m, &floors, &self.pipeline_decisions(ws, &id), &dirs, true) {
                if c.state == "awaiting" {
                    waiting.push((pd::review_ref(&id, &c.item, &c.stage),
                        json!({"pipeline": id, "item": c.item, "stage": c.stage, "fingerprint": c.fingerprint})));
                }
            }
        }
        let mine: Vec<Need> = self.store.lock().unwrap().needs.iter()
            .filter(|n| n.kind == "pipeline" && same_path(&n.workspace, ws)).cloned().collect();
        for n in mine.iter().filter(|n| n.status == "open" && !waiting.iter().any(|(r, _)| *r == n.ref_id)) {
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
        let mut added: Vec<String> = vec![];
        for (r, info) in waiting {
            let at = format!("{}/{}/{}", info["pipeline"].as_str().unwrap_or(""), info["item"].as_str().unwrap_or(""), info["stage"].as_str().unwrap_or(""));
            let tldr = format!("{at} is ready for your review: approve it or ask for a redo on the board.");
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
        let p = pipeline::load(Path::new(&ws), &pid)?;
        let m = p.manifest.filter(|_| p.errors.is_empty()).ok_or(format!("pipeline {pid} has problems in its file; fix them first"))?;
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

    /// The window's Approve / Redo on one stage of one item (IPC op "pipeline_decide"):
    /// `{pipeline, item, stage, verdict: "approve" | "redo", fingerprint, note}`. The
    /// fingerprint is the one the board showed; the outputs are hashed afresh, and if they
    /// changed since, nothing is recorded (STALE). Approve needs every output a plain file
    /// under the cap, and tells the orchestrator; Redo first delivers the note, as the
    /// user's words, to the stage's role thread (or the orchestrator), then records it.
    pub fn pipeline_decide(self: &Arc<Self>, _window: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let ws = self.workspace();
        let (pid, item, stage) = (s("pipeline"), s("item"), s("stage"));
        pipeline::check_id("pipeline id", &pid)?;
        pipeline::check_id("item id", &item)?;
        pipeline::check_id("stage id", &stage)?;
        let verdict = match s("verdict").as_str() {
            "approve" => "approved",
            "redo" => "redo",
            _ => return Err("verdict must be approve or redo".into()),
        };
        let note = s("note").trim().to_string();
        if verdict == "redo" && note.is_empty() {
            return Err("say what should change (a redo needs a note)".into());
        }
        if note.chars().count() > pd::MAX_NOTE {
            return Err(format!("the note is longer than {} characters", pd::MAX_NOTE));
        }
        let p = pipeline::load(Path::new(&ws), &pid)?;
        let m = p.manifest.filter(|_| p.errors.is_empty()).ok_or(format!("pipeline {pid} has problems in its file; fix them first"))?;
        let sdef = m.stages.iter().find(|x| x.id == stage).ok_or(format!("no stage {stage} in {pid}"))?;
        let it = m.items.iter().find(|x| x.id == item).ok_or(format!("no item {item} in {pid}"))?;
        let floors = self.pipeline_floors(&ws, &pid, &m);
        if pd::effective(&floors, &m, &stage).gate != "user" {
            return Err(format!("{stage} isn't a stage you review"));
        }
        let st = it.stages.get(&stage).filter(|st| pd::ready(st)).ok_or(format!("{item}/{stage} isn't waiting for review"))?;
        let dirs = crate::api::v1_media::served_dirs(self);
        let now_out = pd::outputs(Path::new(&ws), m.root.as_deref(), &st.outputs, &dirs, false);
        if s("fingerprint") != now_out.fingerprint {
            self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
            return Err(STALE.into());
        }
        if verdict == "approved" {
            if let Some(why) = &now_out.problem {
                return Err(format!("can't approve: {why}"));
            }
        }
        let at = format!("{pid}/{item}/{stage}");
        let orch = orch_key(&ws);
        if verdict == "redo" {
            // The role's thread, if it's a thread of this workspace (the file names it, so
            // never trust it across workspaces); else, or if it can't take it, the
            // orchestrator. The user's own words. Delivered before anything is recorded.
            let thread = sdef.role.as_ref()
                .and_then(|r| m.roles.iter().find(|x| &x.id == r))
                .and_then(|r| r.thread.clone())
                .filter(|t| self.store.lock().unwrap().get(t).is_some_and(|row| same_path(&row.workspace, &ws)));
            let text = format!("Redo {at}: {note}");
            if thread.is_none_or(|t| self.send_to_thread(&t, &text, "you", vec![], false).is_err()) {
                self.submit_orchestrator(&orch, &text, vec![], false);
            }
        }
        {
            let mut stx = self.store.lock().unwrap();
            stx.pipeline_decisions.insert(pd::decision_key(&ws, &pid, &item, &stage), Decision {
                verdict: verdict.into(), note: note.clone(), fingerprint: now_out.fingerprint.clone(),
                hashes: if verdict == "approved" { now_out.hashes } else { vec![] }, at: now(), source: "window".into(),
            });
            pd::trim(&mut stx.pipeline_decisions);
            stx.save();
        }
        let r = pd::review_ref(&pid, &item, &stage);
        let open: Vec<String> = self.store.lock().unwrap().needs.iter()
            .filter(|n| n.kind == "pipeline" && n.status == "open" && n.ref_id == r && same_path(&n.workspace, &ws)).map(|n| n.id.clone()).collect();
        for id in open {
            self.close_need(&id, "done", "user", if verdict == "approved" { "approved" } else { "redo requested" });
        }
        if verdict == "approved" {
            self.tell_agent(&orch, &ws, &format!("approved: {at}"));
        }
        self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
        Ok(json!({"state": verdict, "fingerprint": now_out.fingerprint}))
    }
}

#[cfg(test)]
#[path = "pipeline_app_tests.rs"]
mod tests;
