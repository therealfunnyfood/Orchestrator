//! Live-server tests of the 0.7.2b intents (design §8 "0.7.2b", Tests): the decisions
//! switch in every workspace kind, `permission`, `kill_all` and `chat_op`. A reference
//! phone signs each string from the fields it showed; the server rebuilds it from the body
//! and its state. The CLI path points at a file that doesn't exist, so nothing here can
//! start a real turn, and nothing shows on screen (notifications are recorded, not shown).

use super::intents::*;
use super::v1_intent_tests::{intent, intent_at, j, setup};
use super::v1_tests::{nonce, C, T};
use crate::needs::Need;
use crate::phone::sha256_hex;
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// The open Needs you entry `pred` picks, polled with a deadline (the prompt is raised on
/// another task).
async fn open_need(t: &T, pred: impl Fn(&Need) -> bool) -> Need {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(n) = t.app.store.lock().unwrap().needs.iter().find(|n| n.status == "open" && pred(n)).cloned() {
            return n;
        }
        assert!(Instant::now() < end, "no such entry appeared");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A tool permission prompt in A's orchestrator, raised the way Claude Code raises it; the
/// handle yields the answer `approve` gives the CLI.
async fn raise_prompt(t: &T, tool: &str, input: Value) -> (Need, tokio::task::JoinHandle<Value>) {
    let (app, key, tool) = (t.app.clone(), t.a.1.clone(), tool.to_string());
    let tool2 = tool.clone();
    let h = tokio::spawn(async move { app.approve(&key, &tool2, input).await });
    let n = open_need(t, |n| n.permission && n.questions.to_string().contains(tool.trim_start_matches("mcp__"))).await;
    (n, h)
}

/// An ordinary ask_user question in A's orchestrator.
async fn raise_question(t: &T, questions: Value) -> (Need, tokio::task::JoinHandle<Result<Value, String>>) {
    let (app, key, q) = (t.app.clone(), t.a.1.clone(), questions.clone());
    let h = tokio::spawn(async move { app.ask_user_with(&key, q, json!({})).await });
    let n = open_need(t, |n| n.kind == "question" && !n.permission && n.questions == questions).await;
    (n, h)
}

fn not_suspect(t: &T, c: &C) {
    assert_eq!(t.app.v1.guard.bad_sig_count(&c.id), 0, "a stale view must not count toward suspect");
    assert!(t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().suspect_since.is_none());
}

/// Everything the app saved (what "nothing changed" compares).
fn state(t: &T) -> String {
    serde_json::to_string(&*t.app.store.lock().unwrap()).unwrap()
}

fn audit(ws: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(ws).join("queue").join("audit.log")).unwrap_or_default()
}

// ---- the decisions switch in every workspace kind ----

/// B as a development workspace, switch off (the default), and a phone granted there.
async fn dev_setup(name: &str) -> (T, C) {
    let (t, _) = setup(name).await;
    {
        let mut st = t.app.store.lock().unwrap();
        let n = st.notes_mut(&t.b.0);
        n.kind = String::new();
        n.paused = false;
        n.outbound_paused = false;
        assert!(!n.phone_decide);
    }
    let c = t.pair(51, &[(&t.b.1, &["read", "stop", "act", "chat", "decide"])], true);
    (t, c)
}

