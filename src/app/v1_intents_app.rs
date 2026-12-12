//! What a phone-signed v1 intent does (docs/api-design.md §1.6, 0.7.2). Each route has a
//! `_check` (the current hashes and the route's own rules, run before the nonce is used up)
//! and a `_run` (the action, as the user, through the same functions the window and the
//! legacy phone routes use).

use super::*;
use crate::api::auth::ct_eq;
use crate::api::clients::Client;
use crate::api::v1::{err, Err1};
use crate::phone::sha256_hex;

/// The largest inbox file an intent takes, and how much one client may send a day.
pub const V1_INBOX_FILE_MAX: usize = 25 * 1024 * 1024;
pub const V1_INBOX_DAY_MAX: usize = 100 * 1024 * 1024;

/// The Phone decisions version the window records when it turns the switch on (0.8.0:
/// pipeline stages included; `ProjectNotes::phone_decide_v`).
pub const PHONE_DECIDE_V: u32 = 2;

/// The workspace's switch covers pipeline stage intents: on, and turned on in the window
/// under `PHONE_DECIDE_V` or later. A switch on from before (the field 0 or absent) stays
/// on for everything else, but not for these, until it is turned on again.
pub(super) fn decide_pipelines(n: &crate::store::ProjectNotes) -> bool {
    n.phone_decide && n.phone_decide_v >= PHONE_DECIDE_V
}

/// Bytes each client sent to the inbox today: client id → (day number, bytes).
fn inbox_day() -> &'static Mutex<HashMap<String, (i64, usize)>> {
    static M: std::sync::OnceLock<Mutex<HashMap<String, (i64, usize)>>> = std::sync::OnceLock::new();
    M.get_or_init(|| Mutex::new(HashMap::new()))
}

fn today() -> i64 {
    (now() / 86_400.0) as i64
}

pub fn stale(what: &str) -> Err1 {
    err(409, "stale_view", format!("{what} changed since you looked: reload and sign again"))
}

/// Can a phone recompute this item's hash? Not at hash_v 1 (it doesn't cover the summary
/// and risk), nor at hash_v 2 or 3 with attachments (it covers their PC paths, which v1
/// no longer serves; 0.7.3). The window decides those.
fn old_hash_version(i: &crate::queue::QueueItem) -> Result<(), Err1> {
    if i.hash_v < 2 {
        return Err(err(409, "old_hash_version", "this item's hash doesn't cover its summary and risk: decide it in the window"));
    }
    if i.hash_v < 4 && !i.attachments.is_empty() {
        return Err(err(409, "old_hash_version", "this item's hash covers where its attachments sit on the PC: decide it in the window"));
    }
    Ok(())
}

/// What a checked decision will do: the action, the revised payload (if a revision is
/// approved) and the hash the signature covers, which the approval records.
pub struct DecidePlan {
    action: &'static str,
    payload: Option<String>,
    hash: String,
}

impl App {
    /// The workspace's phone-decisions switch (S4; 0.7.2b: every workspace kind, off by
    /// default, on only in the window): it gates every v1 intent but a pause and a revoke.
    pub fn phone_decide_on(&self, ws: &str) -> bool {
        self.store.lock().unwrap().notes(ws).is_some_and(|n| n.phone_decide)
    }

    /// `decide_pipelines` for the workspace `ws` (S2b checks it before the signature).
    pub fn phone_decide_pipelines_on(&self, ws: &str) -> bool {
        self.store.lock().unwrap().notes(ws).is_some_and(decide_pipelines)
    }

