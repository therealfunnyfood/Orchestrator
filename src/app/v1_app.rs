//! What a paired v1 client may do without a phone signature (design §3.3–3.7): stop, act
//! and chat. A client's message is recorded with `origin: "client:<fp>"` and shown "via
//! <name>"; it never gets "you" privileges, so it doesn't run in a paused business
//! workspace (B1), and a queued one stays held there (N1).

use super::*;
use crate::api::clients::Client;
use crate::api::v1::{err, Err1};

/// How many of a client's turn ids are remembered for `dup: true` (§4).
pub const TURN_MEMORY: usize = 200;

/// Needs you entries that need `decide` (a phone intent) to hide or answer (S6).
const ALERT_SOURCES: [&str; 6] = ["payment", "deadline", "deadline_risk", "usage_gate", "budget", "kill_switch"];

pub fn is_alert(priority: &str, kind: &str, source: &str) -> bool {
    priority == "urgent" || ALERT_SOURCES.iter().any(|s| *s == kind || *s == source || source.starts_with(&format!("{s}:")))
}

/// 8–64 of `[A-Za-z0-9_-]` (§4).
pub fn valid_turn_id(t: &str) -> bool {
    (8..=64).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn origin(c: &Client) -> String {
    format!("client:{}", c.fingerprint)
}

impl App {
    /// Send a client's message to thread `key` of workspace `ws` (its orchestrator when
    /// `key` is the workspace id). A repeated `turn_id` starts nothing and answers `dup`.
    #[allow(clippy::too_many_arguments)]
    pub fn v1_send(self: &Arc<Self>, c: &Client, ws: &V1Ws, key: &str, text: &str, turn_id: &str, attach: Vec<String>, queue: bool) -> Result<Value, Err1> {
        self.v1_send_as(c, ws, key, text, turn_id, attach, queue, false)
    }

    /// A phone-signed message (intent:chat): exactly the window's "you", so it runs in a
    /// paused business workspace (§1.2). Its turn id shares the client's dedup memory.
    #[allow(clippy::too_many_arguments)]
    pub fn v1_send_you(self: &Arc<Self>, _you: &crate::api::ClientProof<crate::api::auth::Chat>, c: &Client, ws: &V1Ws, key: &str, text: &str, turn_id: &str, attach: Vec<String>, queue: bool) -> Result<Value, Err1> {
        self.v1_send_as(c, ws, key, text, turn_id, attach, queue, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn v1_send_as(self: &Arc<Self>, c: &Client, ws: &V1Ws, key: &str, text: &str, turn_id: &str, attach: Vec<String>, queue: bool, you: bool) -> Result<Value, Err1> {
        let text = text.trim();
        if text.is_empty() {
            return Err(err(400, "bad_request", "empty message"));
        }
        if !valid_turn_id(turn_id) {
            return Err(err(400, "bad_request", "turn_id must be 8-64 of A-Z a-z 0-9 _ -"));
        }
        {
            let mut turns = self.v1.turns.lock().unwrap();
            let q = turns.entry(c.id.clone()).or_default();
            if let Some((_, k)) = q.iter().find(|(t, _)| t == turn_id) {
                let k = k.clone();
                drop(turns);
                return Ok(json!({"dup": true, "turn_id": turn_id, "thread_key": k, "mid": self.v1_mid_of_turn(&k, turn_id)}));
            }
            q.push_back((turn_id.to_string(), key.to_string()));
            while q.len() > TURN_MEMORY {
                q.pop_front();
            }
        }
        if key == ws.id {
            self.claim_orchestrator(&ws.path);
        }
        let msg = if you {
            Queued { text: text.into(), sender: "you".into(), attach, turn_id: Some(turn_id.into()), ..Default::default() }
        } else {
            Queued { text: text.into(), sender: origin(c), attach, via: Some(c.name.clone()), turn_id: Some(turn_id.into()), ..Default::default() }
        };
        // Paused: a client's message is held (never injected into the user's own running
        // turn either); the user's own runs.
        let held = !you && self.is_paused(&ws.path);
        let delivery = self.deliver(key, msg, !queue && !held);
        let delivery = if held { "held" } else { delivery };
        Ok(json!({"dup": false, "turn_id": turn_id, "thread_key": key, "delivery": delivery, "held": held, "mid": self.v1_mid_of_turn(key, turn_id)}))
    }

    /// The mid of the stored user message with this turn id (the last 200), if stored yet.
    fn v1_mid_of_turn(&self, key: &str, turn_id: &str) -> Option<u64> {
        let p = self.hub.page(key, None, None, 200);
        p.messages.iter().rev().find(|m| m["kind"] == "user" && m["turn_id"] == turn_id).and_then(|m| m["mid"].as_u64())
    }

    /// Edit the client's own message `mid` (the conversation branches before it). Refused
    /// when anyone else (the user, another client) wrote after it, since the branch would
    /// wipe their turns; the running turn is stopped only if it's one of this client's.
    pub fn v1_edit(self: &Arc<Self>, c: &Client, key: &str, mid: u64, text: &str) -> Result<Value, Err1> {
        self.v1_edit_as(c, key, mid, text, false)
    }

    /// A phone-signed edit (intent:chat_op `edit`): of this client's own "you" message.
    pub fn v1_edit_you(self: &Arc<Self>, _you: &crate::api::ClientProof<crate::api::auth::Chat>, c: &Client, key: &str, mid: u64, text: &str) -> Result<Value, Err1> {
        self.v1_edit_as(c, key, mid, text, true)
    }

    /// `you`: the message is one this client sent as "you" (a signed `chat`), else one it
    /// sent "via". Either way only its own, and only if nobody else wrote after it.
    fn v1_edit_as(self: &Arc<Self>, c: &Client, key: &str, mid: u64, text: &str, you: bool) -> Result<Value, Err1> {
        let text = text.trim();
        if text.is_empty() {
            return Err(err(400, "bad_request", "empty message"));
        }
        let o = origin(c);
        let own = |m: &Value| if you { self.v1_own_you(c, key, m) } else { m["sender"].as_str() == Some(o.as_str()) };
        let p = self.hub.page(key, Some(mid.saturating_sub(1)), None, 1);
        let m = p.messages.into_iter().find(|m| m["mid"].as_u64() == Some(mid) && m["kind"] == "user" && own(m))
            .ok_or_else(|| err(404, "no_item", "no message of this client's with that mid"))?;
        let ts = m["ts"].as_f64().ok_or_else(|| err(404, "no_item", "that message has no time stamp"))?;
        let others_later = self.hub.history(key, 100_000).iter().any(|e| {
            e.get("kind").and_then(Value::as_str) == Some("user")
                && e.get("ts").and_then(Value::as_f64).is_some_and(|t| t > ts + 1e-6)
                && !own(e)
        });
        if others_later {
            return Err(err(409, "not_latest", "someone else wrote after this message: editing it would wipe their turns"));
        }
        let own_turn = self.hub.current_turn(key).is_some_and(|t| {
            m["turn_id"].as_str() == Some(t.as_str()) || self.v1.turns.lock().unwrap().get(&c.id).is_some_and(|q| q.iter().any(|(x, k)| *x == t && k == key))
        });
        self.edit_message_opts(key, ts, text, own_turn).map_err(|e| err(409, "bad_request", e))?;
        Ok(json!({"ok": true, "mid": mid, "stopped": own_turn, "held": self.is_paused(&self.ws_of(key))}))
    }

    /// The client's own queued messages on `key`.
    pub fn v1_queued(&self, c: &Client, key: &str) -> Vec<Value> {
        let o = origin(c);
        self.queues.lock().unwrap().get(key).map(|q| {
            q.iter().filter(|m| m.sender == o).map(|m| json!({"id": m.id, "text": m.text, "attachments": m.attach, "turn_id": m.turn_id, "edit": m.fork.is_some()})).collect()
        }).unwrap_or_default()
    }

    fn v1_owns_queued(&self, c: &Client, key: &str, id: &str) -> bool {
        let o = origin(c);
        self.queues.lock().unwrap().get(key).is_some_and(|q| q.iter().any(|m| m.id == id && m.sender == o))
    }

    /// Run the client's queued message now. Held messages stay held while paused (N1).
    pub fn v1_queued_now(&self, c: &Client, ws: &V1Ws, key: &str, id: &str) -> Result<Value, Err1> {
        if !self.v1_owns_queued(c, key, id) {
            return Err(err(404, "no_item", "no queued message of this client's with that id"));
        }
        if self.is_paused(&ws.path) {
            return Err(err(409, "workspace_paused", "the workspace is paused: the message stays queued until the user resumes it"));
        }
        Ok(json!({"ok": self.send_now(key, id)}))
    }

    pub fn v1_queued_remove(&self, c: &Client, key: &str, id: &str) -> Result<Value, Err1> {
        if !self.v1_owns_queued(c, key, id) {
            return Err(err(404, "no_item", "no queued message of this client's with that id"));
        }
        Ok(json!({"ok": self.remove_queued(key, id)}))
    }

    /// Clear only this client's queued messages on `key`.
    pub fn v1_queued_clear(&self, c: &Client, key: &str) -> Value {
        let o = origin(c);
        let n = self.queues.lock().unwrap().get_mut(key).map_or(0, |q| {
            let before = q.len();
            q.retain(|m| m.sender != o);
            before - q.len()
        });
        self.touch();
        json!({"ok": true, "removed": n})
    }

    /// The open and snoozed Needs you entries of `ws`, as the window shows them.
    fn v1_open_needs(&self, ws: &V1Ws) -> Vec<Value> {
        let n = self.needs_json(&ws.path);
        n["open"].as_array().into_iter().chain(n["snoozed"].as_array()).flatten().cloned().collect()
    }

    /// One open or snoozed Needs you entry of `ws`.
    pub(super) fn v1_need_view(&self, ws: &V1Ws, id: &str) -> Result<Value, Err1> {
        self.v1_open_needs(ws).into_iter().find(|n| n["id"] == id).ok_or_else(|| err(404, "no_need", "no open entry with that id in this workspace"))
    }

    /// Is this entry a tool-permission or effort prompt (Allow, Always allow, Deny)?
    pub(super) fn v1_is_permission(&self, id: &str) -> bool {
        self.need_get(id).is_some_and(|n| n.permission)
    }

    /// Refuse what an unsigned client can't do to this entry: decisions and manual tasks
    /// have their own routes, alerts need a phone intent, and permission prompts, agents'
    /// cross-workspace messages and setting changes are the window's.
    pub(super) fn v1_need_check(&self, n: &Value) -> Result<(), Err1> {
        let (id, kind) = (n["id"].as_str().unwrap_or(""), n["kind"].as_str().unwrap_or(""));
        if self.v1_is_permission(id) {
            return Err(err(403, "window_only", "permission prompts are answered in the window"));
        }
        if kind == "decision" || kind == "manual" || id.starts_with("queue:") || id.starts_with("manual:") {
            return Err(err(409, "use_queue_route", "decide or finish it with the queue routes"));
        }
        if kind == "message" || kind == "setting" || kind == "brain_tidy" {
            return Err(err(403, "window_only", "decide this on the desktop"));
        }
        if is_alert(n["priority"].as_str().unwrap_or(""), kind, n["source"].as_str().unwrap_or("")) {
            return Err(err(401, "intent_required", "this is an alert entry: it needs a phone-signed intent"));
        }
        Ok(())
    }

    /// `POST …/needs/{id}/{action}` on a non-alert entry (act).
    pub fn v1_need(self: &Arc<Self>, by: &crate::api::By, ws: &V1Ws, id: &str, action: &str, body: &Value) -> Result<Value, Err1> {
        if !["pin", "unpin", "step", "stuck", "snooze", "unsnooze", "done", "dismiss"].contains(&action) {
            return Err(err(404, "not_found", "no such Needs you action"));
        }
        let n = self.v1_need_view(ws, id)?;
        self.v1_need_check(&n)?;
        let (action, body) = if action == "unpin" { ("pin", json!({"pin": 0})) } else { (action, body.clone()) };
        self.need_user(by, action, id, Some(&ws.path), &body).map_err(|e| err(409, "bad_request", e))?;
        Ok(json!({"ok": true}))
    }

    /// An agent's waiting questions in `ws` (the Needs you entries of kind question), each
    /// served whole (its hashed fields are never clipped; one too long for the phone is
    /// marked `too_long_for_phone`), then the waiting tool permission prompts (0.7.2b,
    /// `kind: "permission"`). Effort prompts stay the window's.
    pub fn v1_questions(&self, ws: &V1Ws) -> Vec<Value> {
        let mut out: Vec<Value> = self.v1_open_needs(ws).into_iter()
            .filter(|n| n["kind"] == "question" && n["status"] == "open" && !self.v1_is_permission(n["id"].as_str().unwrap_or("")))
            .map(|mut n| {
                super::v1b_app::mark_too_long(&mut n, &|s: &str| self.v1_scrub(s));
                n
            })
            .collect();
        out.extend(self.v1_permission_prompts(ws));
        out
    }

    /// Answer a question (by its Needs you id), recorded "via <client>".
    pub fn v1_answer(self: &Arc<Self>, by: &crate::api::By, c: &Client, ws: &V1Ws, id: &str, answers: Value) -> Result<Value, Err1> {
        let n = self.v1_need_view(ws, id)?;
        let need = self.need_get(id).ok_or_else(|| err(404, "no_need", "no entry with that id"))?;
        // Tool permission and effort prompts (Allow, Always allow): the window's only (B1).
        if need.permission {
            return Err(err(403, "window_only", "permission prompts are answered in the window"));
        }
        if n["kind"] != "question" {
            return Err(err(409, "bad_request", "that entry isn't a question"));
        }
        self.v1_need_check(&n)?;
        let live = self.questions.lock().unwrap().contains_key(&need.ref_id);
        if live {
            self.answer_via(&need.ref_id, answers, Some(&c.name)).map_err(|e| err(409, "already_answered", e))?;
        } else {
            self.need_user(by, "answer", id, Some(&ws.path), &json!({"answers": answers})).map_err(|e| err(409, "already_answered", e))?;
        }
        self.audit(&ws.path, &format!("ANSWERED {id} {}", by.words()));
        Ok(json!({"ok": true}))
    }

    /// `PUT …/pauses/{target}` `{paused: true}`: an unsigned client's pause is never the
    /// user's (S7), and pushes at most once per 10 minutes per workspace (0.6.8).
    pub fn v1_pause(self: &Arc<Self>, by: &crate::api::By, ws: &V1Ws, target: &str) -> Result<Value, Err1> {
        if !["outbound", "workspace"].contains(&target) {
            return Err(err(404, "not_found", "target must be outbound or workspace"));
        }
        if ws.kind != "business" {
            return Err(err(409, "bad_request", "only business workspaces can be paused"));
        }
        let push = {
            let mut st = self.store.lock().unwrap();
            let n = st.notes_mut(&ws.path);
            let ok = now() - n.unsigned_pause_push_at >= UNSIGNED_PAUSE_PUSH_S;
            if ok {
                n.unsigned_pause_push_at = now();
                st.save();
            }
            ok
        };
        let changed = if target == "outbound" { self.outbound_pause_core(by, &ws.path, true, push) } else { self.workspace_pause_core(by, &ws.path, true, push) }
            .map_err(|e| err(409, "bad_request", e))?;
        if changed && push {
            self.notify(&ws.path, "pause", if target == "outbound" { "Kill switch on (from an API client)" } else { "Workspace paused (from an API client)" }, &format!("Paused {}.", by.words()));
        }
        self.touch();
        Ok(json!({"ok": true, "target": target, "paused": true, "by": by.name(), "via": by.via(), "changed": changed}))
    }

    /// `PUT /kill-switch` `{on: true}`: only the client's granted business workspaces (S8),
    /// or every workspace for a `"*"` stop grant with `scope: "all"`.
    pub fn v1_kill_switch(self: &Arc<Self>, by: &crate::api::By, c: &Client, all: bool) -> Result<Value, Err1> {
        if all {
            if !c.grants.get("*").is_some_and(|s| s.iter().any(|x| x == "stop")) {
                return Err(err(403, "missing_scope", "scope all needs stop for every workspace (\"*\")"));
            }
            self.set_outbound_paused_all(by, true);
            return Ok(json!({"ok": true, "scope": "all", "by": by.name(), "via": by.via()}));
        }
        let mut done = vec![];
        for w in self.v1_workspaces().into_iter().filter(|w| w.kind == "business" && c.has(&w.id, "stop")) {
            self.v1_pause(by, &w, "outbound")?;
            done.push(w.id);
        }
        if done.is_empty() {
            return Err(err(403, "missing_scope", "this client holds stop in no business workspace"));
        }
        Ok(json!({"ok": true, "scope": "workspaces", "workspaces": done, "by": by.name(), "via": by.via()}))
    }
}

impl App {
    /// The longest value `v1_scrub` replaces (C5: what a stream holds back).
    pub fn v1_secret_max_len(&self) -> usize {
        let mcp = self.mcp_secrets.lock().unwrap().values().map(String::len).max().unwrap_or(0);
        crate::vault::max_len().max(mcp).max(self.token.len())
    }

    /// Text leaving v1 (replies and events): vault secrets, the shared token and every
    /// live MCP secret are redacted when sent, not only when stored (§3.9).
    pub fn v1_scrub(&self, text: &str) -> String {
        let mut out = crate::vault::redact(text);
        let mut secrets: Vec<String> = self.mcp_secrets.lock().unwrap().values().cloned().collect();
        secrets.push(self.token.clone());
        for s in secrets.iter().filter(|s| s.len() >= 16) {
            if out.contains(s.as_str()) {
                out = out.replace(s.as_str(), "[redacted]");
            }
        }
        out
    }
}

#[cfg(test)]
impl App {
    /// Put a message straight into `key`'s queue (no worker, so nothing runs).
    pub fn queue_for_test(&self, key: &str, sender: &str, text: &str) -> String {
        let id = format!("mtest{}", rand::random::<u32>());
        self.queues.lock().unwrap().entry(key.to_string()).or_default().push_back(Queued { id: id.clone(), text: text.into(), sender: sender.into(), ..Default::default() });
        id
    }

    /// Everything waiting for agent `key`: its queued messages and its inbox.
    pub fn agent_texts_for_test(&self, key: &str) -> Vec<String> {
        let mut out: Vec<String> = self.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| m.text.clone()).collect()).unwrap_or_default();
        out.extend(self.inbox.lock().unwrap().get(key).into_iter().flatten().map(|(_, t)| t.clone()));
        out
    }

    pub fn last_queued_attach_for_test(&self, key: &str) -> Vec<String> {
        self.queues.lock().unwrap().get(key).and_then(|q| q.back().map(|m| m.attach.clone())).unwrap_or_default()
    }

    pub fn queued_senders(&self, key: &str) -> Vec<String> {
        self.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| m.sender.clone()).collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A client's message is shown "via" its name and recorded with its origin; the
    /// agent reads who sent it (B1).
    #[test]
    fn client_messages_are_labelled_via() {
        let m = Queued { text: "hello".into(), sender: "client:AAAAA-BBBBB".into(), via: Some("Stream Deck".into()), turn_id: Some("turn-0001".into()), ..Default::default() };
        assert_eq!(m.agent_text(), "(via Stream Deck) hello");
        let ev = user_event(&m, json!({}));
        assert_eq!((ev["via"].as_str(), ev["origin"].as_str(), ev["turn_id"].as_str()), (Some("Stream Deck"), Some("client:AAAAA-BBBBB"), Some("turn-0001")));
        assert_ne!(ev["sender"], "you");
        let you = Queued { text: "hi".into(), sender: "you".into(), ..Default::default() };
        assert_eq!(you.agent_text(), "hi");
        assert!(user_event(&you, json!({})).get("via").is_none());
    }

    #[test]
    fn turn_ids_and_alerts() {
        assert!(valid_turn_id("abcd_123-X"));
        assert!(!valid_turn_id("short"));
        assert!(!valid_turn_id("has space in it"));
        assert!(!valid_turn_id(&"x".repeat(65)));
        assert!(is_alert("urgent", "action", "worker"));
        assert!(is_alert("normal", "action", "payment"));
        assert!(is_alert("normal", "budget", "x"));
        assert!(!is_alert("normal", "action", "worker-a"));
    }

    /// A revoke line survives a state.json edit, and an enrolment record planted inside
    /// another line's text (a setting request's reason) doesn't verify a client.
    #[test]
    fn enrolment_records_are_structural_and_revokes_stick() {
        let (app, ws, _) = crate::app::v1_test_app();
        let c = crate::api::clients::Client { id: "c_PLANT0001".into(), read_key: "k".into(), fingerprint: "AAAAA-BBBBB".into(), name: "x".into(), ..Default::default() };
        // Planted: the record text inside another app line.
        app.app_audit(&format!("SETTING_REQUEST why=\"{} name=\\\"x\\\" grants={{}}\"", c.enrolled_line()));
        app.store.lock().unwrap().clients.push(c.clone());
        app.clients_verify();
        assert!(app.store.lock().unwrap().clients[0].unverified, "a planted record verified a client");
        // A real record, but with other grants than the client now has: refused.
        app.app_audit(&format!("{} name=\"x\" grants={{\"*\":[\"read\"]}}", c.enrolled_line()));
        app.store.lock().unwrap().clients[0].grants = std::collections::BTreeMap::from([(orch_key(&ws), vec!["read".to_string()])]);
        app.clients_verify();
        assert!(app.store.lock().unwrap().clients[0].unverified, "grants aren't bound to the record");
        app.store.lock().unwrap().clients[0].grants = std::collections::BTreeMap::from([("*".to_string(), vec!["read".to_string()])]);
        app.clients_verify();
        assert!(!app.store.lock().unwrap().clients[0].unverified);
        // Revoked, then state.json "un-revoked": it's revoked again at startup.
        app.app_audit(&format!("CLIENT_REVOKED {} fp={} by=user", c.id, c.fingerprint));
        app.store.lock().unwrap().clients[0].revoked_at = None;
        app.clients_verify();
        assert!(app.store.lock().unwrap().clients[0].revoked_at.is_some());
    }
}
