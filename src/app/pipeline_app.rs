//! Content pipelines, the app's side (docs/content-pipeline-design.md P13, §3, §4): the gate
//! floor, the review state the board shows, one Needs-you entry per stage waiting for the
//! user, and the user's Approve / Redo.
//!
//! Approve, Redo and Pick come only from the window over wry IPC (op "pipeline_decide",
//! which needs a `WindowSeal` only main.rs's window_entry can build) or from a paired
//! phone's signed intent (`pipeline_decide_by` / `pipeline_pick_by`, user-gated stages only):
//! never over HTTP with the shared token or a request signature, never from an MCP tool.
//! Every writer of a stage's decision or gate holds that stage's lock (`stage_lock`).
//!
//! Everything is keyed by the pipeline's file id; a manifest that loads with errors (an `id`
//! that isn't its file name among them) gets no board state, no review entries and no
//! decisions. Hashing outputs can take a while: callers run these off the async workers.

use super::{orch_key, App};
use crate::api::auth::ct_eq;
use crate::api::v1::{err, Err1};
use crate::api::By;
use crate::needs::Need;
use crate::pipeline::{self, Manifest};
use crate::pipeline_decide::{self as pd, Decision, Floors};
use crate::store::{now, same_path};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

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
        #[cfg(test)]
        hooks::scan_probe(self, ws);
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

    /// The lock of one stage (`floor_key(ws, pid)/stage`), shared by every writer of that
    /// stage's decision or gate: the window's Approve / Redo / Pick, the gate setting and a
    /// signed phone intent. Order: this lock, then the store, then the nonce cache. The entry
    /// is cloned, and pruned, only under the map's own mutex: past `MAX_STAGE_LOCKS` entries,
    /// those nobody holds (the map's is the only `Arc`) go first, and none can be cloned
    /// while the map is locked, so one stage never has two locks.
    pub(super) fn stage_lock(&self, ws: &str, pid: &str, stage: &str) -> Arc<Mutex<()>> {
        let mut map = self.pipeline_locks.lock().unwrap_or_else(|e| e.into_inner());
        if map.len() > MAX_STAGE_LOCKS {
            map.retain(|_, l| Arc::strong_count(l) > 1);
        }
        map.entry(format!("{}/{stage}", pd::floor_key(ws, pid))).or_default().clone()
    }

    /// The user's own gate for one stage (IPC op "pipeline_gate", P18): `{pipeline, stage,
    /// gate: "user" | "check" | "auto" | null}`. Set, it is the stage's gate whatever the file
    /// says (looser or stricter); null goes back to the floor. Kept in the app's data; the
    /// scan closes the review entries of a stage no longer gated by the user. Holds the
    /// stage's lock from the file's load to the store write (a decision on the stage waits),
    /// and lets go of it before the scan and the broadcast.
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
        let m = {
            let lock = self.stage_lock(&ws, &pid, &stage);
            let _held = lock.lock().unwrap_or_else(|e| e.into_inner());
            let m = load_clean(&ws, &pid)?;
            if !m.stages.iter().any(|x| x.id == stage) {
                return Err(format!("no stage {stage} in {pid}"));
            }
            self.pipeline_floors(&ws, &pid, &m);
            let mut st = self.store.lock().unwrap();
            let f = st.pipeline_floors.get_mut(&pd::floor_key(&ws, &pid)).and_then(|f| f.get_mut(&stage))
                .ok_or("the app keeps no more pipeline settings (its list is full)")?;
            f.user = gate.clone();
            st.save();
            m
        };
        self.pipeline_scan(&ws);
        self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
        Ok(json!({"gate": pd::effective(&self.pipeline_floors(&ws, &pid, &m), &m, &stage).gate, "user": gate}))
    }

    /// The checks every decision on one stage shares, for the workspace `ws` the caller
    /// names (the window's own, or a signed intent's): ids, a manifest with no errors, the
    /// stage gated by the user, or a check that hasn't passed (P20), and ready, and its
    /// outputs (with its choices and their files, and a check's evidence and result) hashed
    /// afresh, never from the cache. `Compare::Fingerprint`: they must match the fingerprint
    /// the window's board showed, else nothing is decided (STALE). `Compare::None` (a signed
    /// phone intent only, `Via::Phone`; its etag is compared by `decide_core`): only a
    /// user-gated stage. `clean`: every file must be a plain file under the cap (Approve,
    /// Pick; a Redo can still be asked). The caller holds the stage's lock.
    fn decide_checked(&self, ws: &str, [pid, item, stage]: [&str; 3], clean: bool, compare: Compare) -> Result<Checked, Err1> {
        let gone = |e: String| err(404, "not_found", e);
        let m = load_clean(ws, pid).map_err(gone)?;
        let sdef = m.stages.iter().find(|x| x.id == stage).ok_or_else(|| gone(format!("no stage {stage} in {pid}")))?;
        let it = m.items.iter().find(|x| x.id == item).ok_or_else(|| gone(format!("no item {item} in {pid}")))?;
        let floors = self.pipeline_floors(ws, pid, &m);
        let gate = pd::effective(&floors, &m, stage).gate;
        // The phone decides user-gated stages only: every check cell, whatever its result
        // (P20 overrides), and every other gate stay in the window (P18). First, before the
        // stage's state is read; nothing is recorded and no nonce is used.
        if matches!(compare, Compare::None) && gate != "user" {
            return Err(err(403, "window_only", format!("{pid}/{item}/{stage} can only be decided in the Orchestrator window")));
        }
        let check = match gate.as_str() {
            "user" => false,
            "check" => true,
            _ => return Err(err(409, "not_reviewable", format!("{stage} isn't a stage you review"))),
        };
        let st = it.stages.get(stage).filter(|st| pd::ready(st)).ok_or_else(|| err(409, "not_waiting", format!("{item}/{stage} isn't waiting for review")))?.clone();
        if check && pd::check_passed(&st) {
            return Err(err(409, "not_waiting", format!("{item}/{stage} passed its check: nothing to review")));
        }
        let dirs = crate::api::v1_media::served_dirs(self);
        let out = pd::review_outputs(Path::new(ws), m.root.as_deref(), &st, check, &dirs, false);
        if let Compare::Fingerprint(fp) = compare {
            if fp != out.fingerprint {
                self.hub.broadcast(json!({"kind": "pipeline", "workspace": ws, "id": pid}));
                return Err(err(409, "stale_view", STALE));
            }
        }
        if clean {
            if let Some(why) = &out.problem {
                return Err(err(422, "cant_approve", format!("can't approve: {why}")));
            }
        }
        // The role's thread, if it's a thread of this workspace (the file names it, so it's
        // never trusted across workspaces).
        let thread = sdef.role.as_ref()
            .and_then(|r| m.roles.iter().find(|x| &x.id == r))
            .and_then(|r| r.thread.clone())
            .filter(|t| self.store.lock().unwrap().get(t).is_some_and(|row| same_path(&row.workspace, ws)));
        Ok(Checked { at: format!("{pid}/{item}/{stage}"), ws: ws.to_string(), pid: pid.into(), item: item.into(), stage: stage.into(), root: m.root.clone(), st, out, thread, check })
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

    /// One decision on one stage, the window's or a signed phone intent's, all under the
    /// stage's lock: `decide_checked` (hashed once, uncached), then for the phone the etag
    /// rebuilt from those very outputs (`pd::view_cell`, never the board's cached cells) and
    /// the stored decision the board shows (`pd::shown_decision`) and compared with the
    /// signed one, and Approve / Pick need every file `ok`; the choices; then `consume`
    /// (the phone's nonce is used only now), whose proof must be the window's for the
    /// window and a signed intent for the phone; then the redo's take and note, and the
    /// record (`source` = the proof's `via`). The lock is let go before the agent is told
    /// and the takes' tidy starts.
    fn decide_core(self: &Arc<Self>, ws: &str, [pid, item, stage]: [&str; 3], act: Act, via: Via, consume: impl FnOnce() -> Result<By, Err1>) -> Result<Value, Err1> {
        for (what, id) in [("pipeline id", pid), ("item id", item), ("stage id", stage)] {
            pipeline::check_id(what, id).map_err(|e| err(404, "not_found", e))?;
        }
        if let Act::Pick(choice) = &act {
            pipeline::check_id("choice id", choice).map_err(|e| err(404, "not_found", e))?;
        }
        let lock = self.stage_lock(ws, pid, stage);
        let held = lock.lock().unwrap_or_else(|e| e.into_inner());
        let clean = !matches!(act, Act::Redo(_));
        let (compare, signed) = match via {
            Via::Window(fp) => (Compare::Fingerprint(fp), None),
            Via::Phone(etag) => (Compare::None, Some(etag)),
        };
        // The window refuses files that aren't all `ok` in `decide_checked` (its words); the
        // phone after its etag compare (a stale view is told first).
        let c = self.decide_checked(ws, [pid, item, stage], clean && signed.is_none(), compare)?;
        #[cfg(test)]
        hooks::gap(ws);
        let view = signed.map(|_| pd::view_cell(&c.out, &c.st, c.check, &|s| self.v1_scrub(s)));
        if let (Some(signed), Some(view)) = (signed, &view) {
            let stored = self.store.lock().unwrap().pipeline_decisions.get(&pd::decision_key(ws, pid, item, stage)).cloned();
            let shown = pd::shown_decision(stored.as_ref(), &c.out);
            let etag = c.etag(view, shown);
            if !ct_eq(etag.as_bytes(), signed.as_bytes()) {
                return Err(err(409, "stale_view", "the stage changed since your phone showed it: look at it again"));
            }
            if clean && !view.approvable() {
                return Err(err(422, "cant_approve", format!("can't approve {}: a file is missing, too big or unreadable (a redo can still be asked)", c.at)));
            }
        }
        match &act {
            Act::Approve(_) if !c.st.choices.is_empty() => return Err(err(409, "has_choices", format!("{} has choices: pick one", c.at))),
            Act::Pick(_) if c.st.choices.is_empty() => return Err(err(409, "no_choices", format!("{} has no choices: approve it instead", c.at))),
            Act::Pick(choice) if !c.st.choices.iter().any(|x| &x.id == choice) => return Err(err(404, "not_found", format!("{} has no choice {choice}", c.at))),
            _ => {}
        }
        let by = consume()?;
        let proof_fits = match via {
            Via::Window(_) => by.is_window(),
            Via::Phone(_) => by.is_intent(),
        };
        if !proof_fits {
            return Err(err(403, "window_only", "only the window or a phone-signed intent decides a pipeline stage"));
        }
        let orch = orch_key(ws);
        // A check that hasn't passed (P20): Approve and Pick override it.
        let overrides = |note: &str| if c.check && note.is_empty() { "override".to_string() } else { note.to_string() };
        let d = match &act {
            Act::Redo(note) => {
                // First, before the note can reach a fast agent that rewrites the outputs:
                // never fails the redo, and does nothing unbounded. Each output with
                // decide_checked's hash of it; fewer hashes than outputs: nothing to check
                // against, so no take (fail closed).
                let files: Vec<_> = if c.out.hashes.len() >= c.st.outputs.len() { c.st.outputs.iter().zip(&c.out.hashes).collect() } else { vec![] };
                self.pipeline_take(ws, pid, item, stage, c.root.as_deref(), &files);
                // The user's own words, to the role's thread; else, or if it can't take it,
                // the orchestrator. Delivered before anything is recorded.
                let text = match &by {
                    By::Client(p) => format!("Redo {} (from {}): {note}", c.at, p.name()),
                    By::Window(_) => format!("Redo {}: {note}", c.at),
                    #[cfg(test)]
                    By::Peer(p) => format!("Redo {} (from guest {}): {note}", c.at, p.name()),
                };
                if c.thread.clone().is_none_or(|t| self.send_to_thread(&t, &text, "you", vec![], false).is_err()) {
                    self.submit_orchestrator(&orch, &text, vec![], false);
                }
                Decision { verdict: "redo".into(), note: note.clone(), ..Default::default() }
            }
            Act::Approve(note) => Decision { verdict: "approved".into(), note: overrides(note), hashes: c.out.hashes.clone(), ..Default::default() },
            Act::Pick(choice) => Decision { verdict: "picked".into(), pick: choice.clone(), note: overrides(""), hashes: c.out.hashes.clone(), ..Default::default() },
        };
        let d = Decision { fingerprint: c.out.fingerprint.clone(), at: now(), source: by.via(), ..d };
        let (why, state) = match &act {
            Act::Approve(_) => ("approved", "approved"),
            Act::Redo(_) => ("redo requested", "redo"),
            Act::Pick(_) => ("picked", "approved"),
        };
        self.decide_record(&c, d.clone(), why);
        drop(held);
        match &act {
            Act::Approve(_) => self.tell_agent(&orch, ws, &format!("approved: {}", c.at)),
            Act::Pick(choice) => self.tell_agent(&c.thread.clone().unwrap_or(orch), ws, &format!("picked {choice} for {}", c.at)),
            // Last: only starts a background thread and returns at once.
            Act::Redo(_) => self.pipeline_takes_tidy(),
        }
        Ok(match (view, &act) {
            (Some(view), _) => {
                let shown = pd::shown_decision(Some(&d), &c.out);
                json!({"state": state, "etag": c.etag(&view, shown)})
            }
            (None, Act::Pick(choice)) => json!({"state": state, "pick": choice, "fingerprint": c.out.fingerprint}),
            (None, _) => json!({"state": state, "fingerprint": c.out.fingerprint}),
        })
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
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let act = act_of(&s("verdict"), &s("note")).map_err(|e| e.message)?;
        let fp = s("fingerprint");
        self.decide_core(&self.workspace(), [&s("pipeline"), &s("item"), &s("stage")], act, Via::Window(&fp), || Ok(By::Window(_window.clone())))
            .map_err(|e| e.message)
    }

    /// The window's pick of one choice on a stage that lists choices (IPC op
    /// "pipeline_pick", P16): `{pipeline, item, stage, choice, fingerprint}`, the same checks
    /// as Approve (`decide_checked`), and the choice must be one the file lists now. A pick
    /// approves the stage. The role's thread (or the orchestrator) is told the ids only,
    /// never the agent-written label or path, as the app's note.
    pub fn pipeline_pick(self: &Arc<Self>, _window: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let fp = s("fingerprint");
        self.decide_core(&self.workspace(), [&s("pipeline"), &s("item"), &s("stage")], Act::Pick(s("choice")), Via::Window(&fp), || Ok(By::Window(_window.clone())))
            .map_err(|e| e.message)
    }

    /// A paired phone's signed Approve / Redo (`verdict` "approve" | "redo") on one
    /// user-gated stage of the workspace `w` (`ids` = pipeline, item, stage, from the
    /// route's path): `signed_etag` is the cell's etag the phone signed, recomputed and
    /// compared inside the stage's lock (`decide_core`); `consume` uses the intent's nonce
    /// and must give a signed intent's proof. Only v1_pipeline_intents.rs calls it (static
    /// test, mcp.rs). `{state, etag}` (the new etag).
    pub(crate) fn pipeline_decide_by(self: &Arc<Self>, w: &super::V1Ws, ids: [&str; 3], verdict: &str, note: &str, signed_etag: &str, consume: impl FnOnce() -> Result<By, Err1>) -> Result<Value, Err1> {
        let act = act_of(verdict, note)?;
        self.decide_core(&w.path, ids, act, Via::Phone(signed_etag), consume).map_err(one_404)
    }

    /// A paired phone's signed pick of `choice` (`pipeline_decide_by`'s rules).
    pub(crate) fn pipeline_pick_by(self: &Arc<Self>, w: &super::V1Ws, ids: [&str; 3], choice: &str, signed_etag: &str, consume: impl FnOnce() -> Result<By, Err1>) -> Result<Value, Err1> {
        self.decide_core(&w.path, ids, Act::Pick(choice.to_string()), Via::Phone(signed_etag), consume).map_err(one_404)
    }
}

