//! Edit access over the live API: a power taken away stops at once on an open event
//! stream, and the phone's chat refusals name the workspace and both fixes (design §1.3).

use super::intents::chat_parts;
use super::v1_intent_tests::intent;
use super::v1_tests::serve;
use serde_json::json;
use std::collections::BTreeMap;

/// A stream opened with read on A stops showing A's events once Edit access takes that
/// read away (the stream doesn't keep the grants it opened with).
#[tokio::test]
async fn a_power_removed_mid_stream_stops_delivery() {
    let t = serve("grants-sse").await;
    let c = t.pair(71, &[(&t.a.1, &["read"]), (&t.b.1, &["read"])], false);
    let mut st = super::v1_stream_tests::open(&t, &c, "/api/v1/events").await;
    t.app.business_event(&t.a.0, "item_created", None, json!({"text": "from A before"}));
    let evs = st.until("from A before").await;
    assert!(format!("{evs:?}").contains("from A before"), "read on A showed nothing: {evs:?}");
    let only_b = BTreeMap::from([(t.b.1.clone(), vec!["read".to_string()])]);
    t.app.client_set_grants(&crate::test_seal(), &c.id, &only_b, None).unwrap();
    t.app.business_event(&t.a.0, "item_created", None, json!({"text": "from A after"}));
    t.app.business_event(&t.b.0, "item_created", None, json!({"text": "from B after"}));
    let evs = st.until("from B after").await;
    assert!(format!("{evs:?}").contains("from B after"), "{evs:?}");
    assert!(!format!("{evs:?}").contains("from A after"), "a removed read still streamed: {evs:?}");
}

/// The chat refusals keep their codes (the phone matches on them) and say what to do:
/// the workspace's name, Edit access, and its Phone decisions switch.
#[tokio::test]
async fn chat_refusals_name_the_workspace_and_both_fixes() {
    let t = serve("grants-403").await;
    let name = t.app.v1_ws(&t.a.1).unwrap().name;
    let ws = t.a.1.clone();
    let target = format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages");
    let send = |turn: &'static str| (chat_parts("orchestrator", turn, "hi", &[], false), json!({"text": "hi", "turn_id": turn}).to_string());
    let says_both = |m: &str| m.contains(&format!("\"{name}\"")) && m.contains("Edit access") && m.contains("Phone decisions");
    // Switch off: decisions_off.
    let c = t.pair(72, &[(&t.a.1, &["read", "chat", "decide"])], true);
    let (parts, body) = send("t-grants-0000001");
    let (code, v) = intent(&t, &c, "POST", &target, "chat", Some(&ws), &parts, &body).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("decisions_off")), "{v}");
    assert!(says_both(v["message"].as_str().unwrap_or("")), "{v}");
    // Switch on, no chat in the workspace (decide on it, chat nowhere): missing_scope.
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_decide = true;
    let d = t.pair(73, &[("*", &["read"]), (&t.a.1, &["decide"])], true);
    let (parts, body) = send("t-grants-0000002");
    let (code, v) = intent(&t, &d, "POST", &target, "chat", Some(&ws), &parts, &body).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("missing_scope")), "{v}");
    assert!(says_both(v["message"].as_str().unwrap_or("")), "{v}");
}