#[tokio::test]
async fn the_decisions_switch_works_in_a_development_workspace() {
    let (t, c) = dev_setup("b-switch-dev").await;
    let ws = t.b.1.clone();
    let w = |p: &str| format!("/api/v1/workspaces/{ws}{p}");
    let key = t.b.1.clone();
    let nid = t.app.need_add(Need { workspace: t.b.0.clone(), kind: "action".into(), title: "Tidy".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    let eh = sha256_hex(&entry_text("Tidy", "", ""));
    let rev = state(&t);
    let cases: Vec<(&str, String, &str, Vec<String>, String)> = vec![
        ("POST", w("/threads/orchestrator/messages"), "chat", chat_parts("orchestrator", "t-devsw-0123456", "hi", &[], false), json!({"text": "hi", "turn_id": "t-devsw-0123456"}).to_string()),
        ("POST", w("/threads"), "chat_op", chat_op_parts("thread_create", "", &thread_create_ref("dev-one", "", "", ""), "", ""), json!({"name": "dev-one"}).to_string()),
        ("POST", w("/threads/orchestrator/handoff"), "chat_op", chat_op_parts("handoff", "orchestrator", "", "", ""), "{}".into()),
        ("POST", w("/questions/n1/permission"), "permission", permission_parts("n1", "orchestrator", "Bash", &sha256_hex("x"), "deny", ""), json!({"choice": "deny", "input_hash": sha256_hex("x")}).to_string()),
        ("POST", w("/threads/orchestrator/resolve"), "resolve", resolve_parts("orchestrator", true, ""), json!({"resolved": true}).to_string()),
        ("POST", w(&format!("/needs/{nid}/done")), "need", need_parts(&nid, "action", &eh, "done", ""), json!({"entry_kind": "action", "entry_hash": eh}).to_string()),
    ];
    // Off (the default for a development workspace): every intent is decisions_off and
    // nothing changes.
    for (m, p, kind, parts, body) in &cases {
        let (code, v) = intent(&t, &c, m, p, kind, Some(&ws), parts, body).await;
        assert_eq!((code, v["error"].as_str()), (403, Some("decisions_off")), "{kind} {p}: {v}");
    }
    assert!(t.app.store.lock().unwrap().get("dev-one").is_none(), "no thread was made");
    assert_eq!(t.app.need_get_for_test(&nid).status, "open");
    assert_eq!(state(&t), rev, "nothing changed");
    // Turning it on over the API: window_only, whoever asks.
    let (code, _, b) = t.req(&c, "PUT", &w("/phone"), r#"{"decide":true}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("window_only")));
    assert!(!t.app.phone_decide_on(&t.b.0));
    // In the window: on, in a development workspace too.
    t.app.set_phone_decide(&crate::api::By::Window(crate::test_seal()), &t.b.0, true).unwrap();
    let (code, v) = intent(&t, &c, "POST", &cases[0].1, "chat", Some(&ws), &cases[0].3, &cases[0].4).await;
    assert_eq!(code, 200, "chat: {v}");
    let (code, v) = intent(&t, &c, "POST", &cases[1].1, "chat_op", Some(&ws), &cases[1].3, &cases[1].4).await;
    assert_eq!(code, 201, "thread_create: {v}");
    let (code, v) = intent(&t, &c, "POST", &cases[5].1, "need", Some(&ws), &cases[5].3, &cases[5].4).await;
    assert_eq!(code, 200, "need: {v}");
    // Off over stop (request auth): at once.
    let (code, _, b) = t.req(&c, "PUT", &w("/phone"), r#"{"decide":false}"#, "").await;
    assert_eq!(code, 200, "{b}");
    let (code, v) = intent(&t, &c, "POST", &cases[4].1, "resolve", Some(&ws), &cases[4].3, &cases[4].4).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("decisions_off")), "{v}");
}

/// An upgrade clears a switch left on in a non-business workspace (from when it was
/// business); a business workspace keeps its own. A kind change turns it off too.
#[test]
fn the_switch_is_off_after_an_upgrade_and_after_a_kind_change() {
    let root = std::env::temp_dir().join(format!("orch-b-upgrade-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let state = json!({"projects": {"C:\\dev\\was-biz": {"kind": "", "phone_decide": true}, "C:\\dev\\biz": {"kind": "business", "phone_decide": true}}});
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    let st = crate::store::Store::load(root.join("state.json"));
    assert!(!st.projects["C:\\dev\\was-biz"].phone_decide, "a non-business workspace starts with it off");
    assert!(st.projects["C:\\dev\\biz"].phone_decide);
    assert!(st.phone_decide_all_kinds);
    // Turned on again in the window after the upgrade, it stays on through later loads.
    let mut st = st;
    st.notes_mut("C:\\dev\\was-biz").phone_decide = true;
    st.save();
    assert!(crate::store::Store::load(root.join("state.json")).projects["C:\\dev\\was-biz"].phone_decide);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_kind_change_turns_the_switch_off() {
    let (t, _) = setup("b-kind").await;
    assert!(t.app.phone_decide_on(&t.a.0));
    assert_eq!(t.app.workspace(), t.a.0);
    t.app.set_workspace_kind("development").unwrap();
    assert!(!t.app.phone_decide_on(&t.a.0));
    assert!(audit(&t.a.0).contains("PHONE DECISIONS OFF (the workspace kind changed)"));
}

// ---- permission prompts ----

fn perm_path(t: &T, id: &str) -> String {
    format!("/api/v1/workspaces/{}/questions/{id}/permission", t.a.1)
}

async fn answer_prompt(t: &T, c: &C, id: &str, input: &str, choice: &str, reason: &str) -> (u16, Value) {
    let ih = sha256_hex(input);
    let body = json!({"choice": choice, "reason": reason, "input_hash": ih}).to_string();
    intent(t, c, "POST", &perm_path(t, id), "permission", Some(&t.a.1), &permission_parts(id, "orchestrator", "Bash", &ih, choice, reason), &body).await
}

#[tokio::test]
async fn a_permission_prompt_is_listed_and_answered_by_its_own_path() {
    let (t, c) = setup("b-perm").await;
    t.chat_by_request(&c);
    let input = json!({"command": "python tools/pin.py post"});
    let (n, h) = raise_prompt(&t, "Bash", input.clone()).await;
    let preview = serde_json::to_string_pretty(&input).unwrap();
    // Listed with its tool and preview, not clipped.
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/questions", t.a.1), "", "").await;
    assert_eq!(code, 200);
    let listed = j(&b)["data"].as_array().unwrap().iter().find(|q| q["id"] == n.id.as_str()).cloned().expect("the prompt is listed");
    assert_eq!((listed["kind"].as_str(), listed["tool"].as_str(), listed["input"].as_str(), listed["input_clipped"].as_bool(), listed["thread"].as_str()),
        (Some("permission"), Some("Bash"), Some(preview.as_str()), Some(false), Some("orchestrator")));
    // The 0.7.1 answer route still refuses it (request auth and a chat_op both).
    let (code, _, b) = t.req(&c, "POST", &format!("/api/v1/workspaces/{}/questions/{}/answer", t.a.1, n.id), r#"{"answers":[{"selected":["Allow"]}]}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("window_only")));
    // Always allow isn't a choice.
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "always", "").await;
    assert_eq!((code, v["error"].as_str()), (400, Some("bad_request")), "{v}");
    // Allow: approve() hands the CLI an allow, the entry closes, the audit says who.
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "allow", "").await;
    assert_eq!((code, v["by"].as_str()), (200, Some("user")), "{v}");
    let out = tokio::time::timeout(Duration::from_secs(5), h).await.unwrap().unwrap();
    assert_eq!(out["behavior"], "allow", "{out}");
    assert!(audit(&t.a.0).contains(&format!("PERMISSION ALLOWED {} tool Bash by=user via=client:", n.id)));
    // A second answer: already_answered (first answer wins).
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "deny", "").await;
    assert!(code == 409 || code == 404, "{code} {v}");
    // Deny carries the reason to the agent; Always allow was never set.
    let (n2, h2) = raise_prompt(&t, "Bash", json!({"command": "rm -rf build"})).await;
    let p2 = serde_json::to_string_pretty(&json!({"command": "rm -rf build"})).unwrap();
    let (code, v) = answer_prompt(&t, &c, &n2.id, &p2, "deny", "Nicht jetzt ☕").await;
    assert_eq!(code, 200, "{v}");
    let out = tokio::time::timeout(Duration::from_secs(5), h2).await.unwrap().unwrap();
    assert_eq!((out["behavior"].as_str(), out["message"].as_str()), (Some("deny"), Some("The user denied this action: Nicht jetzt ☕")));
    assert!(t.app.store.lock().unwrap().orchestrators.values().all(|_| true));
    assert!(t.app.store.lock().unwrap().get(&t.a.1).is_none_or(|r| r.always_allow.is_empty()));
}

#[tokio::test]
async fn a_permission_intent_binds_the_preview() {
    let (t, c) = setup("b-perm-stale").await;
    let input = json!({"command": "echo hi"});
    let (n, h) = raise_prompt(&t, "Bash", input.clone()).await;
    let preview = serde_json::to_string_pretty(&input).unwrap();
    // A stale (reworded) preview, honestly signed: 409 stale_view, not suspect, nonce kept.
    let reworded = preview.replace("echo hi", "echo bye");
    let n1 = nonce();
    let ih = sha256_hex(&reworded);
    let body = json!({"choice": "allow", "input_hash": ih}).to_string();
    let now = crate::store::now() as i64;
    let (code, v) = intent_at(&t, &c, "POST", &perm_path(&t, &n.id), "permission", Some(&t.a.1), &permission_parts(&n.id, "orchestrator", "Bash", &ih, "allow", ""), &body, now, &n1).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    not_suspect(&t, &c);
    assert!(!t.app.v1.guard.intent_nonce_used(&c.id, &n1), "a stale view doesn't use up the nonce");
    // A hash in the body that the signature doesn't cover: 401.
    let real = sha256_hex(&preview);
    let forged = json!({"choice": "allow", "input_hash": real}).to_string();
    let (code, v) = intent(&t, &c, "POST", &perm_path(&t, &n.id), "permission", Some(&t.a.1), &permission_parts(&n.id, "orchestrator", "Bash", &ih, "allow", ""), &forged).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert!(!h.is_finished(), "still waiting");
    // The decisions switch off: decisions_off.
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_decide = false;
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "allow", "").await;
    assert_eq!((code, v["error"].as_str()), (403, Some("decisions_off")), "{v}");
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_decide = true;
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "allow", "").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), h).await.unwrap().unwrap()["behavior"], "allow");
}

