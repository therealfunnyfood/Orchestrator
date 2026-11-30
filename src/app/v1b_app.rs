//! 0.7.2b on the app side (docs/api-design.md "0.7.2b: the phone gaps"): permission prompts
//! answered by a signed intent, the app-wide kill switch off (`kill_all`), and the "you"
//! chat writes other than a send (`chat_op`). As in v1_intents_app.rs, each has a view or
//! `_check` (run before the nonce is used up) and a `_run` (the window's own code path, as
//! the user).

use super::v1_intents_app::stale;
use super::*;
use crate::api::auth::ct_eq;
use crate::api::clients::Client;
use crate::api::intents;
use crate::api::v1::{err, Err1};
use crate::needs::Need;
use crate::phone::sha256_hex;

/// The most bytes of hashed text an entry may hold and still be answered from the phone
/// (the phone must see all of it, inside the 768 KiB response cap); over it, the entry is
/// listed `too_long_for_phone: true` and every intent on it gets 409 too_long_for_phone.
pub const PHONE_HASHED_MAX: usize = 512 * 1024;

/// A tool permission prompt while it waits: the tool, the window's preview of its input,
/// and whether that preview was clipped (from the length of the real input, never from the
/// preview's text).
#[derive(Clone, Debug)]
pub struct PermPrompt {
    pub tool: String,
    pub input: String,
    pub input_clipped: bool,
}

impl PermPrompt {
    /// Built when the prompt is raised, from the tool's real input.
    pub fn of(tool: &str, input: &Value) -> PermPrompt {
        let full = serde_json::to_string_pretty(input).unwrap_or_default();
        // Whether it was clipped is clip's own cut (never the preview's text, so
        // "…[n more chars]" typed into an input can't fake it either way).
        let (preview, clipped) = crate::events::clip_cut(&full);
        PermPrompt { tool: tool.into(), input: preview, input_clipped: clipped }
    }

    pub fn json(&self) -> Value {
        json!({"tool": self.tool, "input": self.input, "input_clipped": self.input_clipped})
    }

    fn from_json(v: &Value) -> Option<PermPrompt> {
        Some(PermPrompt { tool: v["tool"].as_str()?.into(), input: v["input"].as_str()?.into(), input_clipped: v["input_clipped"].as_bool()? })
    }
}

/// A permission prompt as checked for an intent.
pub struct PermView {
    ask_id: String,
    pub thread: String,
    pub tool: String,
    pub input: String,
    input_clipped: bool,
}

/// The bytes of a question's text fields (what `question_hash` covers).
fn question_bytes(qs: &[intents::TypedQuestion]) -> usize {
    qs.iter().map(|q| q.header.len() + q.question.len() + q.options.iter().map(|(l, d)| l.len() + d.len()).sum::<usize>()).sum()
}

/// Does an entry carry questions (anything but absent, `null` or `[]`)? Fail closed: a
/// malformed value counts as carrying them.
fn carries_questions(q: &Value) -> bool {
    !(q.is_null() || q.as_array().is_some_and(|a| a.is_empty()))
}

fn entry_bytes(n: &Value) -> usize {
    ["title", "tldr", "why"].iter().map(|k| n[*k].as_str().map_or(0, str::len)).sum()
}

pub(super) fn too_long() -> Err1 {
    err(409, "too_long_for_phone", "this entry is too long to show on the phone in full: answer it in the Orchestrator window")
}

/// Mark a listed Needs you entry the phone can't be shown whole (its hashed text is over
/// `PHONE_HASHED_MAX`). Every hashed field is served whole otherwise; a too-long entry's
/// strings over 8,000 bytes are clipped (`fields_clipped: true`, 0.7.2b caps), since the
/// phone can't answer it anyway and a page must stay under the response cap. `scrub` is
/// the app's `v1_scrub` (run before each cut).
pub fn mark_too_long(n: &mut Value, scrub: &dyn Fn(&str) -> String) {
    if too_long_for_phone(n) {
        n["too_long_for_phone"] = json!(true);
        if crate::events::clip_fields(n, scrub) {
            n["fields_clipped"] = json!(true);
        }
    }
}

