//! Live-server tests of the 0.7.2 intents (design §8 "0.7.2"). A reference phone signs
//! each kind's string from typed fields; the server rebuilds it. The CLI path points at a
//! file that doesn't exist, so nothing here can start a real turn.

use super::clients::tests::sign;
use super::intents::{self, *};
use super::v1_tests::{nonce, raw, serve, C, T};
use crate::phone::sha256_hex;
use serde_json::{json, Value};

pub(super) fn j(b: &str) -> Value {
    serde_json::from_str(b).unwrap_or_else(|_| panic!("not JSON: {b}"))
}

/// A served test app with phone decisions on in A, a fake CLI path, and a phone client
/// granted read, stop, act, chat and decide in A (and only A).
pub(super) async fn setup(name: &str) -> (T, C) {
    let t = serve(name).await;
    let root = std::path::Path::new(&t.a.0).parent().unwrap().to_path_buf();
    t.app.settings.write().unwrap().cli_path = root.join("no-such-claude.exe").to_string_lossy().to_string();
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_decide = true;
    let c = t.pair(41, &[(&t.a.1, &["read", "stop", "act", "chat", "decide"])], true);
    (t, c)
}

/// Sign an intent of `kind` over `parts` (the reference phone) and send it.
#[allow(clippy::too_many_arguments)]
pub(super) async fn intent_at(t: &T, c: &C, method: &str, target: &str, kind: &str, ws: Option<&str>, parts: &[String], body: &str, ts: i64, n: &str) -> (u16, Value) {
    let msg = intent_string(kind, &t.install, &c.id, ws, parts, &ts.to_string(), n);
    let sig = sign(c.ssk.as_ref().expect("a phone client"), &msg);
    let h = format!("Orch-Intent: v=1,kind={kind},client={},ts={ts},nonce={n},sig={sig}\r\n", c.id);
    let (code, _, b) = raw(t.port, method, target, &h, body).await;
    (code, if b.is_empty() { json!({}) } else { j(&b) })
}

pub(super) async fn intent(t: &T, c: &C, method: &str, target: &str, kind: &str, ws: Option<&str>, parts: &[String], body: &str) -> (u16, Value) {
    intent_at(t, c, method, target, kind, ws, parts, body, crate::store::now() as i64, &nonce()).await
}

fn add_item(t: &T, summary: &str) -> (String, String) {
    let out = t.app.queue_add(&crate::app::orch_key(&t.a.0), &json!({"type": "post_pin", "line": "C", "summary": summary, "payload": "board: tests", "risk": "low",
        "tldr": summary, "recommend": "approve", "why": "tests"}), vec![]).unwrap();
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    (id.clone(), hash_of(t, &id))
}

fn hash_of(t: &T, id: &str) -> String {
    crate::queue::content_hash(t.app.store.lock().unwrap().queue.iter().find(|i| i.id == id).unwrap())
}

fn item(t: &T, id: &str) -> crate::queue::QueueItem {
    t.app.store.lock().unwrap().queue.iter().find(|i| i.id == id).unwrap().clone()
}

async fn decide(t: &T, c: &C, id: &str, d: &str, hash: &str, reason: &str) -> (u16, Value) {
    let body = json!({"decision": d, "reason": reason, "payload_hash": hash}).to_string();
    intent(t, c, "POST", &format!("/api/v1/workspaces/{}/queue/{id}/decision", t.a.1), "decide", Some(&t.a.1), &decide_parts(id, d, "", hash, reason), &body).await
}