    /// Step 11 for `decide` (and each batch item): the item is pending in this workspace,
    /// at hash_v 2 or later, and the signed hash is its current one (or, for a revision,
    /// the revision's, recomputed now). A revision must be this client's own (S6).
    pub fn v1_decide_check(&self, w: &V1Ws, c: &Client, item_id: &str, decision: &str, revision: &str, signed_hash: &str) -> Result<DecidePlan, Err1> {
        let st = self.store.lock().unwrap();
        let i = st.queue.iter().find(|i| i.id == item_id && same_path(&i.workspace, &w.path)).ok_or_else(|| err(404, "no_item", "no such item in this workspace"))?;
        if i.status != "pending" {
            return Err(err(409, "not_pending", format!("the item is already {}", i.status)));
        }
        old_hash_version(i)?;
        if super::v1b_app::queue_item_too_large(i) {
            return Err(super::v1b_app::item_too_large());
        }
        let (hash, payload) = if revision.is_empty() {
            (crate::queue::content_hash(i), None)
        } else {
            let r = i.revisions.iter().find(|r| r.id == revision).ok_or_else(|| err(404, "no_revision", "no such revision of this item"))?;
            if r.created_by != format!("client:{}", c.id) && r.created_by != "window" {
                return Err(err(409, "foreign_revision", "that revision wasn't made by this client: only your own revisions can be approved here"));
            }
            (crate::queue::revision_hash(i, &r.payload), Some(r.payload.clone()))
        };
        if !ct_eq(hash.as_bytes(), signed_hash.as_bytes()) {
            return Err(stale("the item"));
        }
        if decision == "approve" && i.capacity.as_ref().is_some_and(|c| !c.ok) {
            return Err(err(409, "capacity_failed", "this item failed the capacity check: approve it in the Orchestrator window (it needs a second, explicit click)"));
        }
        let action = match (&payload, decision) {
            (Some(_), "approve") => "edit_approve",
            (_, "approve") => "approve",
            _ => "reject",
        };
        Ok(DecidePlan { action, payload: if action == "edit_approve" { payload } else { None }, hash })
    }

    /// Decide, through the same function as the window and the legacy route. The approval
    /// records the signed hash, so anything changed since is void.
    pub fn v1_decide_run(self: &Arc<Self>, by: &crate::api::By, item_id: &str, decision: &str, reason: &str, p: DecidePlan) -> Result<Value, Err1> {
        let _ = decision;
        self.queue_decide(item_id, p.action, reason, p.payload.as_deref(), false, by, Some(&p.hash)).map_err(|e| err(409, "decide_failed", e))?;
        let status = self.store.lock().unwrap().queue.iter().find(|i| i.id == item_id).map(|i| i.status.clone()).unwrap_or_default();
        Ok(json!({"ok": true, "item_id": item_id, "status": status, "signed_hash": p.hash, "by": by.name(), "via": by.via()}))
    }

    /// Step 11 for `revise`: the base hash is the item's current one.
    pub fn v1_revise_check(&self, w: &V1Ws, item_id: &str, base_hash: &str, payload: &str) -> Result<(), Err1> {
        if payload.trim().is_empty() {
            return Err(err(400, "bad_request", "payload is empty"));
        }
        if let Some(name) = crate::vault::contains_secret(payload) {
            return Err(err(400, "bad_request", format!("the payload contains the value of secret {name}")));
        }
        let st = self.store.lock().unwrap();
        let i = st.queue.iter().find(|i| i.id == item_id && same_path(&i.workspace, &w.path)).ok_or_else(|| err(404, "no_item", "no such item in this workspace"))?;
        if i.status != "pending" {
            return Err(err(409, "not_pending", format!("the item is already {}", i.status)));
        }
        old_hash_version(i)?;
        if super::v1b_app::queue_item_too_large(i) {
            return Err(super::v1b_app::item_too_large());
        }
        if !ct_eq(crate::queue::content_hash(i).as_bytes(), base_hash.as_bytes()) {
            return Err(stale("the item"));
        }
        Ok(())
    }

    /// Draft a revision owned by this client (only it, or the window, may approve it: S6).
    pub fn v1_revise_run(&self, by: &crate::api::By, c: &Client, w: &V1Ws, item_id: &str, payload: &str) -> Result<Value, Err1> {
        let (rev, original) = self.revision_add(&w.path, item_id, payload, &format!("client:{}", c.id)).map_err(Err1::from)?;
        self.audit(&w.path, &format!("REVISION {} of {item_id} drafted {} (original #{}, revision #{})", rev.id, by.words(), &original[..12], &rev.payload_hash[..12]));
        self.touch();
        Ok(json!({"ok": true, "item_id": item_id, "revision": rev.id, "payload": rev.payload, "payload_hash": rev.payload_hash, "original_payload_hash": original}))
    }