/// The one rule for "too long for the phone": the entry text or its questions' text is
/// over `PHONE_HASHED_MAX`, or the whole entry as JSON is (0.7.2b caps: an entry served
/// whole must fit a page under the response cap). The list marks an entry by it, and every
/// intent on the entry (`chat_op` `answer` and `need_answer`, 0.7.2's `need`) refuses by it
/// (review-072b2 LOW).
pub fn too_long_for_phone(n: &Value) -> bool {
    let q = intents::typed_questions(&n["questions"]).map_or(0, |q| question_bytes(&q));
    entry_bytes(n) > PHONE_HASHED_MAX || q > PHONE_HASHED_MAX || n.to_string().len() > PHONE_HASHED_MAX
}

/// 0.7.2b caps: a queue item too large for the phone. Its payload is hashed, so it can't be
/// cut: an item whose stored object as JSON is over `PHONE_HASHED_MAX` is listed with
/// `too_large: true` (its long strings clipped, `fields_clipped: true`) and every intent on
/// it (`decide`, each `batch` item, `revise`, `done`) gives `409 too_long_for_phone`. The
/// list and the intents measure the same stored item, so they always agree.
pub fn queue_item_too_large(i: &crate::queue::QueueItem) -> bool {
    serde_json::to_vec(i).map_or(true, |v| v.len() > PHONE_HASHED_MAX)
}

pub(super) fn item_too_large() -> Err1 {
    err(409, "too_long_for_phone", "this item is too large to show on the phone in full: decide it in the Orchestrator window")
}

/// Mark the served queue items in `items` that are too large for the phone
/// (`queue_item_too_large`), clipping their strings over 8,000 bytes. `scrub` is the app's
/// `v1_scrub` (run before each cut).
pub fn mark_too_large_items(app: &App, ws: &str, items: &mut [Value], scrub: &dyn Fn(&str) -> String) {
    let big: std::collections::HashSet<String> = {
        let st = app.store.lock().unwrap();
        st.queue.iter().filter(|i| same_path(&i.workspace, ws) && queue_item_too_large(i)).map(|i| i.id.clone()).collect()
    };
    for v in items.iter_mut().filter(|v| v["id"].as_str().is_some_and(|id| big.contains(id))) {
        mark_too_large(v, scrub);
    }
}

/// `mark_too_large_items` for the one item an `item_created` event carries (review-072b2-s2b
/// MED 3): measured on the stored item, as the list and the intents measure it, or on the
/// event's own copy when the store no longer has it (fail closed).
pub fn mark_too_large_event_item(app: &App, v: &mut Value, scrub: &dyn Fn(&str) -> String) {
    let id = v.get("id").and_then(Value::as_str).unwrap_or("");
    let stored = app.store.lock().unwrap().queue.iter().find(|i| i.id == id).map(queue_item_too_large);
    if stored.unwrap_or_else(|| serde_json::to_vec(v).map_or(true, |b| b.len() > PHONE_HASHED_MAX)) {
        mark_too_large(v, scrub);
    }
}

fn mark_too_large(v: &mut Value, scrub: &dyn Fn(&str) -> String) {
    v["too_large"] = json!(true);
    if crate::events::clip_fields(v, scrub) {
        v["fields_clipped"] = json!(true);
    }
}

/// At most this many task-list items go to a v1 client, each `content` at most
/// `PLAN_ITEM_MAX` bytes (0.7.2b "Thread extras").
pub const PLAN_ITEMS_MAX: usize = 50;
pub const PLAN_ITEM_MAX: usize = 500;