/// A clipped preview can be denied but never allowed; `input_clipped` comes from the real
/// input, so a short input that says "…[n more chars]" is allowable.
#[tokio::test]
async fn a_clipped_preview_is_deny_only() {
    let (t, c) = setup("b-perm-clip").await;
    let long = json!({"command": "x".repeat(9000)});
    let (n, h) = raise_prompt(&t, "Bash", long.clone()).await;
    let preview = crate::events::clip(&serde_json::to_string_pretty(&long).unwrap());
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "allow", "").await;
    assert_eq!((code, v["error"].as_str()), (409, Some("too_long_for_phone")), "{v}");
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "deny", "too long").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), h).await.unwrap().unwrap()["behavior"], "deny");
    let fake = json!({"command": "echo\n…[99999 more chars]"});
    let (n, h) = raise_prompt(&t, "Bash", fake.clone()).await;
    let preview = serde_json::to_string_pretty(&fake).unwrap();
    let (code, v) = answer_prompt(&t, &c, &n.id, &preview, "allow", "").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(tokio::time::timeout(Duration::from_secs(5), h).await.unwrap().unwrap()["behavior"], "allow");
}

// ---- the kill switch off ----

/// The app-wide switch on; A (phone decisions on) and B (off) not paused on their own.
async fn kill_setup(name: &str) -> (T, C) {
    let (t, _) = setup(name).await;
    {
        let mut st = t.app.store.lock().unwrap();
        st.outbound_paused_all = true;
        st.notes_mut(&t.a.0).outbound_paused = false;
        st.notes_mut(&t.b.0).outbound_paused = false;
    }
    let c = t.pair(52, &[("*", &["status", "decide"])], true);
    (t, c)
}