#[tokio::test]
async fn a_signed_decision_approves_with_the_signed_hash_and_later_changes_void_it() {
    let (t, c) = setup("int-decide").await;
    let legacy_before = t.app.store.lock().unwrap().phone_nonces.clone();
    let (id, h) = add_item(&t, "Pin the mug");
    let (code, v) = decide(&t, &c, &id, "approve", &h, "").await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((v["status"].as_str(), v["by"].as_str()), (Some("approved"), Some("user")));
    let i = item(&t, &id);
    assert_eq!(i.approved_hash, h, "the approval records the signed hash");
    let audit = std::fs::read_to_string(std::path::Path::new(&t.a.0).join("queue").join("audit.log")).unwrap_or_default();
    assert!(audit.contains(&format!("APPROVED {id} by=user via=client:")), "{audit}");
    // Changed after approval: void (never handed out).
    t.app.store.lock().unwrap().queue.iter_mut().find(|x| x.id == id).unwrap().summary = "Pin the mug (and spend $500)".into();
    let st = t.app.store.lock().unwrap();
    let (ok, changed) = crate::queue::still_approved(st.queue.iter().filter(|x| x.id == id));
    assert!(ok.is_empty() && changed.len() == 1);
    drop(st);
    // A stale hash: 409 stale_view, nothing happens, and the nonce isn't used up.
    let (id2, h2) = add_item(&t, "Pin the cup");
    t.app.store.lock().unwrap().queue.iter_mut().find(|x| x.id == id2).unwrap().payload = "board: other".into();
    let (code, v) = decide(&t, &c, &id2, "approve", &h2, "").await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    assert_eq!(item(&t, &id2).status, "pending");
    // A reject needs a reason, and force is window-only.
    let h2 = hash_of(&t, &id2);
    assert_eq!(decide(&t, &c, &id2, "reject", &h2, "").await.1["error"], "reason_required");
    let body = json!({"decision": "approve", "payload_hash": h2, "force": true}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/queue/{id2}/decision", t.a.1), "decide", Some(&t.a.1), &decide_parts(&id2, "approve", "", &h2, ""), &body).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("window_only")));
    let (code, v) = decide(&t, &c, &id2, "reject", &h2, "not now").await;
    assert_eq!((code, v["status"].as_str()), (200, Some("rejected")), "{v}");
    // hash_v 1 items aren't signable over v1.
    let (id3, _) = add_item(&t, "Old item");
    t.app.store.lock().unwrap().queue.iter_mut().find(|x| x.id == id3).unwrap().hash_v = 1;
    let h3 = hash_of(&t, &id3);
    assert_eq!(decide(&t, &c, &id3, "approve", &h3, "").await.1["error"], "old_hash_version");
    // 0.7.3: a hash_v 3 item with an attachment hashes its PC path, which v1 no longer
    // serves, so the phone can't recompute it: refused, the window decides it. Without an
    // attachment it's signable as before.
    let att = std::env::temp_dir().join(format!("orch-hashv-{}.png", std::process::id()));
    std::fs::write(&att, b"pin").unwrap();
    let (id4, _) = add_item(&t, "Old item with a file");
    t.app.store.lock().unwrap().queue.iter_mut().find(|x| x.id == id4).map(|x| { x.hash_v = 3; x.attachments = vec![att.to_string_lossy().into()]; }).unwrap();
    let h4 = hash_of(&t, &id4);
    let (code, v) = decide(&t, &c, &id4, "approve", &h4, "").await;
    assert_eq!((code, v["error"].as_str()), (409, Some("old_hash_version")), "{v}");
    assert_eq!(item(&t, &id4).status, "pending");
    // A new item is hash_v 4: its v3 hash (the same fields under the old recipe) is stale.
    let (id5, h5) = add_item(&t, "New item with a file");
    t.app.store.lock().unwrap().queue.iter_mut().find(|x| x.id == id5).unwrap().attachments = vec![att.to_string_lossy().into()];
    let mut old = item(&t, &id5);
    assert_eq!(old.hash_v, 4);
    old.hash_v = 3;
    let (code, v) = decide(&t, &c, &id5, "approve", &crate::queue::content_hash(&old), "").await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "a v3 hash never verifies as v4: {v}");
    let (code, v) = decide(&t, &c, &id5, "approve", &hash_of(&t, &id5), "").await;
    assert_eq!(code, 200, "{v}");
    assert_ne!(h5, hash_of(&t, &id5), "the attachment is covered");
    let (id6, _) = add_item(&t, "Old item without a file");
    t.app.store.lock().unwrap().queue.iter_mut().find(|x| x.id == id6).unwrap().hash_v = 3;
    let (code, v) = decide(&t, &c, &id6, "approve", &hash_of(&t, &id6), "").await;
    assert_eq!(code, 200, "{v}");
    let _ = std::fs::remove_file(&att);
    // The legacy nonce store is untouched by intents.
    assert_eq!(t.app.store.lock().unwrap().phone_nonces, legacy_before);
}