/// A thread's task list as v1 serves it: `[{content, status}]`, the first `PLAN_ITEMS_MAX`
/// items, each `content` redacted and cut to `PLAN_ITEM_MAX` bytes with `…` (the agent
/// writes it: tainted). `status` is `pending`, `in_progress` or `completed`; anything else
/// is served as `pending`. Non-text content is the empty string. Nothing else of the item
/// goes out.
pub fn v1_plan(items: &Value) -> Value {
    use crate::vault::{redact_clip, Cut, Shape};
    let list = items.as_array().map(|a| a.as_slice()).unwrap_or_default();
    let out: Vec<Value> = list
        .iter()
        .take(PLAN_ITEMS_MAX)
        .map(|i| {
            let raw = i.get("content").and_then(Value::as_str).unwrap_or("");
            let content = match redact_clip(raw, Shape::AsIs, Cut::Bytes(PLAN_ITEM_MAX)) {
                (s, 0) => s,
                _ => format!("{}…", redact_clip(raw, Shape::AsIs, Cut::Bytes(PLAN_ITEM_MAX - '…'.len_utf8())).0),
            };
            let status = i.get("status").and_then(Value::as_str).filter(|s| matches!(*s, "pending" | "in_progress" | "completed")).unwrap_or("pending");
            json!({"content": content, "status": status})
        })
        .collect();
    json!(out)
}

impl App {
    /// The v1 name of transcript `key` in `w`: `orchestrator` for its orchestrator.
    fn v1_thread_name(w: &V1Ws, key: &str) -> String {
        if key == w.id { "orchestrator".into() } else { key.into() }
    }

    /// The stored prompt of a waiting question, if it's a tool permission prompt.
    pub(super) fn perm_prompt(&self, ask_id: &str) -> Option<(String, PermPrompt)> {
        let q = self.questions.lock().unwrap();
        let p = q.get(ask_id)?;
        Some((p.key.clone(), p.prompt.clone()?))
    }

    /// `GET …/questions`: the permission prompts waiting in `ws`, as
    /// `{id, thread, kind: "permission", tool, input, input_clipped}`.
    pub(super) fn v1_permission_prompts(&self, w: &V1Ws) -> Vec<Value> {
        let needs: Vec<Need> = self.store.lock().unwrap().needs.iter().filter(|n| n.status == "open" && n.permission && same_path(&n.workspace, &w.path)).cloned().collect();
        needs.into_iter().filter_map(|n| {
            let (key, p) = self.perm_prompt(&n.ref_id)?;
            Some(json!({"id": n.id, "thread": Self::v1_thread_name(w, &key), "kind": "permission", "tool": p.tool, "input": p.input, "input_clipped": p.input_clipped}))
        }).collect()
    }

    /// The prompt an intent answers (before the signature: its thread, tool and input are
    /// what the string is rebuilt from). Effort prompts stay the window's until 0.7.3.
    pub fn v1_permission_view(&self, w: &V1Ws, id: &str) -> Result<PermView, Err1> {
        self.v1_need_view(w, id)?;
        let need = self.need_get(id).ok_or_else(|| err(404, "no_need", "no entry with that id"))?;
        if !need.permission {
            return Err(err(409, "bad_request", "that entry isn't a permission prompt: answer it with …/answer"));
        }
        if !self.questions.lock().unwrap().contains_key(&need.ref_id) {
            return Err(err(409, "already_answered", "that prompt is no longer waiting"));
        }
        let (key, p) = self.perm_prompt(&need.ref_id).ok_or_else(|| err(403, "window_only", "effort prompts are answered in the window"))?;
        Ok(PermView { ask_id: need.ref_id, thread: Self::v1_thread_name(w, &key), tool: p.tool, input: p.input, input_clipped: p.input_clipped })
    }

    /// Step 11 for `permission`: the signed input hash is the stored preview's, and a
    /// clipped preview can be denied but never allowed (the user didn't see all of it).
    pub fn v1_permission_check(&self, v: &PermView, choice: &str, input_hash: &str) -> Result<(), Err1> {
        if !ct_eq(sha256_hex(&v.input).as_bytes(), input_hash.as_bytes()) {
            return Err(stale("the prompt's input"));
        }
        if choice == "allow" && v.input_clipped {
            return Err(err(409, "too_long_for_phone", "the tool's input was too long to show in full: allow it in the Orchestrator window (deny works here)"));
        }
        Ok(())
    }