/// Past this many stage locks, `stage_lock` drops those nobody holds.
const MAX_STAGE_LOCKS: usize = 256;

/// What `decide_checked` compares the fresh outputs with.
enum Compare<'a> {
    /// The fingerprint the window's board showed.
    Fingerprint(&'a str),
    /// Nothing: a signed phone intent, whose etag `decide_core` compares.
    None,
}

/// Who decides, and what binds the decision to what they saw.
#[derive(Clone, Copy)]
enum Via<'a> {
    /// The window, with the fingerprint its board showed.
    Window(&'a str),
    /// A signed phone intent, with the etag it signed.
    Phone(&'a str),
}

/// One decision on a stage (its note trimmed).
enum Act {
    Approve(String),
    Redo(String),
    Pick(String),
}

/// The verdict and note of an Approve / Redo: a redo needs a note, at most `MAX_NOTE`
/// characters (trimmed).
fn act_of(verdict: &str, note: &str) -> Result<Act, Err1> {
    let bad = |m: String| err(400, "bad_request", m);
    let note = note.trim().to_string();
    let redo = match verdict {
        "approve" => false,
        "redo" => true,
        _ => return Err(bad("verdict must be approve or redo".into())),
    };
    if redo && note.is_empty() {
        return Err(bad("say what should change (a redo needs a note)".into()));
    }
    if note.chars().count() > pd::MAX_NOTE {
        return Err(bad(format!("the note is longer than {} characters", pd::MAX_NOTE)));
    }
    Ok(if redo { Act::Redo(note) } else { Act::Approve(note) })
}

/// The phone's 404: the same bytes for a missing pipeline, item, stage or choice.
fn one_404(e: Err1) -> Err1 {
    if e.status == 404 { err(404, "not_found", "no such pipeline, item, stage or choice") } else { e }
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

impl Checked {
    /// The cell's etag (`pd::cell_etag`) over `view` (built from `out`) and `shown`, the
    /// decision the board shows (`pd::shown_decision`), with the stage as it is now.
    fn etag(&self, view: &pd::ViewCell, shown: Option<&Decision>) -> String {
        let kind = if self.check { "check" } else { "user" };
        pd::cell_etag([&self.pid, &self.item, &self.stage], view, &self.st.status, kind, pd::state(Some(&self.st), shown), shown)
    }
}

/// Test hooks (pipeline_lock_tests.rs), each keyed by workspace path so parallel tests
/// don't meet.
#[cfg(test)]
pub(super) mod hooks {
    use super::App;
    use std::sync::{mpsc, Mutex};
    use std::time::Duration;

    /// How long either side of a gap waits for the other before failing the test.
    pub const GAP_WAIT: Duration = Duration::from_secs(10);

    /// A decision parked in the gap: it says it `arrived`, then waits to be released.
    pub struct Gap {
        pub arrived: mpsc::Sender<()>,
        pub release: mpsc::Receiver<()>,
    }

    /// A decision in this workspace parks once inside its stage lock, after
    /// `decide_checked` and before anything is recorded, for at most `GAP_WAIT`.
    pub static GAP: Mutex<Vec<(String, Gap)>> = Mutex::new(vec![]);
    /// (workspace, pipeline, stage, free): `SCAN_PROBE`'s entries.
    pub type Probe = (String, String, String, Option<bool>);
    /// The next `pipeline_scan` of the probe's workspace tries the stage's lock and notes
    /// whether it was free.
    pub static SCAN_PROBE: Mutex<Vec<Probe>> = Mutex::new(vec![]);

    pub(super) fn gap(ws: &str) {
        let gap = {
            let mut g = GAP.lock().unwrap_or_else(|e| e.into_inner());
            g.iter().position(|(w, _)| w == ws).map(|i| g.remove(i).1)
        };
        if let Some(gap) = gap {
            let _ = gap.arrived.send(());
            // Never parked for good: a test that stopped waiting (or failed) lets it go.
            if let Err(mpsc::RecvTimeoutError::Timeout) = gap.release.recv_timeout(GAP_WAIT) {
                panic!("the test never released the decision parked in the gap");
            }
        }
    }

    pub(super) fn scan_probe(app: &App, ws: &str) {
        let mut g = SCAN_PROBE.lock().unwrap_or_else(|e| e.into_inner());
        for p in g.iter_mut().filter(|p| p.0 == ws && p.3.is_none()) {
            p.3 = Some(app.stage_lock(&p.0, &p.1, &p.2).try_lock().is_ok());
        }
    }
}

#[cfg(test)]
#[path = "pipeline_app_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "pipeline_lock_tests.rs"]
pub(in crate::app) mod lock_tests;