    /// Step 11 for `done`: the signed file list is the task's current one.
    pub fn v1_done_check(&self, w: &V1Ws, item_id: &str, files_hash: &str) -> Result<Vec<Value>, Err1> {
        let item = self.store.lock().unwrap().queue.iter().find(|i| i.id == item_id && same_path(&i.workspace, &w.path)).cloned().ok_or_else(|| err(404, "no_item", "no such item in this workspace"))?;
        if !crate::queue::is_manual(&item) || item.status != "approved" {
            return Err(err(409, "not_pending", "that isn't an approved manual task"));
        }
        if super::v1b_app::queue_item_too_large(&item) {
            return Err(super::v1b_app::item_too_large());
        }
        let files = self.manual_files(&item);
        if !ct_eq(crate::phone::files_hash(&files).as_bytes(), files_hash.as_bytes()) {
            return Err(stale("the task's files"));
        }
        Ok(files.iter().map(|(n, h)| json!({"name": n, "sha256": h})).collect())
    }

    /// Room in the client's 100 MB a day for `n` more bytes (429 otherwise).
    pub fn v1_inbox_room(&self, client: &str, n: usize) -> Result<(), Err1> {
        let m = inbox_day().lock().unwrap();
        let used = m.get(client).filter(|(d, _)| *d == today()).map_or(0, |(_, b)| *b);
        if used + n > V1_INBOX_DAY_MAX {
            let mut e = err(429, "rate_limited", "this client sent 100 MB to the inbox today: try again tomorrow");
            e.retry_after = Some(3600);
            return Err(e);
        }
        Ok(())
    }

