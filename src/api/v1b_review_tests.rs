//! Regression tests for review-072b2-s1's findings on 0.7.2b slice 1 (docs/review-log-api.md).
//! Each was seen failing on 3aaf02f. Nothing here starts a real turn or shows on screen.

use super::intents::*;
use super::v1_intent_tests::{intent, setup};
use crate::phone::sha256_hex;
use serde_json::json;

/// MED 1: `POST …/needs/{id}/%61nswer` is the `answer` row, not the `{action}` row. A
/// `need` signature on a non-alert entry, from a client with no `chat` scope, changes
/// nothing however the path spells "answer" (probe P1).
#[tokio::test]
async fn an_encoded_answer_is_the_answer_route() {
    let (t, _) = setup("rv-pct-answer").await;
    let c = t.pair(71, &[(&t.a.1, &["read", "decide"])], true);
    let key = crate::app::orch_key(&t.a.0);
    let id = t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Which colour?".into(), tldr: "red or blue".into(), why: String::new(),
        priority: "normal".into(), source: key.clone(), status: "open".into(), questions: json!([{"question": "Which colour?", "options": [{"label": "red"}, {"label": "blue"}]}]), ..Default::default() });
    let eh = sha256_hex(&entry_text("Which colour?", "red or blue", ""));
    let answers = r#"[{"answer":"red"}]"#;
    let body = format!(r#"{{"entry_kind":"question","entry_hash":"{eh}","answers":{answers}}}"#);
    for word in ["answer", "%61nswer", "%61%6E%73%77%65%72", "answe%72"] {
        let path = format!("/api/v1/workspaces/{}/needs/{id}/{word}", t.a.1);
        let (code, v) = intent(&t, &c, "POST", &path, "need", Some(&t.a.1), &need_parts(&id, "question", &eh, "answer", answers), &body).await;
        assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{word}: {v}");
        assert_eq!(t.app.need_get_for_test(&id).status, "open", "{word}: the entry must stay open");
    }
    // The route table can't alias either: the decoded word picks the literal row.
    let (r, _) = super::v1::match_route("POST", &format!("/workspaces/{}/needs/{id}/%61nswer", t.a.1)).unwrap();
    assert_eq!(r.path, "/workspaces/{ws}/needs/{id}/answer");
}

/// MED 2: a chat_op `need_answer` signs only the entry text, which doesn't bind a
/// question's options. An entry that carries questions is refused on the needs route
/// (`409 use_questions_route`, nonce unused, nothing answered), even when a fake server
/// reworded an option the signature doesn't cover (probe P2); the same entry answers on
/// `/questions/{id}/answer`, where question_hash binds the options.
#[tokio::test]
async fn a_need_answer_on_an_entry_with_questions_goes_to_the_questions_route() {
    let (t, c) = setup("rv-need-q").await;
    let key = crate::app::orch_key(&t.a.0);
    let qs = json!([{"question": "Which plan?", "options": [{"label": "A", "description": "deletes the old data"}, {"label": "B", "description": "writes a backup first"}]}]);
    let id = t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Which plan?".into(), tldr: "Which plan?".into(), why: String::new(),
        priority: "today".into(), source: key, status: "open".into(), questions: qs.clone(), ..Default::default() });
    let eh = sha256_hex(&entry_text("Which plan?", "Which plan?", ""));
    let answers = r#"[{"selected":["B"]}]"#;
    let body = format!(r#"{{"answers":{answers},"subject":"{eh}"}}"#);
    let n = format!("n{}", super::clients::random_crockford(20));
    let path = format!("/api/v1/workspaces/{}/needs/{id}/answer", t.a.1);
    let (code, v) = super::v1_intent_tests::intent_at(&t, &c, "POST", &path, "chat_op", Some(&t.a.1), &chat_op_parts("need_answer", "", &id, &eh, answers), &body, crate::store::now() as i64, &n).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("use_questions_route")), "{v}");
    assert_eq!(t.app.need_get_for_test(&id).status, "open");
    assert!(!t.app.v1.guard.intent_nonce_used(&c.id, &n), "a refusal at check 11 leaves the nonce unused");
    // Through /questions, bound by question_hash: it works.
    let qh = question_hash(&typed_questions(&qs).unwrap());
    let qbody = format!(r#"{{"answers":{answers},"subject":"{qh}"}}"#);
    let qpath = format!("/api/v1/workspaces/{}/questions/{id}/answer", t.a.1);
    let (code, v) = intent(&t, &c, "POST", &qpath, "chat_op", Some(&t.a.1), &chat_op_parts("answer", "", &id, &qh, answers), &qbody).await;
    assert_eq!(code, 200, "{v}");
}

