//! Live-server tests of 0.7.3 (docs/api-design.md "0.7.3: settings, spend and budget from
//! the phone", Tests). A reference phone signs each `setting` / `spend` / `setreq` string
//! from the typed fields it shows; the server rebuilds it from the body, its state and the
//! stored request. The CLI path points at a file that doesn't exist, so nothing here can
//! start a real turn, and nothing shows on screen.

use super::clients::tests::sign;
use super::intents::intent_string;
use super::settings_v1::{change_parts, fields_hash, find, setreq_parts};
use super::v1_intent_tests::{intent, j, setup};
use super::v1_tests::{nonce, raw, C, T};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

const ALL: &[&str] = &["read", "stop", "chat", "settings", "spend"];

/// The reference phone's fields_hash: over the op's fields, without the router's
/// `tainted` list the views add to every object (it's not a field).
fn fh(op: &str, f: &Value) -> String {
    let mut f = f.clone();
    if let Value::Object(m) = &mut f {
        m.remove("tainted");
    }
    fields_hash(find(op).unwrap(), &f).unwrap()
}

/// The op's current fields and hash, as `GET …/settings/v1` shows them.
fn cur(t: &T, op: &str, ws: Option<&str>, target: &str) -> (Value, String) {
    let f = t.app.settings_fields(find(op).unwrap(), ws, target).unwrap_or_else(|e| panic!("{op}: {}", e.message));
    let h = fh(op, &f);
    (f, h)
}

/// A served app with A's settings and spending switches on (and the app-wide pair when
/// `star`), and a phone granted read, stop, chat, settings and spend in A (and settings,
/// spend, read and stop on "*" when `star`).
async fn s_setup(name: &str, star: bool) -> (T, C) {
    let (t, _) = setup(name).await;
    {
        let mut st = t.app.store.lock().unwrap();
        let n = st.notes_mut(&t.a.0);
        n.phone_settings = true;
        n.phone_spend = true;
        st.phone_settings_all = star;
        st.phone_spend_all = star;
    }
    let mut g: Vec<(&str, &[&str])> = vec![(&t.a.1, ALL)];
    if star {
        g.push(("*", &["read", "stop", "settings", "spend"]));
    }
    let c = t.pair(61, &g, true);
    (t, c)
}

fn ws_path(t: &T, op: &str) -> String {
    if find(op).unwrap().at == super::settings_v1::Where::App { "/api/v1/settings".into() } else { format!("/api/v1/workspaces/{}/settings", t.a.1) }
}

/// Sign a change as `kind` and send it (old hash, target and fields as given).
async fn put(t: &T, c: &C, op: &str, kind: &str, target: &str, fields: &Value, old: &str) -> (u16, Value) {
    let app = find(op).unwrap().at == super::settings_v1::Where::App;
    let ws = if app { "*".to_string() } else { t.a.1.clone() };
    let body = json!({"target": target, "fields": fields, "old_hash": old}).to_string();
    intent(t, c, "PUT", &format!("{}/{op}", ws_path(t, op)), kind, Some(&ws), &change_parts(op, target, old, &fh(op, fields)), &body).await
}

/// `put` signed with any key (a read_key, say) under any kind.
async fn put_signed_by(t: &T, c: &C, key: &p256::ecdsa::SigningKey, op: &str, kind: &str, fields: &Value, old: &str) -> (u16, Value) {
    let ts = crate::store::now() as i64;
    let n = nonce();
    let body = json!({"fields": fields, "old_hash": old}).to_string();
    let msg = intent_string(kind, &t.install, &c.id, Some(&t.a.1), &change_parts(op, "", old, &fh(op, fields)), &ts.to_string(), &n);
    let h = format!("Orch-Intent: v=1,kind={kind},client={},ts={ts},nonce={n},sig={}\r\n", c.id, sign(key, &msg));
    let (code, _, b) = raw(t.port, "PUT", &format!("{}/{op}", ws_path(t, op)), &h, &body).await;
    (code, if b.is_empty() { json!({}) } else { j(&b) })
}

/// A reply object without the protocol's per-object `tainted` lists (phone-client-protocol
/// §10), as the phone reads it before it hashes the fields it shows.
fn untaint(mut v: Value) -> Value {
    match &mut v {
        Value::Object(m) => {
            m.remove("tainted");
            for x in m.values_mut() {
                *x = untaint(x.take());
            }
        }
        Value::Array(a) => {
            for x in a.iter_mut() {
                *x = untaint(x.take());
            }
        }
        _ => {}
    }
    v
}