#[tokio::test]
async fn intent_rules_ts_nonce_kind_route_and_request_auth() {
    let (t, c) = setup("int-rules").await;
    let (id, h) = add_item(&t, "Rules");
    let path = format!("/api/v1/workspaces/{}/queue/{id}/decision", t.a.1);
    let body = json!({"decision": "approve", "payload_hash": h}).to_string();
    let parts = decide_parts(&id, "approve", "", &h, "");
    let now = crate::store::now() as i64;
    // Well outside the window, so a second ticking over mid-test can't bring one inside.
    for ts in [now - 121, now + 60, t.app.v1.started_s] {
        let (code, v) = intent_at(&t, &c, "POST", &path, "decide", Some(&t.a.1), &parts, &body, ts, &nonce()).await;
        assert_eq!((code, v["error"].as_str()), (401, Some("stale_ts")), "ts {ts}");
    }
    // The kind must match the route: a valid resolve signature on the decide route is
    // refused before the body is read (and, behind that, the server signs under the route's
    // kind, so it couldn't verify anyway).
    let (code, v) = intent(&t, &c, "POST", &path, "resolve", Some(&t.a.1), &parts, &body).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")));
    assert!(v.to_string().contains("this route takes a decide intent"), "refused by the kind check: {v}");
    // A signature over other fields (the server rebuilds the string from the body).
    let (code, v) = intent(&t, &c, "POST", &path, "decide", Some(&t.a.1), &decide_parts(&id, "approve", "", &sha256_hex("x"), ""), &body).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")));
    // kill_off isn't a kind.
    let h2 = format!("Orch-Intent: v=1,kind=kill_off,client={},ts={now},nonce={},sig=MEUC\r\n", c.id, nonce());
    let (code, _, b) = raw(t.port, "PUT", "/api/v1/kill-switch", &h2, r#"{"on":false}"#).await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("bad_auth_header")));
    // Request auth alone, from a client with every grant, is refused on every intent route.
    let every = t.pair(42, &[(&t.a.1, &["status", "read", "stop", "act", "chat", "decide"])], true);
    for r in super::routes::ROUTES.iter().filter(|r| matches!(r.auth, super::routes::Auth::Intent(_))) {
        let p = r.path.replace("{ws}", &t.a.1).replace("{item}", &id).replace("{t}", "orchestrator");
        let (code, _, b) = t.req(&every, r.method, &format!("/api/v1{p}"), "{}", "").await;
        assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")), "{} {}", r.method, r.path);
    }
    // A retry with the same nonce and body gets the first reply; another body gets 409.
    let n = nonce();
    let (c1, v1) = intent_at(&t, &c, "POST", &path, "decide", Some(&t.a.1), &parts, &body, now, &n).await;
    assert_eq!(c1, 200, "{v1}");
    let (c2, v2) = intent_at(&t, &c, "POST", &path, "decide", Some(&t.a.1), &parts, &body, now, &n).await;
    assert_eq!((c2, &v2), (200, &v1), "the stored first reply");
    let (code, v) = intent_at(&t, &c, "POST", &path, "decide", Some(&t.a.1), &decide_parts(&id, "reject", "", &h, "no"), &json!({"decision": "reject", "reason": "no", "payload_hash": h}).to_string(), now, &n).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("replayed_nonce")));
}

