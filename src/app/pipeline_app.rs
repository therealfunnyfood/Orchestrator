//! Content pipelines, the app's side (docs/content-pipeline-design.md P13, §3, §4): the gate
//! floor, the review state the board shows, one Needs-you entry per stage waiting for the
//! user, and the user's Approve / Redo.
//!
//! Approve and Redo come only from the window over wry IPC (op "pipeline_decide", which needs
//! a `WindowSeal` only main.rs's window_entry can build): never over HTTP with the shared
//! token, never from an MCP tool. The phone's signed intent comes in wave 2.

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
    /// Raise this pipeline's gate floors with what its file says now (saved on change) and
    /// return them.
    pub fn pipeline_floors(&self, ws: &str, m: &Manifest) -> Floors {
        let mut st = self.store.lock().unwrap();
        let key = pd::floor_key(ws, &m.id);
        if !st.pipeline_floors.contains_key(&key) && st.pipeline_floors.len() >= pd::MAX_FLOOR_PIPELINES {
            // Full: no floor is kept, and every stage gets the fail-closed first-seen default.
            return Floors::new();
        }
        let f = st.pipeline_floors.entry(key).or_default();
        let changed = pd::ratchet(f, m);
        let out = f.clone();
        if changed {
            st.save();
        }
        out
    }

    /// The decisions of one pipeline.
    fn pipeline_decisions(&self, ws: &str, pipeline: &str) -> BTreeMap<String, Decision> {
        let prefix = format!("{}|", pd::floor_key(ws, pipeline));
        let st = self.store.lock().unwrap();
        st.pipeline_decisions.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)).map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// What the board shows over a manifest (effective gates, each gated cell's review state):
    /// the app's data, never the file's.
    pub fn pipeline_board(&self, ws: &str, m: &Manifest) -> Value {
        let floors = self.pipeline_floors(ws, m);
        pd::board_json(Path::new(ws), m, &floors, &self.pipeline_decisions(ws, &m.id))
    }

    /// One open Needs-you entry per item/stage waiting for the user's review; entries whose
    /// stage no longer waits are closed. One the user dismissed isn't raised again until the
    /// outputs change. Runs on every Needs-you tick and after each pipeline change.
    pub fn pipeline_scan(&self, ws: &str) {
        let mut waiting: Vec<(String, Value)> = vec![];
        for (id, p) in pipeline::list(Path::new(ws)) {
            let Some(m) = p.manifest else { continue };
            let floors = self.pipeline_floors(ws, &m);
            for c in pd::cells(Path::new(ws), &m, &floors, &self.pipeline_decisions(ws, &id)) {
                if c.state == "awaiting" {
                    waiting.push((pd::review_ref(&id, &c.item, &c.stage),
                        json!({"pipeline": id, "item": c.item, "stage": c.stage, "fingerprint": c.fingerprint})));
                }
            }
        }
        let mine: Vec<Need> = self.store.lock().unwrap().needs.iter()
            .filter(|n| n.kind == "pipeline" && same_path(&n.workspace, ws)).cloned().collect();
        for n in mine.iter().filter(|n| n.status == "open" && !waiting.iter().any(|(r, _)| *r == n.ref_id)) {
            self.close_need(&n.id, "done", "app", "no longer waiting for review");
        }
        for (r, info) in waiting {
            let seen = mine.iter().any(|n| n.ref_id == r && (n.status == "open" || n.pipeline["fingerprint"] == info["fingerprint"]));
            if seen {
                continue;
            }
            let at = format!("{}/{}/{}", info["pipeline"].as_str().unwrap_or(""), info["item"].as_str().unwrap_or(""), info["stage"].as_str().unwrap_or(""));
            self.need_add(Need {
                workspace: ws.into(), kind: "pipeline".into(), title: format!("Review {at}"),
                tldr: format!("{at} is ready for your review: approve it or ask for a redo on the board."),
                priority: "today".into(), recommend: String::new(), source: orch_key(ws), ref_id: r, pipeline: info,
                ..Default::default()
            });
        }
    }

    /// The window's Approve / Redo on one stage of one item (IPC op "pipeline_decide"):
    /// `{pipeline, item, stage, verdict: "approve" | "redo", fingerprint, note}`. The
    /// fingerprint is the one the board showed; if the outputs changed since, nothing is
    /// recorded (STALE). Approve tells the orchestrator; Redo sends the note, as the user's
    /// words, to the stage's role thread (or the orchestrator when it has none).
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
        let m = pipeline::load(Path::new(&ws), &pid)?.manifest.ok_or(format!("pipeline {pid} can't be read"))?;
        let sdef = m.stages.iter().find(|x| x.id == stage).ok_or(format!("no stage {stage} in {pid}"))?;
        let it = m.items.iter().find(|x| x.id == item).ok_or(format!("no item {item} in {pid}"))?;
        let floors = self.pipeline_floors(&ws, &m);
        if pd::effective(&floors, &m, &stage).gate != "user" {
            return Err(format!("{stage} isn't a stage you review"));
        }
        let st = it.stages.get(&stage).filter(|st| pd::ready(st)).ok_or(format!("{item}/{stage} isn't waiting for review"))?;
        let fp = pd::fingerprint(Path::new(&ws), m.root.as_deref(), &st.outputs);
        if s("fingerprint") != fp {
            self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
            return Err(STALE.into());
        }
        {
            let mut stx = self.store.lock().unwrap();
            stx.pipeline_decisions.insert(pd::decision_key(&ws, &pid, &item, &stage), Decision {
                verdict: verdict.into(), note: note.clone(), fingerprint: fp.clone(), at: now(), source: "window".into(),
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
        let at = format!("{pid}/{item}/{stage}");
        let orch = orch_key(&ws);
        if verdict == "approved" {
            self.tell_agent(&orch, &ws, &format!("approved: {at}"));
        } else {
            // The role's thread, if it's a thread of this workspace (the file names it, so
            // never trust it across workspaces); else the orchestrator. The user's own words.
            let thread = sdef.role.as_ref()
                .and_then(|r| m.roles.iter().find(|x| &x.id == r))
                .and_then(|r| r.thread.clone())
                .filter(|t| self.store.lock().unwrap().get(t).is_some_and(|row| same_path(&row.workspace, &ws)));
            let text = format!("Redo {at}: {note}");
            match thread {
                Some(t) => {
                    self.send_to_thread(&t, &text, "you", vec![], false)?;
                }
                None => {
                    self.submit_orchestrator(&orch, &text, vec![], false);
                }
            }
        }
        self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
        Ok(json!({"state": verdict, "fingerprint": fp}))
    }
}

#[cfg(test)]
#[path = "pipeline_app_tests.rs"]
mod tests;