fn err_of(r: &(u16, Value)) -> (u16, String) {
    (r.0, r.1["error"].as_str().unwrap_or("").to_string())
}

fn audit(ws: &str) -> String {
    std::fs::read_to_string(std::path::Path::new(ws).join("queue").join("audit.log")).unwrap_or_default()
}

/// Every `settings_changed` event the hub has sent since `rx` subscribed.
fn changed(rx: &mut tokio::sync::broadcast::Receiver<String>) -> Vec<Value> {
    let mut out = vec![];
    while let Ok(l) = rx.try_recv() {
        let v: Value = serde_json::from_str(&l).unwrap_or_default();
        if v["event"] == "settings_changed" {
            out.push(v);
        }
    }
    out
}

/// Granting settings or spend opens the native Allow dialog, as decide does: without its
/// hardware press for this fingerprint the pairing is refused.
#[tokio::test]
async fn settings_and_spend_grants_need_the_native_allow() {
    let (t, _) = setup("s3-native").await;
    let line = t.app.client_enroll_begin("phone two", "phone", None).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let shown = t.app.client_enroll_bundle(&super::clients::tests::bundle(&t.install, &ch, &super::clients::tests::key(45), Some(&super::clients::tests::key(145)))).unwrap();
    let fp = shown["fingerprint"].as_str().unwrap();
    for s in ["settings", "spend"] {
        let g = std::collections::BTreeMap::from([(t.a.1.clone(), vec!["read".to_string(), s.to_string()])]);
        assert!(t.app.client_enroll_confirm(fp, &g, None).unwrap_err().contains("native"), "{s} without the dialog");
        assert!(t.app.client_enroll_ask(fp, &g).unwrap().is_some_and(|a| a.workspaces.contains("biz-a")), "the dialog names the workspace for {s}");
    }
    let g = std::collections::BTreeMap::from([(t.a.1.clone(), vec!["settings".to_string(), "spend".to_string()])]);
    let c = t.app.client_enroll_confirm(fp, &g, Some(crate::native_allow::HardwareAllow::for_test(fp, &g, None))).unwrap();
    assert_eq!(c["native_allow"], true);
    // A program on this PC (no sign_key) can't hold them at all.
    assert!(super::clients::check_grants(&g, &[t.a.1.clone()], false).unwrap_err().contains("phone"));
}

/// A budget change: signed over the typed fields, made through the window's own function
/// (same state, same audit line, same `settings_changed` as the window), then refused as
/// stale; the wrong kind, a chat signature and a read_key signature are `bad_signature`.
#[tokio::test]
async fn a_spend_change_is_made_like_the_window_and_signed_for_its_kind() {
    let (t, c) = s_setup("s3-budget", false).await;
    let (_, h0) = cur(&t, "budget", Some(&t.a.0), "");
    let new = json!({"day": 1250, "week": 5000});
    // The wrong kind, a chat signature, a read_key signature: nothing happens.
    assert_eq!(err_of(&put(&t, &c, "budget", "setting", "", &new, &h0).await), (401, "bad_signature".into()));
    assert_eq!(err_of(&put(&t, &c, "budget", "chat", "", &new, &h0).await), (401, "bad_signature".into()));
    assert_eq!(err_of(&put_signed_by(&t, &c, &c.sk, "budget", "spend", &new, &h0).await), (401, "bad_signature".into()));
    assert_eq!(t.app.store.lock().unwrap().notes(&t.a.0).unwrap().budget_day, 0.0);

    let mut rx = t.app.hub.subscribe_all();
    let r = put(&t, &c, "budget", "spend", "", &new, &h0).await;
    assert_eq!(r.0, 200, "{}", r.1);
    let phone_state = {
        let st = t.app.store.lock().unwrap();
        let n = st.notes(&t.a.0).unwrap();
        (n.budget_day, n.budget_week)
    };
    assert_eq!(phone_state, (12.5, 50.0));
    let a = audit(&t.a.0);
    assert!(a.contains("SETTING budget by=user via=client:"), "{a}");
    let ev = changed(&mut rx);
    assert_eq!(ev, [json!({"kind": "v1", "event": "settings_changed", "op": "budget", "ws": t.a.1, "target": ""})]);

    // The same change in the window: same state, same setter audit line, same event.
    t.app.set_budget_in(&t.a.0, 1.0, 2.0).unwrap();
    changed(&mut rx);
    t.app.set_budget_in(&t.a.0, 12.5, 50.0).unwrap();
    let st = t.app.store.lock().unwrap().notes(&t.a.0).map(|n| (n.budget_day, n.budget_week)).unwrap();
    assert_eq!(st, phone_state);
    assert_eq!(changed(&mut rx), ev);
    assert_eq!(audit(&t.a.0).matches("BUDGET CAPS SET day=$12.50 week=$50.00 by=user").count(), 2);

    // The phone's view is now stale (not a bad signature: the suspect count stays).
    let bad = t.app.v1.guard.bad_sig_count(&c.id);
    let r = put(&t, &c, "budget", "spend", "", &json!({"day": 1, "week": 2}), &h0).await;
    assert_eq!(err_of(&r), (409, "stale_view".into()));
    assert_eq!(t.app.v1.guard.bad_sig_count(&c.id), bad, "the stale view isn't a bad signature");
}