/// The nonce is used up before the action runs: an action that fails after the check
/// can't be replayed with the same nonce.
#[tokio::test]
async fn the_nonce_is_used_before_the_action_runs() {
    let (t, c) = setup("int-nonce").await;
    let path = format!("/api/v1/workspaces/{}/threads/orchestrator/messages", t.a.1);
    let body = json!({"text": "   ", "turn_id": "t-nonce-0123456"}).to_string();
    let parts = chat_parts("orchestrator", "t-nonce-0123456", "   ", &[], false);
    let n = nonce();
    let now = crate::store::now() as i64;
    let (code, v) = intent_at(&t, &c, "POST", &path, "chat", Some(&t.a.1), &parts, &body, now, &n).await;
    assert_eq!((code, v["error"].as_str()), (400, Some("bad_request")), "{v}");
    assert!(t.app.v1.guard.intent_nonce_used(&c.id, &n));
    let (code, v) = intent_at(&t, &c, "POST", &path, "chat", Some(&t.a.1), &parts, &body, now, &n).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("replayed_nonce")));
}

#[tokio::test]
async fn a_batch_is_all_or_nothing() {
    let (t, c) = setup("int-batch").await;
    let (a, ha) = add_item(&t, "One");
    let (b, hb) = add_item(&t, "Two");
    let path = format!("/api/v1/workspaces/{}/queue/decisions", t.a.1);
    let send = |hb: String| {
        let body = json!({"items": [{"item_id": a, "decision": "approve", "payload_hash": ha}, {"item_id": b, "decision": "reject", "payload_hash": hb, "reason": "no"}]}).to_string();
        let parts = batch_parts(&[(&a, "approve", &ha, ""), (&b, "reject", &hb, "no")]);
        (body, parts)
    };
    let (body, parts) = send(sha256_hex("stale"));
    let (code, v) = intent(&t, &c, "POST", &path, "batch", Some(&t.a.1), &parts, &body).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    assert_eq!((item(&t, &a).status.as_str(), item(&t, &b).status.as_str()), ("pending", "pending"), "nothing decided");
    let (body, parts) = send(hb.clone());
    let (code, v) = intent(&t, &c, "POST", &path, "batch", Some(&t.a.1), &parts, &body).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((item(&t, &a).status.as_str(), item(&t, &b).status.as_str()), ("approved", "rejected"));
}

#[tokio::test]
async fn revisions_are_signed_and_only_the_clients_own_can_be_approved() {
    let (t, c) = setup("int-revise").await;
    let (id, h) = add_item(&t, "Revise me");
    let path = format!("/api/v1/workspaces/{}/queue/{id}/revisions", t.a.1);
    let body = json!({"base_hash": h, "payload": "board: better"}).to_string();
    let (code, v) = intent(&t, &c, "POST", &path, "revise", Some(&t.a.1), &revise_parts(&id, &h, "board: better"), &body).await;
    assert_eq!(code, 200, "{v}");
    let (rev, rh) = (v["revision"].as_str().unwrap().to_string(), v["payload_hash"].as_str().unwrap().to_string());
    // A revision drafted on the legacy route (or by another client) is foreign.
    let legacy = t.app.revision_add(&t.a.0, &id, "board: planted", "").unwrap().0;
    let lh = crate::queue::revision_hash(&item(&t, &id), &legacy.payload);
    let dpath = format!("/api/v1/workspaces/{}/queue/{id}/decision", t.a.1);
    let d = |r: &str, h: &str| (json!({"decision": "approve", "revision": r, "payload_hash": h}).to_string(), decide_parts(&id, "approve", r, h, ""));
    let (b, p) = d(&legacy.id, &lh);
    let (code, v) = intent(&t, &c, "POST", &dpath, "decide", Some(&t.a.1), &p, &b).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("foreign_revision")));
    // The client's own: approves the revision's payload with its hash.
    let (b, p) = d(&rev, &rh);
    let (code, v) = intent(&t, &c, "POST", &dpath, "decide", Some(&t.a.1), &p, &b).await;
    assert_eq!(code, 200, "{v}");
    let i = item(&t, &id);
    assert_eq!((i.status.as_str(), i.payload.as_str(), i.approved_hash.as_str()), ("approved", "board: better", rh.as_str()));
    // 0.7.3 (review-073c MED 1): a hash_v 3 item with an attachment hashes its PC path, so
    // a revision of it is refused too; nothing is drafted.
    let att = std::env::temp_dir().join(format!("orch-revise-v3-{}.png", std::process::id()));
    std::fs::write(&att, b"pin").unwrap();
    let (old, _) = add_item(&t, "Old item with a file");
    t.app.store.lock().unwrap().queue.iter_mut().find(|x| x.id == old).map(|x| { x.hash_v = 3; x.attachments = vec![att.to_string_lossy().into()]; }).unwrap();
    let oh = hash_of(&t, &old);
    let path = format!("/api/v1/workspaces/{}/queue/{old}/revisions", t.a.1);
    let body = json!({"base_hash": oh, "payload": "board: better"}).to_string();
    let (code, v) = intent(&t, &c, "POST", &path, "revise", Some(&t.a.1), &revise_parts(&old, &oh, "board: better"), &body).await;
    let _ = std::fs::remove_file(&att);
    assert_eq!((code, v["error"].as_str()), (409, Some("old_hash_version")), "{v}");
    assert!(item(&t, &old).revisions.is_empty(), "nothing drafted");
}