    pub fn v1_inbox_run(self: &Arc<Self>, by: &crate::api::By, client: &str, w: &V1Ws, name: &str, bytes: &[u8]) -> Result<Value, Err1> {
        if w.kind != "business" {
            return Err(err(409, "bad_request", "the inbox is a business workspace's"));
        }
        {
            let mut m = inbox_day().lock().unwrap();
            let e = m.entry(client.to_string()).or_insert((today(), 0));
            if e.0 != today() {
                *e = (today(), 0);
            }
            e.1 += bytes.len();
        }
        let path = crate::inbox::save_file(&w.path, name, bytes, "your phone").map_err(|e| err(409, "bad_request", e))?;
        self.audit(&w.path, &format!("INBOX file {} ({} bytes) {}", crate::queue::safe_file_name(name), bytes.len(), by.words()));
        self.inbox_saved(&w.path, &path, "a file from your phone");
        Ok(json!({"ok": true, "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(), "via": by.via()}))
    }

    /// Step 11 for `need`, and what no intent may touch: permission prompts and agents'
    /// requests stay the window's, decisions and manual tasks have the queue routes. The
    /// signed entry kind and text hash (title, tldr, why) must be the entry's now (S1).
    #[allow(clippy::too_many_arguments)]
    pub fn v1_need_intent_check(&self, w: &V1Ws, id: &str, entry_kind: &str, entry_hash: &str, action: &str, until: Option<u64>, step: Option<u64>) -> Result<(), Err1> {
        let n = self.v1_need_view(w, id)?;
        let kind = n["kind"].as_str().unwrap_or("");
        if self.v1_is_permission(id) {
            return Err(err(403, "window_only", "permission prompts are answered in the window"));
        }
        if kind == "decision" || kind == "manual" || id.starts_with("queue:") || id.starts_with("manual:") {
            return Err(err(409, "use_queue_route", "decide or finish it with the queue routes"));
        }
        if kind == "message" || kind == "setting" || kind == "brain_tidy" {
            return Err(err(403, "window_only", "decide this on the desktop"));
        }
        let s = |k: &str| n[k].as_str().unwrap_or("").to_string();
        let text = crate::api::intents::entry_text(&s("title"), &s("tldr"), &s("why"));
        if kind != entry_kind || !ct_eq(sha256_hex(&text).as_bytes(), entry_hash.as_bytes()) {
            return Err(stale("the entry"));
        }
        if super::v1b_app::too_long_for_phone(&n) {
            return Err(super::v1b_app::too_long());
        }
        if action == "answer" && kind != "question" {
            return Err(err(409, "bad_request", "that entry isn't a question"));
        }
        if action == "snooze" && until.is_none() {
            return Err(err(400, "bad_request", "snooze needs until (a unix time)"));
        }
        if (action == "step" || action == "stuck") && step.is_none() {
            return Err(err(400, "bad_request", "step needs step"));
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn v1_need_intent_run(self: &Arc<Self>, by: &crate::api::By, w: &V1Ws, id: &str, action: &str, until: Option<u64>, step: Option<u64>, text: &str, answers: Value) -> Result<Value, Err1> {
        let fail = |e: String| err(409, "bad_request", e);
        let ws = Some(w.path.as_str());
        match action {
            "answer" => {
                let need = self.need_get(id).ok_or_else(|| err(404, "no_need", "no entry with that id"))?;
                let live = self.questions.lock().unwrap().contains_key(&need.ref_id);
                if live {
                    self.answer_via(&need.ref_id, answers, None).map_err(|e| err(409, "already_answered", e))?;
                } else {
                    self.need_user(by, "answer", id, ws, &json!({"answers": answers})).map_err(|e| err(409, "already_answered", e))?;
                }
                self.audit(&w.path, &format!("ANSWERED {id} {}", by.words()));
            }
            "pin" => self.need_user(by, "pin", id, ws, &json!({"pin": 1})).map_err(fail)?,
            "unpin" => self.need_user(by, "pin", id, ws, &json!({"pin": 0})).map_err(fail)?,
            "snooze" => self.need_user(by, "snooze", id, ws, &json!({"until": until})).map_err(fail)?,
            "unsnooze" => self.need_user(by, "unsnooze", id, ws, &json!({})).map_err(fail)?,
            "step" | "stuck" => self.need_user(by, action, id, ws, &json!({"step": step, "note": text})).map_err(fail)?,
            "done" | "dismiss" => self.need_user(by, action, id, ws, &json!({"note": text})).map_err(fail)?,
            _ => return Err(err(404, "not_found", "no such Needs you action")),
        }
        Ok(json!({"ok": true, "by": by.name(), "via": by.via()}))
    }

    /// A signed pause or resume of one workspace (§3.6): `by: "user"`. Resuming outbound
    /// while the app-wide kill switch is on splits it: every other business workspace
    /// stays paused on its own switch, and only this one resumes (S2).
    pub fn v1_control(self: &Arc<Self>, by: &crate::api::By, w: &V1Ws, action: &str, target: &str) -> Result<Value, Err1> {
        if w.kind != "business" {
            return Err(err(409, "bad_request", "only business workspaces can be paused"));
        }
        let paused = action == "pause";
        if !paused && target == "outbound" && self.outbound_paused_all() {
            let split: Vec<String> = {
                let mut st = self.store.lock().unwrap();
                st.outbound_paused_all = false;
                let mut split = vec![];
                for (p, n) in st.projects.iter_mut().filter(|(_, n)| n.kind == "business") {
                    n.outbound_paused = true;
                    split.push(p.clone());
                }
                st.save();
                split
            };
            // Every workspace whose switch this set says so, and who asked (not only the one
            // that resumes).
            for p in split {
                self.audit(&p, &format!("OUTBOUND (all workspaces) switch split into one per workspace: on here, so only {} resumes {}", w.name, by.words()));
            }
        }
        let fail = |e: String| err(409, "bad_request", e);
        let changed = if target == "outbound" { self.outbound_pause_core(by, &w.path, paused, true) } else { self.workspace_pause_core(by, &w.path, paused, true) }.map_err(fail)?;
        if changed {
            let title = match (target, paused) {
                ("outbound", true) => "Kill switch on (from your phone)",
                ("outbound", false) => "Outbound resumed (from your phone)",
                (_, true) => "Workspace paused (from your phone)",
                _ => "Workspace resumed (from your phone)",
            };
            self.notify(&w.path, "pause", title, "Signed on your paired phone.");
        }
        self.touch();
        Ok(json!({"ok": true, "target": target, "paused": paused, "by": by.name(), "via": by.via(), "changed": changed}))
    }
}