/// LOW 1: a "you" handoff (chat_op) in a paused business workspace runs there: the worker
/// takes it off the queue (probe P3 found it still queued), while the window's own,
/// unsigned handoff path still waits there as before.
#[tokio::test]
async fn a_you_handoff_runs_in_a_paused_workspace() {
    let (t, c) = setup("rv-handoff").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    assert!(t.app.is_paused(&t.a.0));
    let hp = format!("/api/v1/workspaces/{ws}/threads/orchestrator/handoff");
    let (code, v) = intent(&t, &c, "POST", &hp, "chat_op", Some(&ws), &chat_op_parts("handoff", "orchestrator", "", "", ""), "{}").await;
    assert_eq!(code, 200, "{v}");
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while t.app.queued_roles_for_test(&key).iter().any(|r| r == "handoff") {
        assert!(std::time::Instant::now() < end, "the signed handoff is still queued in the paused workspace");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    // The unsigned path (the window's handoff()) is unchanged: it waits while paused.
    let key_b = crate::app::orch_key(&t.b.0);
    assert!(t.app.is_paused(&t.b.0));
    t.app.handoff(&key_b).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    assert_eq!(t.app.queued_roles_for_test(&key_b), vec!["handoff".to_string()]);
}

/// LOW 2: "you" chat needs `chat` **and** `decide` for every chat_op op, not only send and
/// handoff. Each request is otherwise valid (a live question with its real hash, an entry
/// with its real text hash), so only the scope check refuses it (R5, R6).
#[tokio::test]
async fn every_chat_op_needs_chat_and_decide() {
    let (t, _) = setup("rv-op-scope").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    let qs = json!([{"question": "Ship it?", "options": [{"label": "yes"}, {"label": "no"}]}]);
    let (app, k2, q2) = (t.app.clone(), key.clone(), qs.clone());
    let _h = tokio::spawn(async move { app.ask_user_with(&k2, q2, json!({})).await });
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let qid = loop {
        if let Some(n) = t.app.store.lock().unwrap().needs.iter().find(|n| n.status == "open" && n.questions == qs).cloned() {
            break n.id;
        }
        assert!(std::time::Instant::now() < end, "the question never appeared");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    let qh = question_hash(&typed_questions(&qs).unwrap());
    let nid = t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Go?".into(), tldr: "go".into(), why: String::new(),
        priority: "today".into(), source: key, status: "open".into(), ..Default::default() });
    let eh = sha256_hex(&entry_text("Go?", "go", ""));
    let answers = r#"[{"selected":["yes"]}]"#;
    let epoch = t.app.v1_epoch(&crate::app::orch_key(&t.a.0));
    for (seed, scopes) in [(72u8, &["read", "decide"][..]), (73, &["read", "chat"][..])] {
        let c = t.pair(seed, &[(&ws, scopes)], true);
        let cases = [
            ("answer", format!("/api/v1/workspaces/{ws}/questions/{qid}/answer"), "POST", chat_op_parts("answer", "", &qid, &qh, answers), format!(r#"{{"answers":{answers},"subject":"{qh}"}}"#)),
            ("need_answer", format!("/api/v1/workspaces/{ws}/needs/{nid}/answer"), "POST", chat_op_parts("need_answer", "", &nid, &eh, answers), format!(r#"{{"answers":{answers},"subject":"{eh}"}}"#)),
            ("edit", format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages/1"), "PATCH", chat_op_parts("edit", "orchestrator", "1", &epoch, "new"), format!(r#"{{"text":"new","subject":"{epoch}"}}"#)),
            ("thread_create", format!("/api/v1/workspaces/{ws}/threads"), "POST", chat_op_parts("thread_create", "", &thread_create_ref("scope-t", "", "", ""), "", ""), r#"{"name":"scope-t"}"#.to_string()),
        ];
        for (op, path, m, parts, body) in cases {
            let (code, v) = intent(&t, &c, m, &path, "chat_op", Some(&ws), &parts, &body).await;
            // Without decide there's no native Allow, so that phone can't sign at all.
            let want = if scopes.contains(&"decide") { (403, Some("missing_scope")) } else { (401, Some("bad_signature")) };
            assert_eq!((code, v["error"].as_str()), want, "{op} with {scopes:?}: {v}");
        }
    }
    assert_eq!(t.app.need_get_for_test(&nid).status, "open");
    assert_eq!(t.app.need_get_for_test(&qid).status, "open");
}

/// LOW 3: `kill_all`'s resuming set is checked again inside the write. A set that moved
/// after step 11 (here: a workspace paused on its own between the check and the run)
/// changes nothing: the switch stays on (R1).
#[tokio::test]
async fn the_resuming_set_is_checked_again_inside_the_write() {
    let (t, _) = setup("rv-kill-recheck").await;
    {
        let mut st = t.app.store.lock().unwrap();
        st.outbound_paused_all = true;
        st.notes_mut(&t.a.0).outbound_paused = false;
    }
    let h = t.app.v1_kill_resumes_hash();
    assert!(t.app.v1_kill_all_check(&h).is_ok());
    // The set moves between the check and the write.
    t.app.store.lock().unwrap().notes_mut(&t.a.0).outbound_paused = true;
    let r = t.app.v1_kill_all_run(&super::By::window_for_test(), &h);
    assert_eq!(r.err().map(|e| e.code), Some("stale_view"));
    assert!(t.app.store.lock().unwrap().outbound_paused_all, "the kill switch must stay on");
    // With the set as signed, it runs.
    let h2 = t.app.v1_kill_resumes_hash();
    assert!(t.app.v1_kill_all_run(&super::By::window_for_test(), &h2).is_ok());
    assert!(!t.app.store.lock().unwrap().outbound_paused_all);
}

/// LOW 4: a question with a field the phone can't show as text isn't signable: a number
/// for a label, a missing `question`, a non-bool `multi_select` give `None` (and `403
/// window_only` on the route); `null` counts as absent (R8).
#[test]
fn typed_questions_refuse_non_text_fields() {
    let refused = [
        json!([{"question": "Q", "options": [{"label": 12}]}]),
        json!([{"question": "Q", "options": [{"label": "a", "description": 3}]}]),
        json!([{"question": 7, "options": []}]),
        json!([{"options": [{"label": "a"}]}]),
        json!([{"question": "Q", "options": [{"description": "no label"}]}]),
        json!([{"question": "Q", "multi_select": "yes"}]),
        json!([{"question": "Q", "header": ["h"]}]),
        json!({"question": "Q"}),
    ];
    for q in &refused {
        assert!(typed_questions(q).is_none(), "{q}");
    }
    let ok = typed_questions(&json!([{"question": "Q", "header": null, "options": [{"label": "a", "description": null}]}])).unwrap();
    assert_eq!((ok[0].header.as_str(), ok[0].options[0].1.as_str()), ("", ""));
}

#[tokio::test]
async fn a_question_with_a_numeric_label_is_window_only() {
    let (t, c) = setup("rv-window-only").await;
    let key = crate::app::orch_key(&t.a.0);
    let qs = json!([{"question": "Which?", "options": [{"label": 14}, {"label": "16"}]}]);
    let (app, k2, q2) = (t.app.clone(), key.clone(), qs.clone());
    let _h = tokio::spawn(async move { app.ask_user_with(&k2, q2, json!({})).await });
    let end = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let id = loop {
        if let Some(n) = t.app.store.lock().unwrap().needs.iter().find(|n| n.status == "open" && n.questions == qs).cloned() {
            break n.id;
        }
        assert!(std::time::Instant::now() < end, "the question never appeared");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    // What a phone that read the number as "" would sign.
    let subject = question_hash(&[TypedQuestion { header: String::new(), question: "Which?".into(), multi_select: None, options: vec![(String::new(), String::new()), ("16".into(), String::new())] }]);
    let answers = r#"[{"selected":["16"]}]"#;
    let body = format!(r#"{{"answers":{answers},"subject":"{subject}"}}"#);
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/questions/{id}/answer", t.a.1), "chat_op", Some(&t.a.1), &chat_op_parts("answer", "", &id, &subject, answers), &body).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("window_only")), "{v}");
    assert_eq!(t.app.need_get_for_test(&id).status, "open");
}

/// LOW 5: every intent on an entry refuses it by the same rule the list marks it by: the
/// entry text **or** its questions over 512 KiB. A `chat_op` `answer` on an entry whose
/// `why` is too long, and a `need` answer on an alert whose question is too long, both
/// give `409 too_long_for_phone` and change nothing.
#[tokio::test]
async fn too_long_for_phone_is_one_rule_for_every_intent() {
    let (t, c) = setup("rv-too-long").await;
    let key = crate::app::orch_key(&t.a.0);
    let big = "z".repeat(crate::app::PHONE_HASHED_MAX + 1);
    let short_qs = json!([{"question": "Ok?", "options": [{"label": "yes"}]}]);
    let long_why = t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Ok?".into(), tldr: "ok".into(), why: big.clone(),
        priority: "today".into(), source: key.clone(), status: "open".into(), questions: short_qs.clone(), ..Default::default() });
    let long_qs = json!([{"question": "Pay?", "options": [{"label": "yes", "description": big.clone()}]}]);
    let alert = t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Pay?".into(), tldr: "pay".into(), why: String::new(),
        priority: "urgent".into(), source: key, status: "open".into(), questions: long_qs, ..Default::default() });
    let answers = r#"[{"selected":["yes"]}]"#;
    // Both are listed as too long.
    let (_, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/needs", t.a.1), "", "").await;
    let listed: serde_json::Value = serde_json::from_str(&b).unwrap();
    for id in [&long_why, &alert] {
        let e = listed["data"]["open"].as_array().unwrap().iter().find(|e| e["id"] == id.as_str()).unwrap();
        assert_eq!(e["too_long_for_phone"], json!(true), "{id}");
    }
    let qh = question_hash(&typed_questions(&short_qs).unwrap());
    let body = format!(r#"{{"answers":{answers},"subject":"{qh}"}}"#);
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/questions/{long_why}/answer", t.a.1), "chat_op", Some(&t.a.1), &chat_op_parts("answer", "", &long_why, &qh, answers), &body).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("too_long_for_phone")), "answer: {v}");
    let eh = sha256_hex(&entry_text("Pay?", "pay", ""));
    let nbody = format!(r#"{{"entry_kind":"question","entry_hash":"{eh}","answers":{answers}}}"#);
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/needs/{alert}/answer", t.a.1), "need", Some(&t.a.1), &need_parts(&alert, "question", &eh, "answer", answers), &nbody).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("too_long_for_phone")), "need: {v}");
    assert_eq!(t.app.need_get_for_test(&long_why).status, "open");
    assert_eq!(t.app.need_get_for_test(&alert).status, "open");
}