/// The decisions switch gates every intent but a signed pause and a self-revoke.
#[tokio::test]
async fn the_decisions_switch_off_refuses_every_intent() {
    let (t, c) = setup("int-switch").await;
    let (id, h) = add_item(&t, "Switch");
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_decide = false;
    let ws = t.a.1.clone();
    let w = |p: &str| format!("/api/v1/workspaces/{ws}{p}");
    let cases: Vec<(&str, String, &str, Vec<String>, String)> = vec![
        ("POST", w(&format!("/queue/{id}/decision")), "decide", decide_parts(&id, "approve", "", &h, ""), json!({"decision": "approve", "payload_hash": h}).to_string()),
        ("POST", w("/queue/decisions"), "batch", batch_parts(&[(&id, "approve", &h, "")]), json!({"items": [{"item_id": id, "decision": "approve", "payload_hash": h}]}).to_string()),
        ("POST", w(&format!("/queue/{id}/revisions")), "revise", revise_parts(&id, &h, "p"), json!({"base_hash": h, "payload": "p"}).to_string()),
        ("POST", w(&format!("/queue/{id}/done")), "done", done_parts(&id, &h), json!({"files_hash": h}).to_string()),
        ("POST", w("/inbox"), "inbox", inbox_parts("a.txt", b"hi"), json!({"name": "a.txt", "data": "aGk="}).to_string()),
        ("POST", w("/needs/n1/done"), "need", need_parts("n1", "action", &h, "done", ""), json!({"entry_kind": "action", "entry_hash": h}).to_string()),
        ("POST", w("/threads/orchestrator/resolve"), "resolve", resolve_parts("orchestrator", true, ""), json!({"resolved": true}).to_string()),
        ("POST", w("/threads/orchestrator/messages"), "chat", chat_parts("orchestrator", "t-switch-0123456", "hi", &[], false), json!({"text": "hi", "turn_id": "t-switch-0123456"}).to_string()),
        ("PUT", w("/pauses/outbound"), "control", control_parts("unpause", "outbound"), json!({"paused": false}).to_string()),
    ];
    for (m, p, kind, parts, body) in cases {
        let (code, v) = intent(&t, &c, m, &p, kind, Some(&ws), &parts, &body).await;
        assert_eq!((code, v["error"].as_str()), (403, Some("decisions_off")), "{kind} {p}: {v}");
    }
    // Stopping is always allowed: a signed pause passes, as the user.
    let (code, v) = intent(&t, &c, "PUT", &w("/pauses/workspace"), "control", Some(&ws), &control_parts("pause", "workspace"), r#"{"paused":true}"#).await;
    assert_eq!((code, v["by"].as_str()), (200, Some("user")), "{v}");
}

#[tokio::test]
async fn a_signed_resume_touches_only_its_workspace() {
    let (t, c) = setup("int-resume").await;
    // The app-wide kill switch is on: resuming A splits it, and B stays paused.
    t.app.store.lock().unwrap().outbound_paused_all = true;
    let path = format!("/api/v1/workspaces/{}/pauses/outbound", t.a.1);
    let (code, v) = intent(&t, &c, "PUT", &path, "control", Some(&t.a.1), &control_parts("unpause", "outbound"), r#"{"paused":false}"#).await;
    assert_eq!((code, v["by"].as_str(), v["paused"].as_bool()), (200, Some("user"), Some(false)), "{v}");
    let st = t.app.store.lock().unwrap();
    assert!(!st.outbound_paused_all);
    assert!(!st.notes(&t.a.0).unwrap().outbound_paused, "A resumed");
    assert!(st.notes(&t.b.0).unwrap().outbound_paused, "B, outside the grants, stays paused");
    drop(st);
    // B's own audit log says its switch was set, and by whom.
    let b_audit = std::fs::read_to_string(std::path::Path::new(&t.b.0).join("queue").join("audit.log")).unwrap_or_default();
    assert!(b_audit.contains("switch split into one per workspace: on here"), "{b_audit}");
    // B isn't in the grants: 404, as for a workspace that doesn't exist.
    let (code, _) = intent(&t, &c, "PUT", &format!("/api/v1/workspaces/{}/pauses/outbound", t.b.1), "control", Some(&t.b.1), &control_parts("unpause", "outbound"), r#"{"paused":false}"#).await;
    assert_eq!(code, 404);
    // A signed pause is the user's.
    let (code, v) = intent(&t, &c, "PUT", &path, "control", Some(&t.a.1), &control_parts("pause", "outbound"), r#"{"paused":true}"#).await;
    assert_eq!((code, v["by"].as_str()), (200, Some("user")));
}

#[tokio::test]
async fn a_signed_message_is_the_users_and_runs_while_paused() {
    let (t, c) = setup("int-chat").await;
    t.chat_by_request(&c);
    assert!(t.app.is_paused(&t.a.0));
    let path = format!("/api/v1/workspaces/{}/threads/orchestrator/messages", t.a.1);
    let body = json!({"text": "Go ahead", "turn_id": "t-you-0123456789", "queue": true}).to_string();
    let (code, v) = intent(&t, &c, "POST", &path, "chat", Some(&t.a.1), &chat_parts("orchestrator", "t-you-0123456789", "Go ahead", &[], true), &body).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(v["held"], false, "a \"you\" message isn't held in a paused workspace");
    // The same text unsigned is held and "via client".
    let unsigned = json!({"text": "Go ahead", "turn_id": "t-via-0123456789", "queue": true}).to_string();
    let (code, _, b) = t.req(&c, "POST", &path, &unsigned, "").await;
    assert_eq!((code, j(&b)["held"].clone()), (200, json!(true)));
}

#[tokio::test]
async fn a_need_intent_covers_the_entry_text_and_alerts_need_one() {
    let (t, c) = setup("int-need").await;
    let key = crate::app::orch_key(&t.a.0);
    let id = t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Which price?".into(), tldr: "14 or 16".into(), why: "the listing".into(),
        priority: "urgent".into(), source: key.clone(), status: "open".into(), questions: json!([{"question": "Which price?", "options": [{"label": "14"}, {"label": "16"}]}]), ..Default::default() });
    let eh = sha256_hex(&entry_text("Which price?", "14 or 16", "the listing"));
    let path = format!("/api/v1/workspaces/{}/needs/{id}/answer", t.a.1);
    let answers = r#"[{"answer":"14"}]"#;
    let body = format!(r#"{{"entry_kind":"question","entry_hash":"{eh}","answers":{answers}}}"#);
    // Unsigned on an alert entry: intent_required (S4).
    let (code, _, b) = t.req(&c, "POST", &path, &json!({"answers": [{"answer": "14"}]}).to_string(), "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")), "{b}");
    // Over a stale text: stale_view (S1).
    let stale = sha256_hex(&entry_text("Which price?", "reworded", "the listing"));
    let sbody = format!(r#"{{"entry_kind":"question","entry_hash":"{stale}","answers":{answers}}}"#);
    let (code, v) = intent(&t, &c, "POST", &path, "need", Some(&t.a.1), &need_parts(&id, "question", &stale, "answer", answers), &sbody).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    let (code, v) = intent(&t, &c, "POST", &path, "need", Some(&t.a.1), &need_parts(&id, "question", &eh, "answer", answers), &body).await;
    assert_eq!(code, 200, "{v}");
}

#[tokio::test]
async fn a_phone_revokes_itself_only_with_an_intent() {
    let (t, c) = setup("int-revoke").await;
    let (code, _, b) = t.req(&c, "DELETE", "/api/v1/clients/me", "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")));
    let (code, v) = intent(&t, &c, "DELETE", "/api/v1/clients/me", "revoke", None, &[], "").await;
    assert_eq!(code, 200, "{v}");
    let (code, _, b) = t.req(&c, "GET", "/api/v1/me", "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("revoked_client")));
}

/// C3 (external review): a sign key paired without 0.7.2's native Allow never signs, and
/// marking it native in state.json makes the client unverified at the next start.
#[tokio::test]
async fn only_native_allow_keys_sign_intents() {
    let (t, _) = setup("int-native").await;
    let old = t.pair(43, &[(&t.a.1, &["read", "stop"])], true);
    let (code, v) = intent(&t, &old, "PUT", &format!("/api/v1/workspaces/{}/pauses/outbound", t.a.1), "control", Some(&t.a.1), &control_parts("pause", "outbound"), r#"{"paused":true}"#).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert!(v["message"].as_str().unwrap().contains("pair it again"));
    // Enrolling decide without the dialog's press is refused.
    let line = t.app.client_enroll_begin("sneaky", "phone", None).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let shown = t.app.client_enroll_bundle(&super::clients::tests::bundle(&t.install, &ch, &super::clients::tests::key(44), Some(&super::clients::tests::key(144)))).unwrap();
    let g = std::collections::BTreeMap::from([(t.a.1.clone(), vec!["decide".to_string()])]);
    let fp = shown["fingerprint"].as_str().unwrap();
    assert!(t.app.client_enroll_confirm(fp, &g, None).unwrap_err().contains("native"));
    assert!(t.app.client_enroll_confirm(fp, &g, Some(crate::native_allow::HardwareAllow::for_test("ZZZZZ-ZZZZZ", &g, None))).is_err(), "a press for another fingerprint");
    // Editing state.json to mark an old client native: unverified at the next start.
    t.app.store.lock().unwrap().clients.iter_mut().find(|x| x.id == old.id).unwrap().native_allow = true;
    t.app.clients_verify();
    assert!(t.app.store.lock().unwrap().clients.iter().find(|x| x.id == old.id).unwrap().unverified);
}

/// B2: a reference phone recomputes payload_hash from the fields it shows, so a fake
/// server that rewords an item but relays the real hash gets no signature.
#[test]
fn the_reference_phone_refuses_a_reworded_item() {
    fn phone_signs(shown: &Value) -> bool {
        let s = |k: &str| shown[k].as_str().unwrap_or("").to_string();
        let i = crate::queue::QueueItem { hash_v: shown["hash_v"].as_u64().unwrap() as u8, kind: s("type"), line: s("line"), payload: s("payload"),
            who_executes: s("who_executes"), summary: s("summary"), risk: s("risk"), urgent: shown["urgent"].as_bool().unwrap_or(false), tldr: s("tldr"), ..Default::default() };
        crate::queue::content_hash(&i) == s("payload_hash")
    }
    let mut real = json!({"hash_v": 3, "type": "spend", "line": "A", "payload": "$5 ad", "who_executes": "agent", "summary": "Spend $5", "risk": "low", "urgent": false, "tldr": "A $5 ad"});
    let i = crate::queue::QueueItem { hash_v: 3, kind: "spend".into(), line: "A".into(), payload: "$5 ad".into(), who_executes: "agent".into(), summary: "Spend $5".into(), risk: "low".into(), tldr: "A $5 ad".into(), ..Default::default() };
    real["payload_hash"] = json!(crate::queue::content_hash(&i));
    assert!(phone_signs(&real));
    let mut fake = real.clone();
    fake["summary"] = json!("Spend $0.05");
    assert!(!phone_signs(&fake), "a reworded summary with the real hash");
    let _ = intents::KINDS;
}

/// The signature is checked before a stored reply is handed out: a retry of a used nonce
/// with a bad signature gets bad_signature, never the first reply (review-072a LOW).
#[tokio::test]
async fn a_replay_is_answered_only_for_a_valid_signature() {
    let (t, c) = setup("int-replay-sig").await;
    let (id, h) = add_item(&t, "Replay");
    let path = format!("/api/v1/workspaces/{}/queue/{id}/decision", t.a.1);
    let body = json!({"decision": "approve", "payload_hash": h}).to_string();
    let parts = decide_parts(&id, "approve", "", &h, "");
    let (n, now) = (nonce(), crate::store::now() as i64);
    let (code, v) = intent_at(&t, &c, "POST", &path, "decide", Some(&t.a.1), &parts, &body, now, &n).await;
    assert_eq!(code, 200, "{v}");
    // Same header fields and body, signature over other fields.
    let msg = intent_string("decide", &t.install, &c.id, Some(&t.a.1), &decide_parts(&id, "reject", "", &h, "x"), &now.to_string(), &n);
    let bad = sign(c.ssk.as_ref().unwrap(), &msg);
    let hd = format!("Orch-Intent: v=1,kind=decide,client={},ts={now},nonce={n},sig={bad}\r\n", c.id);
    let (code, _, b) = raw(t.port, "POST", &path, &hd, &body).await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("bad_signature")), "{b}");
}