    /// Answer the prompt through its own code path (`approve` reads the answer): Allow
    /// once, or Deny with the reason, which reaches the agent as "The user denied this
    /// action: <reason>". First answer wins.
    pub fn v1_permission_run(&self, by: &crate::api::By, w: &V1Ws, id: &str, v: &PermView, choice: &str, reason: &str) -> Result<Value, Err1> {
        let answers = if choice == "allow" { json!([{"selected": ["Allow"]}]) } else { json!([{"selected": ["Deny"], "other": reason}]) };
        self.answer_via(&v.ask_id, answers, None).map_err(|e| err(409, "already_answered", e))?;
        self.audit(&w.path, &format!("PERMISSION {} {id} tool {} {}", if choice == "allow" { "ALLOWED" } else { "DENIED" }, v.tool, by.words()));
        Ok(json!({"ok": true, "choice": choice, "by": by.name(), "via": by.via()}))
    }

    // ---- the kill switch off (app-wide) ----

    /// The business workspaces whose outbound would run again if the app-wide kill switch
    /// went off now: not paused on their own switch, and with phone decisions on (the
    /// others get their own pause first). Empty while the switch is off. (id, name).
    fn kill_resumes(st: &Store) -> Vec<(String, String)> {
        if !st.outbound_paused_all {
            return vec![];
        }
        st.projects.iter().filter(|(_, n)| n.kind == "business" && !n.outbound_paused && n.phone_decide)
            .map(|(p, _)| (orch_key(p), Path::new(p).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))
            .collect()
    }

    /// `GET /kill-switch`: `{on, by, via, resumes: [{ws, name}]}`.
    pub fn v1_kill_view(&self) -> Value {
        let st = self.store.lock().unwrap();
        let resumes: Vec<Value> = Self::kill_resumes(&st).into_iter().map(|(ws, name)| json!({"ws": ws, "name": name})).collect();
        let on = st.outbound_paused_all;
        json!({"on": on, "by": if on { json!(st.outbound_paused_all_by) } else { Value::Null }, "via": if on { json!(st.outbound_paused_all_via) } else { Value::Null }, "resumes": resumes})
    }

    /// The hash the phone signs: the resuming workspace ids, sorted, joined by `\n`.
    pub fn v1_kill_resumes_hash(&self) -> String {
        let ids: Vec<String> = Self::kill_resumes(&self.store.lock().unwrap()).into_iter().map(|(id, _)| id).collect();
        intents::kill_all_parts(&ids).remove(0)
    }

    /// Step 11 for `kill_all`.
    pub fn v1_kill_all_check(&self, resumes_hash: &str) -> Result<(), Err1> {
        if !ct_eq(self.v1_kill_resumes_hash().as_bytes(), resumes_hash.as_bytes()) {
            return Err(stale("the set of workspaces that would resume"));
        }
        Ok(())
    }

    /// Clear `outbound_paused_all` only. In the same write, a business workspace with
    /// phone decisions off gets its own outbound pause first, so it stays stopped. The set
    /// is checked again under the lock: if it moved since step 11, nothing changes.
    pub fn v1_kill_all_run(&self, by: &crate::api::By, resumes_hash: &str) -> Result<Value, Err1> {
        let (was, held, resumed, all_business) = {
            let mut st = self.store.lock().unwrap();
            let ids: Vec<String> = Self::kill_resumes(&st).into_iter().map(|(id, _)| id).collect();
            if !ct_eq(intents::kill_all_parts(&ids)[0].as_bytes(), resumes_hash.as_bytes()) {
                return Err(stale("the set of workspaces that would resume"));
            }
            let was = st.outbound_paused_all;
            let mut held = vec![];
            if was {
                for (p, n) in st.projects.iter_mut().filter(|(_, n)| n.kind == "business" && !n.outbound_paused && !n.phone_decide) {
                    n.outbound_paused = true;
                    held.push(p.clone());
                }
            }
            st.outbound_paused_all = false;
            st.save();
            let resumed: Vec<String> = if was { st.projects.iter().filter(|(_, n)| n.kind == "business" && !n.outbound_paused).map(|(p, _)| p.clone()).collect() } else { vec![] };
            let all: Vec<String> = st.projects.iter().filter(|(_, n)| n.kind == "business").map(|(p, _)| p.clone()).collect();
            (was, held, resumed, all)
        };
        for p in &held {
            self.audit(p, &format!("OUTBOUND PAUSED here (phone decisions are off) before the kill switch went off {}", by.words()));
        }
        if was {
            for p in &all_business {
                self.audit(p, &format!("OUTBOUND RESUMED (all workspaces) {}", by.words()));
            }
        }
        for p in &resumed {
            self.pause_events(p, "outbound", false, by.name(), &by.via(), "all", true);
        }
        self.touch();
        Ok(json!({"ok": true, "on": false, "resumed": resumed.iter().map(|p| orch_key(p)).collect::<Vec<_>>(), "held": held.iter().map(|p| orch_key(p)).collect::<Vec<_>>(), "by": by.name(), "via": by.via()}))
    }