/// App-wide ops need the scope on "*" and the app-wide switch (a workspace's switch doesn't
/// open them); the decisions switch doesn't gate settings; each switch off answers
/// settings_off / spend_off at once; turning one on over the API is window_only.
#[tokio::test]
async fn switches_and_star_gate_the_ops() {
    let (t, c) = s_setup("s3-switch", true).await;
    let (_, hb) = cur(&t, "busy", None, "");
    // A client without "*": missing_scope.
    let only_a = t.pair(62, &[(&t.a.1, ALL)], true);
    assert_eq!(err_of(&put(&t, &only_a, "busy", "setting", "", &json!({"on": true, "until": 0}), &hb).await), (403, "missing_scope".into()));
    // The app-wide switch off: settings_off, though A's switch is on.
    t.app.store.lock().unwrap().phone_settings_all = false;
    assert_eq!(err_of(&put(&t, &c, "busy", "setting", "", &json!({"on": true, "until": 0}), &hb).await), (403, "settings_off".into()));
    t.app.store.lock().unwrap().phone_settings_all = true;
    // The decisions switch off doesn't block a settings change.
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_decide = false;
    let r = put(&t, &c, "busy", "setting", "", &json!({"on": true, "until": 0}), &hb).await;
    assert_eq!(r.0, 200, "{}", r.1);
    assert!(t.app.store.lock().unwrap().busy_on);
    let (_, hl) = cur(&t, "lesson_scope", Some(&t.a.0), "");
    let r = put(&t, &c, "lesson_scope", "setting", "", &json!({"scope": "none"}), &hl).await;
    assert_eq!(r.0, 200, "{}", r.1);
    // Turning a switch on over the API: window_only, app-wide or per workspace.
    for (path, body) in [("/api/v1/phone", r#"{"settings":true}"#), ("/api/v1/phone", r#"{"spend":true}"#),
        (&*format!("/api/v1/workspaces/{}/phone", t.a.1), r#"{"settings":true}"#), (&*format!("/api/v1/workspaces/{}/phone", t.a.1), r#"{"spend":true}"#)] {
        let (code, _, b) = t.req(&c, "PUT", path, body, "").await;
        assert_eq!((code, j(&b)["error"].clone()), (403, json!("window_only")), "{path} {body}");
    }
    // PUT /phone {settings:false}: the next app-wide change is refused at once.
    let (_, hb) = cur(&t, "busy", None, "");
    let (code, _, b) = t.req(&c, "PUT", "/api/v1/phone", r#"{"settings":false}"#, "").await;
    assert_eq!(code, 200, "{b}");
    assert_eq!(err_of(&put(&t, &c, "busy", "setting", "", &json!({"on": false, "until": 0}), &hb).await), (403, "settings_off".into()));
    // …and A's spend switch off over the API: spend_off at once; A's settings still work.
    let (_, h0) = cur(&t, "budget", Some(&t.a.0), "");
    let (code, _, b) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/phone", t.a.1), r#"{"spend":false}"#, "").await;
    assert_eq!(code, 200, "{b}");
    assert_eq!(err_of(&put(&t, &c, "budget", "spend", "", &json!({"day": 1, "week": 1}), &h0).await), (403, "spend_off".into()));
    let (_, hl) = cur(&t, "lesson_scope", Some(&t.a.0), "");
    assert_eq!(put(&t, &c, "lesson_scope", "setting", "", &json!({"scope": "type"}), &hl).await.0, 200);
    let a = audit(&t.a.0);
    assert!(a.contains("PHONE SPENDING OFF by="), "{a}");
    // The window turns one on; a client never can.
    assert!(t.app.set_phone_switch(&crate::api::By::Window(crate::test_seal()), super::settings_v1::Kind::Spend, Some(&t.a.0), true).is_ok());
    assert!(t.app.phone_switch_on(super::settings_v1::Kind::Spend, Some(&t.a.0)));
}

/// `notes`, `lessons` and the never-ops have no route; an agent's request for a never-op
/// is window_only.
#[tokio::test]
async fn notes_lessons_and_never_ops_have_no_route() {
    let (t, c) = s_setup("s3-never", true).await;
    for op in ["notes", "lessons", "permission", "xws", "set_workspace_kind", "api_key", "vault", "cli_path", "orch_backend", "user.api_key", "user.orch_model"] {
        for (path, ws) in [(format!("/api/v1/settings/{op}"), "*".to_string()), (format!("/api/v1/workspaces/{}/settings/{op}", t.a.1), t.a.1.clone())] {
            let body = json!({"fields": {}, "old_hash": ""}).to_string();
            let (code, v) = intent(&t, &c, "PUT", &path, "setting", Some(&ws), &change_parts(op, "", "", ""), &body).await;
            assert_eq!((code, v["error"].as_str()), (404, Some("not_found")), "{path}: {v}");
        }
    }
    // A workspace op under the app-wide route (and the reverse) is not found either.
    let (code, _) = intent(&t, &c, "PUT", "/api/v1/settings/budget", "spend", Some("*"), &change_parts("budget", "", "", ""), r#"{"old_hash":""}"#).await;
    assert_eq!(code, 404);
    let (code, _) = intent(&t, &c, "PUT", &format!("/api/v1/workspaces/{}/settings/busy", t.a.1), "setting", Some(&t.a.1), &change_parts("busy", "", "", ""), r#"{"old_hash":""}"#).await;
    assert_eq!(code, 404);
    // An agent asks for the permission level: listed as window_only, answered never.
    let (app, key) = (t.app.clone(), t.a.1.clone());
    let h = tokio::spawn(async move { app.request_setting_change_with(&key, &json!({"setting": "permission", "value": "manual", "why": "tests"}), Duration::from_secs(20)).await });
    let req = wait_request(&t, &c).await;
    assert_eq!(req["window_only"], true, "{req}");
    let id = req["id"].as_str().unwrap();
    let body = json!({"decision": "approve", "fields": {}, "old_hash": ""}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/setting-requests/{id}/answer", t.a.1), "setreq", Some(&t.a.1), &setreq_parts(id, "permission", "", "", "", "approve"), &body).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("window_only")), "{v}");
    t.app.setreq_user("deny", &json!({"id": id})).unwrap();
    assert!(h.await.unwrap().is_err());
}

/// The first waiting request `GET …/setting-requests` lists (polled: the agent's request
/// is raised on another task).
async fn wait_request(t: &T, c: &C) -> Value {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        let (code, _, b) = t.req(c, "GET", &format!("/api/v1/workspaces/{}/setting-requests", t.a.1), "", "").await;
        assert_eq!(code, 200, "{b}");
        if let Some(r) = untaint(j(&b))["requests"].as_array().and_then(|a| a.first().cloned()) {
            return r;
        }
        assert!(Instant::now() < end, "no request appeared");
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
}

/// An agent's setting request answered by a `setreq` intent. The op and target come from
/// the stored request: a signature naming another target is `bad_signature`; the right one
/// approves through the window's own path.
#[tokio::test]
async fn a_setting_request_is_answered_for_its_stored_target() {
    let (t, c) = s_setup("s3-setreq", false).await;
    let (app, key) = (t.app.clone(), t.a.1.clone());
    let h = tokio::spawn(async move { app.request_setting_change_with(&key, &json!({"setting": "budget_day", "value": 30, "why": "tests"}), Duration::from_secs(20)).await });
    let req = wait_request(&t, &c).await;
    assert_eq!((req["op"].as_str(), req["kind"].as_str(), req["target"].as_str()), (Some("budget"), Some("spend"), Some("")), "{req}");
    assert_eq!(req["new_fields"], json!({"day": 3000, "week": 0}));
    let (id, old, new) = (req["id"].as_str().unwrap(), req["old_hash"].as_str().unwrap(), req["new_hash"].as_str().unwrap());
    assert_eq!(new, fh("budget", &req["new_fields"]));
    let path = format!("/api/v1/workspaces/{}/setting-requests/{id}/answer", t.a.1);
    let body = json!({"decision": "approve", "fields": req["new_fields"], "old_hash": old}).to_string();
    // Signed for target "A" (the stored target is empty): bad_signature, nothing changes.
    let (code, v) = intent(&t, &c, "POST", &path, "setreq", Some(&t.a.1), &setreq_parts(id, "budget", "A", old, new, "approve"), &body).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // Signed as a spend change of the same fields: bad_signature too.
    let (code, _) = intent(&t, &c, "POST", &path, "spend", Some(&t.a.1), &setreq_parts(id, "budget", "", old, new, "approve"), &body).await;
    assert_eq!(code, 401);
    assert_eq!(t.app.store.lock().unwrap().notes(&t.a.0).unwrap().budget_day, 0.0);
    // The op's own switch gates the answer (the workspace's spend switch for budget).
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_spend = false;
    let (code, v) = intent(&t, &c, "POST", &path, "setreq", Some(&t.a.1), &setreq_parts(id, "budget", "", old, new, "approve"), &body).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("spend_off")), "{v}");
    t.app.store.lock().unwrap().notes_mut(&t.a.0).phone_spend = true;
    let (code, v) = intent(&t, &c, "POST", &path, "setreq", Some(&t.a.1), &setreq_parts(id, "budget", "", old, new, "approve"), &body).await;
    assert_eq!(code, 200, "{v}");
    assert!(h.await.unwrap().unwrap().starts_with("applied"));
    assert_eq!(t.app.store.lock().unwrap().notes(&t.a.0).unwrap().budget_day, 30.0);
    let a = audit(&t.a.0);
    assert!(a.contains(&format!("SETTING budget request {id} approved by=user via=client:")), "{a}");
}

/// A setting request answered over a changed setting is stale_view.
#[tokio::test]
async fn a_setting_request_over_a_changed_setting_is_stale() {
    let (t, c) = s_setup("s3-setreq-stale", false).await;
    let (app, key) = (t.app.clone(), t.a.1.clone());
    let h = tokio::spawn(async move { app.request_setting_change_with(&key, &json!({"setting": "plan_api_mix", "value": 7, "why": "tests"}), Duration::from_secs(20)).await });
    let req = wait_request(&t, &c).await;
    let (id, old, new) = (req["id"].as_str().unwrap(), req["old_hash"].as_str().unwrap(), req["new_hash"].as_str().unwrap());
    t.app.set_mix_in(&t.a.0, 3);
    let body = json!({"decision": "approve", "fields": req["new_fields"], "old_hash": old}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/setting-requests/{id}/answer", t.a.1), "spend", Some(&t.a.1), &setreq_parts(id, "mix", "", old, new, "approve"), &body).await;
    assert_eq!(code, 401, "the kind is setreq: {v}");
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/setting-requests/{id}/answer", t.a.1), "setreq", Some(&t.a.1), &setreq_parts(id, "mix", "", old, new, "approve"), &body).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    assert_eq!(t.app.mix_in(&t.a.0), 3);
    t.app.setreq_user("deny", &json!({"id": id})).unwrap();
    assert!(h.await.unwrap().is_err());
}

/// A setting request whose setting moved before the phone loaded it (the list shows
/// `stale: true` and the current fields as old): approving it is stale_view, never a 200
/// that changes nothing (review-073a MED 2, the `!r.fresh` guard).
#[tokio::test]
async fn a_setting_request_that_moved_before_the_phone_loaded_it_is_stale() {
    let (t, c) = s_setup("s3-setreq-moved", false).await;
    let (app, key) = (t.app.clone(), t.a.1.clone());
    let h = tokio::spawn(async move { app.request_setting_change_with(&key, &json!({"setting": "plan_api_mix", "value": 7, "why": "tests"}), Duration::from_secs(20)).await });
    wait_request(&t, &c).await;
    t.app.set_mix_in(&t.a.0, 3);
    let req = wait_request(&t, &c).await;
    assert_eq!(req["stale"], true, "{req}");
    let (id, old, new) = (req["id"].as_str().unwrap(), req["old_hash"].as_str().unwrap(), req["new_hash"].as_str().unwrap());
    let body = json!({"decision": "approve", "fields": req["new_fields"], "old_hash": old}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/setting-requests/{id}/answer", t.a.1), "setreq", Some(&t.a.1), &setreq_parts(id, "mix", "", old, new, "approve"), &body).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    assert_eq!(t.app.mix_in(&t.a.0), 3);
    assert!(!h.is_finished(), "the request is still waiting for the window");
    t.app.setreq_user("deny", &json!({"id": id})).unwrap();
    assert!(h.await.unwrap().is_err());
}

/// Approving a request with fields other than the ones it asks for (signed over the body's
/// own hash, so the signature verifies) is stale_view, and nothing changes (review-073a
/// MED 2, the new-hash guard).
#[tokio::test]
async fn a_setting_request_answered_with_other_fields_is_refused() {
    let (t, c) = s_setup("s3-setreq-other", false).await;
    let (app, key) = (t.app.clone(), t.a.1.clone());
    let h = tokio::spawn(async move { app.request_setting_change_with(&key, &json!({"setting": "budget_day", "value": 30, "why": "tests"}), Duration::from_secs(20)).await });
    let req = wait_request(&t, &c).await;
    let (id, old) = (req["id"].as_str().unwrap(), req["old_hash"].as_str().unwrap());
    let other = json!({"day": 900000, "week": 0});
    assert_ne!(other, req["new_fields"]);
    let body = json!({"decision": "approve", "fields": other, "old_hash": old}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{}/setting-requests/{id}/answer", t.a.1), "setreq", Some(&t.a.1), &setreq_parts(id, "budget", "", old, &fh("budget", &other), "approve"), &body).await;
    assert_eq!((code, v["error"].as_str()), (409, Some("stale_view")), "{v}");
    assert_eq!(t.app.store.lock().unwrap().notes(&t.a.0).unwrap().budget_day, 0.0);
    assert!(!h.is_finished(), "the request is still waiting for the window");
    t.app.setreq_user("deny", &json!({"id": id})).unwrap();
    assert!(h.await.unwrap().is_err());
}

/// A change of workspace kind turns every phone switch of that workspace off (fail
/// closed: what settings and spend cover depends on the kind), not only decisions
/// (review-073a LOW 3).
#[tokio::test]
async fn a_kind_change_turns_the_settings_and_spend_switches_off() {
    let (t, _) = s_setup("s3-kind", false).await;
    assert_eq!(t.app.workspace(), t.a.0);
    t.app.set_workspace_kind("development").unwrap();
    let st = t.app.store.lock().unwrap().notes(&t.a.0).cloned().unwrap();
    assert_eq!((st.phone_decide, st.phone_settings, st.phone_spend), (false, false, false));
    let a = audit(&t.a.0);
    assert!(a.contains("PHONE SETTINGS OFF (the workspace kind changed)") && a.contains("PHONE SPENDING OFF (the workspace kind changed)"), "{a}");
}

/// Pairing a phone for settings or spend opens the native Allow window as decide does:
/// client_enroll_ask (the window's pairing arm opens the dialog exactly when it's Some)
/// says so for each of them alone, and not for grants without them (review-073a MED 1:
/// the arm checked decide only, so such a pairing could never succeed).
#[tokio::test]
async fn pairing_for_settings_or_spend_alone_opens_the_native_allow() {
    let (t, _) = setup("s3-ask").await;
    let line = t.app.client_enroll_begin("phone three", "phone", None).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let shown = t.app.client_enroll_bundle(&super::clients::tests::bundle(&t.install, &ch, &super::clients::tests::key(46), Some(&super::clients::tests::key(146)))).unwrap();
    let fp = shown["fingerprint"].as_str().unwrap();
    let g = |s: &[&str]| std::collections::BTreeMap::from([(t.a.1.clone(), s.iter().map(|x| x.to_string()).collect::<Vec<_>>())]);
    for s in ["settings", "spend", "decide"] {
        let ask = t.app.client_enroll_ask(fp, &g(&["read", s])).unwrap();
        assert!(ask.is_some_and(|a| a.workspaces.contains("biz-a")), "{s} alone opens the dialog, naming the workspace");
    }
    assert!(t.app.client_enroll_ask(fp, &g(&["read", "stop", "act", "chat"])).unwrap().is_none(), "no dialog without them");
}

/// Schedules reach chat: without chat in the workspace missing_scope; another workspace's
/// thread 400; a phone-made schedule's message is sent "via" the client, never "you".
#[tokio::test]
async fn schedules_need_chat_their_own_threads_and_send_via() {
    let (t, c) = s_setup("s3-sched", false).await;
    t.app.store.lock().unwrap().threads.push(crate::store::ThreadRow { name: "elsewhere".into(), workspace: t.b.0.clone(), ..Default::default() });
    let no_chat = t.pair(63, &[(&t.a.1, &["read", "settings"])], true);
    let (_, h0) = cur(&t, "schedule", Some(&t.a.0), "");
    let f = |thread: &str| json!({"time": "09:00", "days": "Mon,Wed", "message": "phone run\nline two", "thread": thread, "enabled": true});
    assert_eq!(err_of(&put(&t, &no_chat, "schedule", "setting", "", &f(""), &h0).await), (403, "missing_scope".into()));
    assert_eq!(err_of(&put(&t, &c, "schedule", "setting", "", &f("elsewhere"), &h0).await).0, 400);
    let r = put(&t, &c, "schedule", "setting", "", &f(""), &h0).await;
    assert_eq!(r.0, 200, "{}", r.1);
    let s = t.app.store.lock().unwrap().notes(&t.a.0).unwrap().schedules[0].clone();
    let fp = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().fingerprint.clone();
    assert_eq!((s.origin.as_str(), s.via.as_str(), s.message.as_str(), s.days.as_slice()), (format!("client:{fp}").as_str(), "client 61", "phone run\nline two", &[0u8, 2][..]));
    // The view round-trips: the phone's fields hash equals the stored schedule's.
    assert_eq!(cur(&t, "schedule", Some(&t.a.0), &s.id).1, fh("schedule", &f("")));
    // Due now: its message is queued "via" the client.
    {
        let mut st = t.app.store.lock().unwrap();
        let n = st.notes_mut(&t.a.0);
        n.paused = false;
        let x = &mut n.schedules[0];
        x.time = chrono::Local::now().format("%H:%M").to_string();
        x.days.clear();
    }
    let mut rx = t.app.hub.subscribe_all();
    t.app.schedule_tick();
    let end = Instant::now() + Duration::from_secs(5);
    let mut seen = vec![];
    while Instant::now() < end {
        while let Ok(l) = rx.try_recv() {
            if l.contains("phone run") {
                seen.push(l);
            }
        }
        if !seen.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!seen.is_empty(), "the scheduled message was never sent");
    for l in &seen {
        assert!(l.contains(&format!("client:{fp}")) && !l.contains("\"sender\":\"you\"") && !l.contains("\"origin\":\"you\""), "{l}");
    }
    // Removing it: every field absent, the schedule id as target.
    let (_, hs) = cur(&t, "schedule", Some(&t.a.0), &s.id);
    let r = put(&t, &c, "schedule", "setting", &s.id, &json!({}), &hs).await;
    assert_eq!(r.0, 200, "{}", r.1);
    assert!(t.app.store.lock().unwrap().notes(&t.a.0).unwrap().schedules.is_empty());
}

/// Lines: a signature for one line can't change another, even when their fields hash the
/// same (the target is signed).
#[tokio::test]
async fn a_line_change_is_bound_to_its_target() {
    let (t, c) = s_setup("s3-line", false).await;
    let f = json!({"name": "Mugs", "status": "testing", "weekly_budget": 2500, "kill_criteria": "no sales\nin 2 weeks", "start": "2026-12-01", "end": ""});
    for id in ["L1", "L2"] {
        let (_, h) = cur(&t, "line", Some(&t.a.0), id);
        assert_eq!(put(&t, &c, "line", "spend", id, &f, &h).await.0, 200);
    }
    let (_, h1) = cur(&t, "line", Some(&t.a.0), "L1");
    assert_eq!(h1, cur(&t, "line", Some(&t.a.0), "L2").1, "same fields, same hash");
    let killed = json!({"name": "Mugs", "status": "killed", "weekly_budget": 2500, "kill_criteria": "no sales\nin 2 weeks", "start": "2026-12-01", "end": ""});
    // Signed for L1, sent for L2.
    let body = json!({"target": "L2", "fields": killed, "old_hash": h1}).to_string();
    let (code, v) = intent(&t, &c, "PUT", &format!("/api/v1/workspaces/{}/settings/line", t.a.1), "spend", Some(&t.a.1), &change_parts("line", "L1", &h1, &fh("line", &killed)), &body).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert!(t.app.store.lock().unwrap().notes(&t.a.0).unwrap().lines.iter().all(|l| l.status == "testing"));
    assert_eq!(put(&t, &c, "line", "spend", "L2", &killed, &h1).await.0, 200);
}

/// thread_model (design clarification): a thread of that workspace only (the orchestrator
/// is window_only), cloud backends only, and a checked model id.
#[tokio::test]
async fn thread_model_takes_a_thread_a_cloud_backend_and_a_checked_model() {
    let (t, c) = s_setup("s3-model", false).await;
    t.app.store.lock().unwrap().threads.push(crate::store::ThreadRow { name: "worker".into(), workspace: t.a.0.clone(), backend: "plan".into(), ..Default::default() });
    let (_, h) = cur(&t, "thread_model", Some(&t.a.0), "worker");
    let f = |b: &str, m: &str| json!({"backend": b, "model": m, "effort": "high"});
    // The orchestrator: window_only (its model and backend are app-wide).
    let body = json!({"target": "orchestrator", "fields": f("api", ""), "old_hash": h}).to_string();
    let (code, v) = intent(&t, &c, "PUT", &format!("/api/v1/workspaces/{}/settings/thread_model", t.a.1), "setting", Some(&t.a.1), &change_parts("thread_model", "orchestrator", &h, &fh("thread_model", &f("api", ""))), &body).await;
    assert_eq!((code, v["error"].as_str()), (403, Some("window_only")), "{v}");
    // A local model the window could pick: still refused from the phone (no local backend).
    {
        let mut st = t.app.settings.write().unwrap();
        st.local_enabled = true;
        st.local_models = vec!["qwen-test".into()];
    }
    assert_eq!(put(&t, &c, "thread_model", "setting", "worker", &f("local", "qwen-test"), &h).await.0, 400, "no local backend");
    assert_eq!(t.app.store.lock().unwrap().get("worker").unwrap().backend, "plan");
    assert_eq!(put(&t, &c, "thread_model", "setting", "worker", &f("api", "--dangerously-skip"), &h).await.0, 400, "a flag as a model");
    assert_eq!(put(&t, &c, "thread_model", "setting", "worker", &f("api", "model with spaces"), &h).await.0, 400);
    let r = put(&t, &c, "thread_model", "setting", "worker", &f("api", "claude-sonnet-5-6"), &h).await;
    assert_eq!(r.0, 200, "{}", r.1);
    let row = t.app.store.lock().unwrap().get("worker").cloned().unwrap();
    assert_eq!((row.backend.as_str(), row.model.as_str(), row.effort.as_str()), ("api", "claude-sonnet-5-6", "high"));
}

/// The views: app-wide ops on "*" (read on "*" needed), workspace ops per workspace, each
/// with the fields_hash the phone recomputes.
#[tokio::test]
async fn the_views_list_each_op_with_its_hash() {
    let (t, c) = s_setup("s3-view", true).await;
    let (code, _, b) = t.req(&c, "GET", "/api/v1/settings/v1", "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = untaint(j(&b));
    let ops: Vec<&str> = v["ops"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert!(ops.contains(&"busy") && ops.contains(&"user.theme") && !ops.contains(&"budget"), "{ops:?}");
    for o in v["ops"].as_array().unwrap() {
        assert_eq!(o["fields_hash"].as_str().unwrap(), fh(o["op"].as_str().unwrap(), &o["fields"]));
    }
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/settings/v1", t.a.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    assert_eq!(v["switches"], json!({"settings": true, "spend": true}));
    let ops: Vec<&str> = v["ops"].as_array().unwrap().iter().map(|o| o["op"].as_str().unwrap()).collect();
    assert!(ops.contains(&"budget") && ops.contains(&"capacity") && !ops.contains(&"busy"), "{ops:?}");
    let only_a = t.pair(64, &[(&t.a.1, &["read"])], true);
    let (code, _, b) = t.req(&only_a, "GET", "/api/v1/settings/v1", "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("missing_scope")));
}