/// Revision ids are never handed out twice, past the 20-revision cap (review-072a LOW).
#[tokio::test]
async fn revision_ids_stay_unique_past_the_cap() {
    let (t, _c) = setup("int-rev-ids").await;
    let (id, _) = add_item(&t, "Many drafts");
    let mut ids = std::collections::HashSet::new();
    for i in 0..25 {
        let (rev, _) = t.app.revision_add(&t.a.0, &id, &format!("board: draft {i}"), "window").unwrap();
        assert!(ids.insert(rev.id.clone()), "{} was handed out twice", rev.id);
    }
    assert_eq!(item(&t, &id).revisions.len(), 20);
}

/// A signed kill switch: `ws` `""` for the client's workspaces, `*` for scope all (which
/// needs stop on "*"); a signature for one can't be used for the other (review-072a LOW).
#[tokio::test]
async fn a_signed_kill_switch_signs_its_scope() {
    let (t, c) = setup("int-kill").await;
    let parts = control_parts("kill_on", "outbound");
    let (code, v) = intent(&t, &c, "PUT", "/api/v1/kill-switch", "control", Some(""), &parts, r#"{"on":true}"#).await;
    assert_eq!((code, v["scope"].as_str(), v["by"].as_str()), (200, Some("workspaces"), Some("user")), "{v}");
    assert!(t.app.store.lock().unwrap().notes(&t.a.0).unwrap().outbound_paused, "A's switch is on");
    assert!(!t.app.store.lock().unwrap().outbound_paused_all);
    // Signed for the client's workspaces, sent as scope all: the string differs.
    let (code, v) = intent(&t, &c, "PUT", "/api/v1/kill-switch", "control", Some(""), &parts, r#"{"on":true,"scope":"all"}"#).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // Scope all, signed as such, needs stop on "*".
    let (code, v) = intent(&t, &c, "PUT", "/api/v1/kill-switch", "control", Some("*"), &parts, r#"{"on":true,"scope":"all"}"#).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("missing_scope")), "{v}");
    let every = t.pair(44, &[("*", &["stop"]), (&t.a.1, &["decide"])], true);
    let (code, v) = intent(&t, &every, "PUT", "/api/v1/kill-switch", "control", Some("*"), &parts, r#"{"on":true,"scope":"all"}"#).await;
    assert_eq!((code, v["scope"].as_str()), (200, Some("all")), "{v}");
    assert!(t.app.store.lock().unwrap().outbound_paused_all);
    // Off is never a control intent (0.7.2b: it's kill_all's, picked by the body).
    let (code, v) = intent(&t, &every, "PUT", "/api/v1/kill-switch", "control", Some("*"), &parts, r#"{"on":false}"#).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert!(t.app.store.lock().unwrap().outbound_paused_all, "still on");
}