    // ---- "you" chat writes (chat_op) ----

    /// A thread's `thread_epoch` now (the `edit` subject).
    pub fn v1_epoch(&self, key: &str) -> String {
        self.hub.page(key, None, None, 1).epoch
    }

    /// An ordinary agent question that "you" may answer from the phone, and its
    /// `question_hash` (the `answer` subject). Permission and effort prompts, setting
    /// requests, cross-workspace messages and alerts are refused (window_only or
    /// intent_required), as is a question with fields the phone can't show as text.
    pub fn v1_question_subject(&self, w: &V1Ws, id: &str) -> Result<String, Err1> {
        let n = self.v1_need_view(w, id)?;
        // Permission and effort prompts (window_only), alerts, decisions, requests.
        self.v1_need_check(&n)?;
        if n["kind"] != "question" {
            return Err(err(409, "bad_request", "that entry isn't a question"));
        }
        let need = self.need_get(id).ok_or_else(|| err(404, "no_need", "no entry with that id"))?;
        let qs = intents::typed_questions(&need.questions).ok_or_else(|| err(403, "window_only", "this question has fields the phone can't show: answer it in the window"))?;
        if too_long_for_phone(&n) {
            return Err(too_long());
        }
        Ok(intents::question_hash(&qs))
    }

    /// A non-alert entry "you" may answer from the phone (`need_answer`), and its entry
    /// text hash (the subject). An entry that carries questions is refused: the entry text
    /// doesn't bind its options, so it's answered on `/questions/{id}/answer`, where
    /// `question_hash` does (review-072b2 MED 2, the orchestrator's decision).
    pub fn v1_need_answer_subject(&self, w: &V1Ws, id: &str) -> Result<String, Err1> {
        let n = self.v1_need_view(w, id)?;
        self.v1_need_check(&n)?;
        if n["kind"] != "question" {
            return Err(err(409, "bad_request", "that entry isn't a question"));
        }
        let need = self.need_get(id).ok_or_else(|| err(404, "no_need", "no entry with that id"))?;
        if carries_questions(&need.questions) {
            return Err(err(409, "use_questions_route", "this entry carries questions: answer it with POST …/questions/{id}/answer (question_hash binds its options)"));
        }
        if too_long_for_phone(&n) {
            return Err(too_long());
        }
        let s = |k: &str| n[k].as_str().unwrap_or("").to_string();
        Ok(sha256_hex(&intents::entry_text(&s("title"), &s("tldr"), &s("why"))))
    }

    /// Is entry `id` of `w` an alert (it needs the `need` kind; any other entry `chat_op`)?
    pub fn v1_need_is_alert(&self, w: &V1Ws, id: &str) -> Result<bool, Err1> {
        let n = self.v1_need_view(w, id)?;
        Ok(super::v1_app::is_alert(n["priority"].as_str().unwrap_or(""), n["kind"].as_str().unwrap_or(""), n["source"].as_str().unwrap_or("")))
    }

    /// Answer a question as the user (no "via"): the window's own path.
    pub fn v1_answer_you(self: &Arc<Self>, you: &crate::api::ClientProof<crate::api::auth::Chat>, w: &V1Ws, id: &str, answers: Value) -> Result<Value, Err1> {
        use crate::api::Actor;
        let need = self.need_get(id).ok_or_else(|| err(404, "no_need", "no entry with that id"))?;
        let live = self.questions.lock().unwrap().contains_key(&need.ref_id);
        if live {
            self.answer_via(&need.ref_id, answers, None).map_err(|e| err(409, "already_answered", e))?;
        } else {
            self.need_answer_in(you, id, Some(&w.path), answers).map_err(|e| err(409, "already_answered", e))?;
        }
        // `Actor::` explicitly: the proof's own `name()` is the client's name.
        self.audit(&w.path, &format!("ANSWERED {id} {}", Actor::words(you)));
        Ok(json!({"ok": true, "by": Actor::name(you), "via": Actor::via(you)}))
    }