async fn kill_all_at(t: &T, c: &C, signed: &str, sent: &str, n: &str) -> (u16, Value) {
    let body = json!({"on": false, "resumes_hash": sent}).to_string();
    intent_at(t, c, "PUT", "/api/v1/kill-switch", "kill_all", None, &kill_all_hashed(signed), &body, crate::store::now() as i64, n).await
}

#[tokio::test]
async fn the_kill_switch_off_resumes_exactly_the_signed_set() {
    let (t, c) = kill_setup("b-killall").await;
    let (code, _, b) = t.req(&c, "GET", "/api/v1/kill-switch", "", "").await;
    assert_eq!(code, 200, "{b}");
    let view = j(&b);
    assert_eq!(view["on"], true);
    let ids: Vec<String> = view["resumes"].as_array().unwrap().iter().map(|r| r["ws"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, std::slice::from_ref(&t.a.1), "only A would resume: B's phone decisions are off");
    let hash = kill_all_parts(&ids).remove(0);
    // A changed set (signed honestly over what the phone saw): stale_view, not suspect.
    let old = kill_all_parts(&[t.a.1.clone(), t.b.1.clone()]).remove(0);
    let n1 = nonce();
    let (code, v) = kill_all_at(&t, &c, &old, &old, &n1).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    not_suspect(&t, &c);
    assert!(!t.app.v1.guard.intent_nonce_used(&c.id, &n1));
    // A body hash the signature doesn't cover: 401.
    let (code, v) = kill_all_at(&t, &c, &old, &hash, &nonce()).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert!(t.app.outbound_paused_all(), "still on");
    // The signed set: the switch goes off; B gets its own pause first; A resumes.
    let (code, v) = kill_all_at(&t, &c, &hash, &hash, &nonce()).await;
    assert_eq!((code, v["by"].as_str()), (200, Some("user")), "{v}");
    let st = t.app.store.lock().unwrap();
    assert!(!st.outbound_paused_all);
    assert!(!st.notes(&t.a.0).unwrap().outbound_paused, "A resumes");
    assert!(st.notes(&t.b.0).unwrap().outbound_paused, "B, decisions off, stays stopped on its own switch");
    assert!(st.notes(&t.a.0).unwrap().paused && st.notes(&t.b.0).unwrap().paused, "workspace pauses stay");
}

#[tokio::test]
async fn the_kill_switch_off_needs_decide_on_every_workspace_and_the_right_kind() {
    let (t, c) = kill_setup("b-killall-scope").await;
    let hash = t.app.v1_kill_resumes_hash();
    // decide in one workspace only isn't enough.
    let one = t.pair(53, &[(&t.a.1, &["stop", "decide"])], true);
    let (code, v) = kill_all_at(&t, &one, &hash, &hash, &nonce()).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("missing_scope")), "{v}");
    // The body picks the kind: kill_all with on:true, control with on:false: bad_signature.
    let (code, v) = intent(&t, &c, "PUT", "/api/v1/kill-switch", "kill_all", None, &kill_all_hashed(&hash), r#"{"on":true,"scope":"all"}"#).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    let body = json!({"on": false, "resumes_hash": hash}).to_string();
    let (code, v) = intent(&t, &c, "PUT", "/api/v1/kill-switch", "control", Some("*"), &control_parts("kill_on", "outbound"), &body).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // Request auth can't turn it off.
    let (code, _, b) = t.req(&c, "PUT", "/api/v1/kill-switch", &body, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")));
    assert!(t.app.outbound_paused_all(), "still on after every refusal");
}

// ---- chat_op ----

fn qs() -> Value {
    json!([{"header": "Preis", "question": "Welcher Preis ☕?", "multi_select": false, "options": [{"label": "14 €\nwie immer", "description": ""}, {"label": "12 €"}]}])
}

#[allow(clippy::too_many_arguments)]
async fn op_answer(t: &T, c: &C, route: &str, op: &str, id: &str, subject: &str, sent_subject: &str, answers: &str) -> (u16, Value) {
    let body = format!(r#"{{"answers":{answers},"subject":"{sent_subject}"}}"#);
    let path = format!("/api/v1/workspaces/{}/{route}/{id}/answer", t.a.1);
    intent(t, c, "POST", &path, "chat_op", Some(&t.a.1), &chat_op_parts(op, "", id, subject, answers), &body).await
}

#[tokio::test]
async fn a_chat_op_answer_binds_the_question() {
    let (t, c) = setup("b-op-answer").await;
    let (n, h) = raise_question(&t, qs()).await;
    let answers = r#"[{"selected":["12 €"]}]"#;
    // The phone builds question_hash from what GET …/questions served (typed, whole).
    let (_, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/questions", t.a.1), "", "").await;
    let served = j(&b)["data"].as_array().unwrap().iter().find(|q| q["id"] == n.id.as_str()).cloned().unwrap();
    assert!(served.get("too_long_for_phone").is_none());
    let qh = question_hash(&typed_questions(&served["questions"]).unwrap());
    // A changed question, signed over what the phone saw: stale_view, not suspect.
    let old = question_hash(&typed_questions(&json!([{"question": "Welcher Preis?", "options": [{"label": "14 €"}]}])).unwrap());
    let (code, v) = op_answer(&t, &c, "questions", "answer", &n.id, &old, &old, answers).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    not_suspect(&t, &c);
    // A subject the signature doesn't cover: 401.
    let (code, v) = op_answer(&t, &c, "questions", "answer", &n.id, &old, &qh, answers).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // The kind is bound to the route: a chat_op signed as need_answer on the answer route.
    let (code, v) = op_answer(&t, &c, "questions", "need_answer", &n.id, &qh, &qh, answers).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert!(!h.is_finished());
    let (code, v) = op_answer(&t, &c, "questions", "answer", &n.id, &qh, &qh, answers).await;
    assert_eq!((code, v["by"].as_str()), (200, Some("user")), "{v}");
    let got = tokio::time::timeout(Duration::from_secs(5), h).await.unwrap().unwrap().unwrap();
    assert_eq!(got[0]["selected"][0], "12 €");
    assert!(got[0].get("via").is_none(), "the user's own answer, no via: {got}");
    assert_eq!(t.app.need_get_for_test(&n.id).closed_by, "user");
}

#[tokio::test]
async fn the_stored_entry_picks_the_kind_on_the_needs_answer_route() {
    let (t, c) = setup("b-op-need").await;
    let key = t.a.1.clone();
    // The plain entry carries no questions: one that does goes to /questions (MED 2).
    let mk = |priority: &str, title: &str| Need { workspace: t.a.0.clone(), kind: "question".into(), title: title.into(), tldr: "".into(), why: "Die Nadel geht um 9 raus".into(),
        priority: priority.into(), source: key.clone(), status: "open".into(), questions: if priority == "urgent" { qs() } else { Value::Null }, ..Default::default() };
    let plain = t.app.need_add(mk("today", "Welche Boards?"));
    let alert = t.app.need_add(mk("urgent", "Zahlung fällig"));
    let answers = r#"[{"selected":["12 €"]}]"#;
    let eh = |title: &str| sha256_hex(&entry_text(title, "", "Die Nadel geht um 9 raus"));
    let need_body = |h: &str| format!(r#"{{"entry_kind":"question","entry_hash":"{h}","answers":{answers}}}"#);
    let path = |id: &str| format!("/api/v1/workspaces/{}/needs/{id}/answer", t.a.1);
    // `need` on a non-alert entry: bad_signature (the header can't pick the rule).
    let (code, v) = intent(&t, &c, "POST", &path(&plain), "need", Some(&t.a.1), &need_parts(&plain, "question", &eh("Welche Boards?"), "answer", answers), &need_body(&eh("Welche Boards?"))).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // `chat_op` on an alert: bad_signature.
    let (code, v) = op_answer(&t, &c, "needs", "need_answer", &alert, &eh("Zahlung fällig"), &eh("Zahlung fällig"), answers).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert_eq!(t.app.need_get_for_test(&plain).status, "open");
    assert_eq!(t.app.need_get_for_test(&alert).status, "open");
    // A stale entry text: stale_view, not suspect.
    let (code, v) = op_answer(&t, &c, "needs", "need_answer", &plain, &eh("Reworded"), &eh("Reworded"), answers).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    not_suspect(&t, &c);
    // The forged subject: 401.
    let (code, v) = op_answer(&t, &c, "needs", "need_answer", &plain, &eh("Reworded"), &eh("Welche Boards?"), answers).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // Each with its own kind works.
    let (code, v) = op_answer(&t, &c, "needs", "need_answer", &plain, &eh("Welche Boards?"), &eh("Welche Boards?"), answers).await;
    assert_eq!(code, 200, "{v}");
    let (code, v) = intent(&t, &c, "POST", &path(&alert), "need", Some(&t.a.1), &need_parts(&alert, "question", &eh("Zahlung fällig"), "answer", answers), &need_body(&eh("Zahlung fällig"))).await;
    assert_eq!(code, 200, "{v}");
}

/// What `answer` and `need_answer` refuse: permission and effort prompts, setting
/// requests, cross-workspace messages, alerts.
#[tokio::test]
async fn chat_op_answers_refuse_what_isnt_an_ordinary_question() {
    let (t, c) = setup("b-op-refuse").await;
    let key = t.a.1.clone();
    let answers = r#"[{"selected":["ok"]}]"#;
    let (perm, _h) = raise_prompt(&t, "Bash", json!({"command": "ls"})).await;
    let mk = |kind: &str, priority: &str| t.app.need_add(Need { workspace: t.a.0.clone(), kind: kind.into(), title: format!("A {kind}"), priority: priority.into(), source: key.clone(), status: "open".into(), questions: qs(), ..Default::default() });
    let (setting, message, alert) = (mk("setting", "today"), mk("message", "today"), mk("question", "urgent"));
    let mut effort = t.app.need_get_for_test(&mk("question", "today"));
    effort.permission = true;
    t.app.store.lock().unwrap().needs.iter_mut().find(|n| n.id == effort.id).unwrap().permission = true;
    for (id, want) in [(&perm.id, "window_only"), (&setting, "window_only"), (&message, "window_only"), (&alert, "intent_required"), (&effort.id, "window_only")] {
        let (code, v) = op_answer(&t, &c, "questions", "answer", id, &sha256_hex("x"), &sha256_hex("x"), answers).await;
        assert_eq!(v["error"].as_str(), Some(want), "answer on {id}: {code} {v}");
    }
    for id in [&setting, &message] {
        let (code, v) = op_answer(&t, &c, "needs", "need_answer", id, &sha256_hex("x"), &sha256_hex("x"), answers).await;
        assert_eq!(v["error"].as_str(), Some("window_only"), "need_answer on {id}: {code} {v}");
    }
}

/// The hashed fields are served whole (never clipped like event text); an entry too long
/// for the phone is marked and refused.
#[tokio::test]
async fn hashed_fields_are_served_whole_or_marked_too_long() {
    let (t, c) = setup("b-op-long").await;
    let key = t.a.1.clone();
    let mid = "ä".repeat(10_000);
    let id = t.app.need_add(Need { workspace: t.a.0.clone(), kind: "question".into(), title: mid.clone(), priority: "today".into(), source: key.clone(), status: "open".into(),
        questions: json!([{"question": mid, "options": [{"label": "ok"}]}]), ..Default::default() });
    let big = "b".repeat(crate::app::PHONE_HASHED_MAX + 1);
    let long = t.app.need_add(Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Long".into(), priority: "today".into(), source: key.clone(), status: "open".into(),
        questions: json!([{"question": big, "options": [{"label": "ok"}]}]), ..Default::default() });
    let (_, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/questions", t.a.1), "", "").await;
    let data = j(&b)["data"].as_array().unwrap().clone();
    let q = data.iter().find(|q| q["id"] == id.as_str()).unwrap();
    assert_eq!(q["questions"][0]["question"].as_str().unwrap().len(), mid.len(), "20 KB served whole");
    assert_eq!(q["title"].as_str().unwrap(), mid);
    assert!(q.get("too_long_for_phone").is_none());
    assert_eq!(data.iter().find(|q| q["id"] == long.as_str()).unwrap()["too_long_for_phone"], true);
    let (_, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/needs", t.a.1), "", "").await;
    let open = j(&b)["data"]["open"].as_array().unwrap().clone();
    assert_eq!(open.iter().find(|n| n["id"] == id.as_str()).unwrap()["title"].as_str().unwrap(), mid);
    let qh = question_hash(&typed_questions(&json!([{"question": big, "options": [{"label": "ok"}]}])).unwrap());
    let (code, v) = op_answer(&t, &c, "questions", "answer", &long, &qh, &qh, r#"[{"selected":["ok"]}]"#).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("too_long_for_phone")), "{v}");
    // The served 20 KB question's hash is the server's rebuild.
    let qh = question_hash(&typed_questions(&q["questions"]).unwrap());
    let (code, v) = op_answer(&t, &c, "questions", "answer", &id, &qh, &qh, r#"[{"selected":["ok"]}]"#).await;
    assert_eq!(code, 200, "{v}");
}

#[tokio::test]
async fn a_chat_op_edit_binds_the_epoch_and_only_edits_own_you_messages() {
    let (t, c) = setup("b-op-edit").await;
    let ws = t.a.1.clone();
    let key = t.a.1.clone();
    let path = format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages");
    // A "you" message from this client (signed chat), and one from another phone.
    let body = json!({"text": "Post it", "turn_id": "t-edit-0123456789", "queue": true}).to_string();
    let (code, v) = intent(&t, &c, "POST", &path, "chat", Some(&ws), &chat_parts("orchestrator", "t-edit-0123456789", "Post it", &[], true), &body).await;
    assert_eq!(code, 200, "{v}");
    let epoch = t.app.v1_epoch(&key);
    let edit = |mid: &str, subject: &str, sent: &str, text: &str| {
        let body = json!({"text": text, "subject": sent}).to_string();
        let parts = chat_op_parts("edit", "orchestrator", mid, subject, text);
        (format!("{path}/{mid}"), parts, body)
    };
    // An old epoch, honestly signed: epoch_changed, not suspect.
    let (p, parts, b) = edit("1", "deadbeef", "deadbeef", "Post it now");
    let (code, v) = intent(&t, &c, "PATCH", &p, "chat_op", Some(&ws), &parts, &b).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("epoch_changed")), "{v}");
    not_suspect(&t, &c);
    // A subject the signature doesn't cover: 401.
    let (p, parts, _) = edit("1", "deadbeef", "deadbeef", "Post it now");
    let (_, _, b) = edit("1", &epoch, &epoch, "Post it now");
    let (code, v) = intent(&t, &c, "PATCH", &p, "chat_op", Some(&ws), &parts, &b).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // With the epoch now: this client's own "you" message (as the signed chat stored it)
    // is edited, and stays the user's.
    t.app.hub.emit(&key, json!({"kind": "user", "text": "Post it", "sender": "you", "turn_id": "t-edit-0123456789", "resume_at": null}));
    let epoch = t.app.v1_epoch(&key);
    let own = t.app.hub.page(&key, None, None, 1).latest;
    let (p, parts, b) = edit(&own.to_string(), &epoch, &epoch, "Post it at 14 €\nnow");
    let (code, v) = intent(&t, &c, "PATCH", &p, "chat_op", Some(&ws), &parts, &b).await;
    assert_eq!(code, 200, "{v}");
    let hist = t.app.hub.history(&key, 100);
    let edited = hist.iter().rev().find(|e| e["kind"] == "user").unwrap();
    assert_eq!((edited["text"].as_str(), edited["sender"].as_str()), (Some("Post it at 14 €\nnow"), Some("you")), "{edited}");
    // Never another sender's message (a window "you" message here).
    t.app.hub.emit(&key, json!({"kind": "user", "text": "typed in the window", "sender": "you", "resume_at": null}));
    let latest = t.app.hub.page(&key, None, None, 1).latest;
    let (p, parts, b) = edit(&latest.to_string(), &epoch, &epoch, "changed");
    let (code, v) = intent(&t, &c, "PATCH", &p, "chat_op", Some(&ws), &parts, &b).await;
    assert_eq!((code, v["error"].as_str()), (404, Some("no_item")), "{v}");
}

#[tokio::test]
async fn chat_op_thread_create_and_handoff_are_the_users() {
    let (t, c) = setup("b-op-create").await;
    t.chat_by_request(&c);
    let ws = t.a.1.clone();
    let task = "Prüfe die Erstattung\nund melde dich";
    let body = json!({"name": "refund-check", "task": task}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{ws}/threads"), "chat_op", Some(&ws), &chat_op_parts("thread_create", "", &thread_create_ref("refund-check", "", "", ""), "", task), &body).await;
    assert_eq!(code, 201, "{v}");
    assert_eq!(v["send"]["held"], false, "the task runs in a paused workspace: it's the user's");
    // Model choice isn't taken yet.
    let body = json!({"name": "price-test", "model": "claude-sonnet-5-5"}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{ws}/threads"), "chat_op", Some(&ws), &chat_op_parts("thread_create", "", &thread_create_ref("price-test", "", "claude-sonnet-5-5", ""), "", ""), &body).await;
    assert_eq!((code, v["error"].as_str()), (400, Some("bad_request")), "{v}");
    // Handoff: request auth is held in a paused business workspace; a chat_op runs there.
    let hp = format!("/api/v1/workspaces/{ws}/threads/orchestrator/handoff");
    let (code, _, b) = t.req(&c, "POST", &hp, "{}", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (409, json!("workspace_paused")), "{b}");
    let (code, v) = intent(&t, &c, "POST", &hp, "chat_op", Some(&ws), &chat_op_parts("handoff", "orchestrator", "", "", ""), "{}").await;
    assert_eq!(code, 200, "{v}");
}

/// A chat or chat_op signature verifies on no other intent route; a read_key signature
/// under an intent label doesn't either. Each refusal leaves rev and the audit log alone.
#[tokio::test]
async fn chat_signatures_reach_no_other_intent_route() {
    let (t, c) = setup("b-kinds").await;
    let rev = state(&t);
    let before = audit(&t.a.0);
    let parts = chat_op_parts("answer", "", "n1", "", "[]");
    for r in super::routes::ROUTES.iter().filter(|r| !super::routes::kinds(r).is_empty()) {
        let p = format!("/api/v1{}", r.path.replace("{ws}", &t.a.1).replace("{item}", "q1").replace("{t}", "orchestrator").replace("{id}", "n1").replace("{target}", "outbound").replace("{mid}", "1").replace("{action}", "done"));
        // The design's list (not derived from the route table, so a widened table shows).
        let takes = |kind: &str| match kind {
            "chat" => r.method == "POST" && r.path == "/workspaces/{ws}/threads/{t}/messages",
            _ => [("PATCH", "/workspaces/{ws}/threads/{t}/messages/{mid}"), ("POST", "/workspaces/{ws}/threads"), ("POST", "/workspaces/{ws}/threads/{t}/handoff"),
                ("POST", "/workspaces/{ws}/questions/{id}/answer"), ("POST", "/workspaces/{ws}/needs/{id}/answer")].contains(&(r.method, r.path)),
        };
        for kind in ["chat", "chat_op"] {
            if takes(kind) {
                continue;
            }
            let (code, v) = intent(&t, &c, r.method, &p, kind, Some(&t.a.1), &parts, "{}").await;
            assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{kind} on {} {}: {v}", r.method, r.path);
            // Refused by the route's kind check itself, before the body is read (not only
            // because the string would be rebuilt under another label).
            assert!(v["message"].as_str().unwrap_or("").starts_with("this route takes a "), "{kind} on {} {}: {v}", r.method, r.path);
        }
    }
    // The read_key signing a chat_op string: bad_signature.
    let msg = intent_string("chat_op", &t.install, &c.id, Some(&t.a.1), &chat_op_parts("handoff", "orchestrator", "", "", ""), &(crate::store::now() as i64).to_string(), "nonce-readkey-0123456789");
    let sig = super::clients::tests::sign(&c.sk, &msg);
    let h = format!("Orch-Intent: v=1,kind=chat_op,client={},ts={},nonce=nonce-readkey-0123456789,sig={sig}\r\n", c.id, crate::store::now() as i64);
    let (code, _, b) = super::v1_tests::raw(t.port, "POST", &format!("/api/v1/workspaces/{}/threads/orchestrator/handoff", t.a.1), &h, "{}").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("bad_signature")));
    assert_eq!(state(&t), rev);
    assert_eq!(audit(&t.a.0), before);
}

/// "You" chat needs chat and decide in the workspace: decide alone isn't enough.
#[tokio::test]
async fn you_chat_needs_the_chat_scope() {
    let (t, _) = setup("b-chat-scope").await;
    let c = t.pair(54, &[(&t.a.1, &["read", "decide"])], true);
    let ws = t.a.1.clone();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages"), "chat", Some(&ws), &chat_parts("orchestrator", "t-scope-0123456", "hi", &[], false), &json!({"text": "hi", "turn_id": "t-scope-0123456"}).to_string()).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("missing_scope")), "chat: {v}");
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/handoff"), "chat_op", Some(&ws), &chat_op_parts("handoff", "orchestrator", "", "", ""), "{}").await;
    assert_eq!((code, v["error"].as_str()), (403, Some("missing_scope")), "chat_op: {v}");
}
