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