    /// The handoff, as the window's: a request-auth one is held in a paused business
    /// workspace (it starts a turn); a signed one runs there, like any "you" message.
    pub fn v1_handoff(self: &Arc<Self>, w: &V1Ws, key: &str, you: Option<&crate::api::ClientProof<crate::api::auth::Chat>>) -> Result<Value, Err1> {
        if you.is_none() && self.is_paused(&w.path) {
            return Err(err(409, "workspace_paused", "this workspace is paused: a handoff starts a turn, so it needs the window or a phone-signed intent"));
        }
        // A signed handoff is the user's: it runs in a paused workspace (and so does the
        // resume turn after it), as the window's "you" message does.
        let delivery = self.handoff_as(key, you.is_some()).map_err(|e| err(409, "bad_request", e))?;
        Ok(json!({"ok": true, "delivery": delivery}))
    }

    /// Is message `m` (a stored user message) this client's own "you" message: sent by
    /// this client with a signed `chat` (its turn id is in the client's memory for `key`)?
    pub(super) fn v1_own_you(&self, c: &Client, key: &str, m: &Value) -> bool {
        m["sender"].as_str() == Some("you")
            && m["turn_id"].as_str().is_some_and(|t| self.v1.turns.lock().unwrap().get(&c.id).is_some_and(|q| q.iter().any(|(x, k)| x == t && k == key)))
    }
}

impl App {
    /// The roles of the messages still queued on `key` (tests).
    #[cfg(test)]
    pub fn queued_roles_for_test(&self, key: &str) -> Vec<String> {
        self.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| m.role().to_string()).collect()).unwrap_or_default()
    }

    /// A stored Needs you entry (tests).
    #[cfg(test)]
    pub fn need_get_for_test(&self, id: &str) -> Need {
        self.need_get(id).expect("an entry")
    }
}

pub(super) fn prompt_of_extra(extra: &Value) -> Option<PermPrompt> {
    extra.get("permission").and_then(PermPrompt::from_json)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// clip_cut is clip, plus whether it cut: a preview one byte over the limit is clipped.
    #[test]
    fn preview_limit_matches_clip() {
        let at = "a".repeat(crate::events::MAX_FIELD);
        assert_eq!(crate::events::clip_cut(&at), (at.clone(), false));
        let over = format!("{at}b");
        let (p, cut) = crate::events::clip_cut(&over);
        assert!(cut && p == crate::events::clip(&over) && p != over);
    }

    /// `input_clipped` comes from the real input's length, never from the preview's text.
    #[test]
    fn input_clipped_is_from_the_real_length() {
        let fake = PermPrompt::of("Bash", &json!({"command": "echo hi\n…[999 more chars]"}));
        assert!(!fake.input_clipped && fake.input.contains("more chars"));
        let long = PermPrompt::of("Bash", &json!({"command": "x".repeat(9000)}));
        assert!(long.input_clipped);
        // The preview is redacted, then cut: a short secret whose tag is longer pushes a
        // raw input under the limit over it, and that preview is clipped.
        {
            let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
            crate::vault::tests::add_secret("PERMISSION_PREVIEW_LONG_TAG_NAME", "q7Zx9Wv");
            let input = json!("q7Zx9Wv ".repeat(900));
            assert!(serde_json::to_string_pretty(&input).unwrap().len() <= crate::events::MAX_FIELD);
            let p = PermPrompt::of("Bash", &input);
            assert!(p.input.contains("more chars]") && p.input_clipped, "a clipped preview is flagged clipped");
            assert!(!p.input.contains("q7Zx9Wv"));
        }
        let edge = PermPrompt::of("Bash", &json!("y".repeat(crate::events::MAX_FIELD - 2)));
        assert_eq!(edge.input.len(), crate::events::MAX_FIELD);
        assert!(!edge.input_clipped);
    }
}
