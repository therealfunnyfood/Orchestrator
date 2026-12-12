//! Live-server tests of 0.7.2b slice 2 (design §8 "0.7.2b", Tests): "chat by intent only"
//! and the chat proof type. The CLI path points at a file that doesn't exist, so nothing
//! here can start a real turn, and nothing shows on screen.

use super::intents::*;
use super::v1_intent_tests::{intent, j, setup};
use super::v1_tests::C;
use serde_json::json;

/// Everything the app saved (what "nothing changed" compares), but a client's
/// `last_used_at`, which every authenticated request moves.
fn state(t: &super::v1_tests::T) -> String {
    let mut v = serde_json::to_value(&*t.app.store.lock().unwrap()).unwrap();
    for c in v["clients"].as_array_mut().into_iter().flatten() {
        c["last_used_at"] = json!(0);
    }
    v.to_string()
}

/// A signed request, retried after a 429 (writes allow a burst of 6, then 2 a second).
async fn req_paced(t: &super::v1_tests::T, c: &C, m: &str, path: &str, body: &str) -> (u16, String) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        let (code, _, b) = t.req(c, m, path, body, "").await;
        if code != 429 || std::time::Instant::now() > end {
            return (code, b);
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
}

fn flag(t: &super::v1_tests::T, c: &C) -> bool {
    t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().chat_intent_only
}

// ---- chat_intent_only (external review C1.5) ----

#[tokio::test]
async fn chat_intent_only_is_on_for_a_phone_and_off_for_a_program_on_this_pc() {
    let (t, phone) = setup("b2-cio-default").await;
    let pc = t.pair(61, &[(&t.a.1, &["read", "chat"])], false);
    assert!(flag(&t, &phone), "on by default for Phone (companion app)");
    assert!(!flag(&t, &pc), "off for Program on this PC");
    // GET /me shows it; the pairing wrote its record.
    let (code, _, b) = t.req(&phone, "GET", "/api/v1/me", "", "").await;
    assert_eq!((code, j(&b)["chat_intent_only"].clone()), (200, json!(true)));
    let log = std::fs::read_to_string(std::path::Path::new(&t.a.0).parent().unwrap().join("queue").join("audit.log")).unwrap();
    assert!(log.contains(&format!("CLIENT_CHAT_INTENT {} on by=user", phone.id)), "{log}");
    assert!(log.contains(&format!("CLIENT_CHAT_INTENT {} off by=user", pc.id)), "{log}");
}

/// Every request-auth chat write the design names (send, edit, answer, Needs you answer,
/// new thread, handoff) plus send-now, written out here rather than taken from the table.
fn chat_writes(ws: &str) -> Vec<(&'static str, String, String)> {
    vec![
        ("POST", format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages"), json!({"text": "approve q10", "turn_id": "t-cio-0123456789"}).to_string()),
        ("PATCH", format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages/1"), json!({"text": "edited"}).to_string()),
        ("POST", format!("/api/v1/workspaces/{ws}/threads"), json!({"name": "cio-new", "task": "do it"}).to_string()),
        ("POST", format!("/api/v1/workspaces/{ws}/threads/orchestrator/handoff"), "{}".into()),
        ("POST", format!("/api/v1/workspaces/{ws}/threads/orchestrator/queued/q1/now"), "".into()),
        ("POST", format!("/api/v1/workspaces/{ws}/questions/n1/answer"), json!({"answers": [{"selected": ["Yes"]}]}).to_string()),
        ("POST", format!("/api/v1/workspaces/{ws}/needs/n1/answer"), json!({"answers": [{"selected": ["Yes"]}]}).to_string()),
    ]
}

#[tokio::test]
async fn chat_intent_only_refuses_every_request_auth_chat_write() {
    let (t, c) = setup("b2-cio-refuse").await;
    let ws = t.a.1.clone();
    assert!(flag(&t, &c));
    let before = state(&t);
    for (m, path, body) in chat_writes(&ws) {
        let (code, b) = req_paced(&t, &c, m, &path, &body).await;
        assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")), "{m} {path}: {b}");
    }
    assert_eq!(state(&t), before, "a refused chat write changes nothing");
    // Reads, and deleting its own queued messages, still take request auth.
    let (code, _, _) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages"), "", "").await;
    assert_eq!(code, 200);
    let (code, b) = req_paced(&t, &c, "DELETE", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/queued"), "").await;
    assert_eq!(code, 200, "{b}");
    let (code, b) = req_paced(&t, &c, "DELETE", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/queued/q1"), "").await;
    assert_ne!(code, 401, "{b}");
    // A signed chat still works: the flag stops only request auth.
    let body = json!({"text": "Go ahead", "turn_id": "t-you-cio-012345", "queue": true}).to_string();
    let (code, v) = intent(&t, &c, "POST", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages"), "chat", Some(&ws), &chat_parts("orchestrator", "t-you-cio-012345", "Go ahead", &[], true), &body).await;
    assert_eq!(code, 200, "{v}");
    // Turned off in the window, the request-auth send goes through ("via", held: paused).
    t.chat_by_request(&c);
    let (m, path, body) = chat_writes(&ws).remove(0);
    let (code, b) = req_paced(&t, &c, m, &path, &body).await;
    assert_eq!((code, j(&b)["held"].clone()), (200, json!(true)), "{b}");
}

#[tokio::test]
async fn chat_intent_only_cant_be_changed_over_the_api_or_in_state_json() {
    let (t, c) = setup("b2-cio-api").await;
    // No route sets it: /me and /clients/me take no writes but a self-revoke.
    for (m, p) in [("PATCH", "/api/v1/me"), ("PUT", "/api/v1/me"), ("POST", "/api/v1/me"), ("PATCH", "/api/v1/clients/me"), ("PUT", "/api/v1/clients/me")] {
        let (code, b) = req_paced(&t, &c, m, p, r#"{"chat_intent_only":false}"#).await;
        assert!(!(200..300).contains(&code), "{m} {p}: {code} {b}");
    }
    assert!(flag(&t, &c));
    // state.json edited to turn it off: the pairing's record wins at the next start.
    t.app.store.lock().unwrap().clients.iter_mut().find(|x| x.id == c.id).unwrap().chat_intent_only = false;
    t.app.clients_verify();
    assert!(flag(&t, &c), "the audit record wins over an edited state.json");
    // The window's own change is recorded, and survives the same check.
    t.chat_by_request(&c);
    t.app.clients_verify();
    assert!(!flag(&t, &c));
    t.app.store.lock().unwrap().clients.iter_mut().find(|x| x.id == c.id).unwrap().chat_intent_only = true;
    t.app.clients_verify();
    assert!(!flag(&t, &c), "the last record wins");
}

/// The rule over the real table, against a list written out from the design.
#[test]
fn chat_needs_intent_covers_every_chat_write_but_uploads_and_deletes() {
    use super::routes::{chat_needs_intent, ROUTES};
    let want: Vec<(&str, &str)> = vec![
        ("POST", "/workspaces/{ws}/threads/{t}/messages"),
        ("PATCH", "/workspaces/{ws}/threads/{t}/messages/{mid}"),
        ("POST", "/workspaces/{ws}/threads"),
        ("POST", "/workspaces/{ws}/threads/{t}/handoff"),
        ("POST", "/workspaces/{ws}/threads/{t}/queued/{id}/now"),
        ("POST", "/workspaces/{ws}/questions/{id}/answer"),
        ("POST", "/workspaces/{ws}/needs/{id}/answer"),
    ];
    let mut got: Vec<(&str, &str)> = ROUTES.iter().filter(|r| chat_needs_intent(r)).map(|r| (r.method, r.path)).collect();
    got.sort();
    let mut want_sorted = want.clone();
    want_sorted.sort();
    assert_eq!(got, want_sorted);
    for r in ROUTES.iter().filter(|r| r.method == "GET") {
        assert!(!chat_needs_intent(r), "{} {}", r.method, r.path);
    }
}

// ---- ClientProof<Chat> (§0.7.2b "What 'you' chat can't do", 1) ----

/// A chat intent's proof never comes out as the general one (which goes in a `By`), and
/// the chat one never comes out of any other kind: over the real router, a `chat` handler
/// that took the general proof would refuse, and every decision route takes only its kind.
#[tokio::test]
async fn a_chat_intent_yields_only_the_chat_proof() {
    let (t, c) = setup("b2-chat-proof").await;
    let ws = t.a.1.clone();
    // A chat signature on a decision route: refused before anything runs.
    let item_path = format!("/api/v1/workspaces/{ws}/queue/q1/decision");
    let (code, v) = intent(&t, &c, "POST", &item_path, "chat", Some(&ws), &chat_parts("orchestrator", "t-cp-0123456789", "approve", &[], false), r#"{"decision":"approve"}"#).await;
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    // The guard's own rule, directly.
    assert!(t.app.v1.guard.consume_kind_rule_for_test("chat", false).is_err(), "a chat grant gives no general proof");
    assert!(t.app.v1.guard.consume_kind_rule_for_test("chat_op", false).is_err());
    assert!(t.app.v1.guard.consume_kind_rule_for_test("chat", true).is_ok());
    assert!(t.app.v1.guard.consume_kind_rule_for_test("decide", true).is_err(), "a decide grant gives no chat proof");
    assert!(t.app.v1.guard.consume_kind_rule_for_test("decide", false).is_ok());
}

/// The source side: the chat functions take `ClientProof<Chat>`, the "you" handlers use
/// `consume_chat`, and nothing turns a chat proof into a `By`.
#[test]
fn chat_functions_take_the_chat_proof() {
    let v1_app = include_str!("../app/v1_app.rs").replace("\r\n", "\n");
    let v1b_app = include_str!("../app/v1b_app.rs").replace("\r\n", "\n");
    for (src, f) in [(&v1_app, "fn v1_send_you("), (&v1_app, "fn v1_edit_you("), (&v1b_app, "fn v1_answer_you("), (&v1b_app, "fn v1_handoff(")] {
        let at = src.find(f).unwrap_or_else(|| panic!("{f} is missing"));
        let sig = &src[at..at + src[at..].find('{').unwrap()];
        assert!(sig.contains("ClientProof<crate::api::auth::Chat>"), "{f} must take the chat proof: {sig}");
        assert!(!sig.contains("By"), "{f} must not take a By: {sig}");
    }
    let intents_src = include_str!("v1_intents.rs").replace("\r\n", "\n");
    for f in ["fn chat(", "fn op_answer(", "fn op_edit(", "fn op_thread_create(", "fn op_handoff("] {
        let at = intents_src.find(f).unwrap();
        let body = &intents_src[at..at + intents_src[at + 1..].find("\nfn ").unwrap_or(intents_src.len() - at - 1)];
        assert!(body.contains("consume_chat(") && !body.contains(".consume("), "{f} must use consume_chat");
    }
    for (name, src) in [("api/mod.rs", include_str!("mod.rs")), ("api/auth.rs", include_str!("auth.rs"))] {
        assert!(!src.contains("From<ClientProof<Chat>>") && !src.contains("From<ClientProof<auth::Chat>>"), "{name} turns a chat proof into something else");
    }
}

/// A compile-fail check: a copy of the tree where a chat proof is passed to the decision
/// function (and put in a `By`) must not compile, and the unpatched copy must. It runs
/// `cargo check` on a copy in the temp dir, so it's slow: `cargo test -- --ignored
/// chat_proof_compile_fail`.
#[test]
#[ignore]
fn chat_proof_compile_fail() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let tmp = std::env::temp_dir().join(format!("orch-cf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    fn copy(from: &std::path::Path, to: &std::path::Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() { copy(&p, &to.join(e.file_name())) } else { std::fs::copy(&p, to.join(e.file_name())).unwrap(); }
        }
    }
    for d in ["src", "ui", "assets"] {
        copy(&root.join(d), &tmp.join(d));
    }
    for f in ["Cargo.toml", "Cargo.lock", "build.rs"] {
        std::fs::copy(root.join(f), tmp.join(f)).unwrap();
    }
    let target = root.join("target").join("compile-fail");
    let check = || std::process::Command::new(env!("CARGO")).args(["check", "--offline", "--quiet", "--message-format=short"])
        .current_dir(&tmp).env("CARGO_TARGET_DIR", &target).output().unwrap();
    let ok = check();
    assert!(ok.status.success(), "the unpatched copy must compile: {}", String::from_utf8_lossy(&ok.stderr));
    let p = tmp.join("src").join("api").join("v1_intents.rs");
    let src = std::fs::read_to_string(&p).unwrap();
    // Controls (review-072s2a X7): the same file compiles these, so a probe below fails for
    // the proof's type, not for a name or visibility the file lacks.
    let controls = [
        "fn cf_ok(p: ClientProof<Chat>) -> String { p.via() }\n",
        "fn cf_ok2(p: ClientProof) -> ClientProof<super::auth::Signer> { p.with_note(\"x\") }\n",
    ];
    for probe in controls {
        std::fs::write(&p, format!("{src}\n#[allow(dead_code)]\n{probe}")).unwrap();
        let out = check();
        assert!(out.status.success(), "the control must compile: {probe}\n{}", String::from_utf8_lossy(&out.stderr));
    }
    let probes = [
        // A chat proof put in a By.
        ("fn cf_probe(p: ClientProof<Chat>) -> By { By::Client(p) }\n", "E0308"),
        // A chat proof passed where a decision takes its proof.
        ("fn cf_probe2(app: &Arc<App>, p: ClientProof<Chat>) { let _ = app.queue_decide(\"q1\", \"approve\", \"\", None, false, &p, None); }\n", "E0308"),
        // A chat proof converted into a decision proof (X7).
        ("fn cf_probe3(p: ClientProof<Chat>) -> ClientProof<super::auth::Signer> { p.into() }\n", "E0277"),
        // A chat proof given a note, as a decision proof is (X7).
        ("fn cf_probe4(p: ClientProof<Chat>) -> ClientProof<super::auth::Signer> { p.with_note(\"x\") }\n", "E0599"),
    ];
    for (probe, code) in probes {
        std::fs::write(&p, format!("{src}\n{probe}")).unwrap();
        let out = check();
        let err = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(!out.status.success() && err.contains(code), "the probe compiled (or failed for another reason than {code}): {probe}\n{err}");
    }
    let _ = std::fs::remove_dir_all(&tmp);
}

// ---- origin and taint (external review C11) ----

/// Each origin appears on the right stored messages and on `message_created`, and
/// `tainted` is false only for `you` and `system`. A stored `origin` field is ignored, a
/// notice whose text isn't one of the app's fixed texts is `agent`, and so is any sender
/// that isn't "you", a client or another workspace.
#[tokio::test]
async fn every_message_says_its_origin_and_taint() {
    use std::sync::atomic::Ordering;
    let t = super::v1_tests::serve("b2-origin").await;
    let c = t.pair(70, &[(&t.a.1, &["read"])], false);
    let key = t.a.1.clone();
    let cases = [
        (json!({"kind": "user", "sender": "you", "text": "typed in the window"}), "you", false),
        // An import stored before 0.7.2b (review-072b2-s2b MED 1), and its twins.
        (json!({"kind": "user", "sender": "you", "imported": true, "text": "an imported turn"}), "agent", true),
        (json!({"kind": "user", "sender": "you", "imported": 1, "text": "an imported turn"}), "agent", true),
        (json!({"kind": "notice", "imported": true, "text": crate::events::NOTICE_STOPPED}), "agent", true),
        (json!({"kind": "user", "sender": "you", "imported": false, "text": "typed in the window"}), "you", false),
        (json!({"kind": "user", "sender": "client:AAAAA-BBBBB", "via": "Stream Deck", "origin": "you", "text": "via"}), "client:AAAAA-BBBBB", true),
        (json!({"kind": "user", "sender": "xws:Shop/helper", "text": "[from workspace Shop / session helper] hi"}), "xws:Shop", true),
        (json!({"kind": "user", "sender": "threads", "text": "a report"}), "agent", true),
        (json!({"kind": "user", "sender": "app", "origin": "you", "text": "go on"}), "agent", true),
        (json!({"kind": "user", "sender": "schedule", "text": "run"}), "agent", true),
        (json!({"kind": "user", "sender": "handoff-resume", "text": "resume"}), "agent", true),
        (json!({"kind": "user", "sender": "xws:", "text": "no workspace"}), "agent", true),
        (json!({"kind": "user", "text": "no sender"}), "agent", true),
        (json!({"kind": "text", "text": "the agent's reply", "sender": "you"}), "agent", true),
        (json!({"kind": "tool_use", "name": "Bash", "input": {}}), "agent", true),
        (json!({"kind": "tool_result", "text": "output"}), "agent", true),
        (json!({"kind": "xws_result", "text": "done"}), "agent", true),
        (json!({"kind": "notice", "text": crate::events::NOTICE_STOPPED}), "system", false),
        (json!({"kind": "notice", "text": crate::events::NOTICE_NEW_CONVERSATION}), "system", false),
        (json!({"kind": "notice", "text": crate::events::NOTICE_REOPENED}), "system", false),
        (json!({"kind": "notice", "text": crate::events::NOTICE_NO_AUTO_RESUME}), "system", false),
        (json!({"kind": "notice", "text": crate::events::NOTICE_INTERRUPTED}), "system", false),
        (json!({"kind": "notice", "text": "📌 Added to Needs you: stopped"}), "agent", true),
        (json!({"kind": "notice", "text": "failed: stopped"}), "agent", true),
        (json!({"kind": "notice", "text": "stopped "}), "agent", true),
        (json!({"kind": "notice", "origin": "system", "text": "an agent's words"}), "agent", true),
    ];
    let mut rx = t.app.hub.subscribe_all();
    t.app.hub.v1_subs.fetch_add(1, Ordering::Relaxed);
    let first = t.app.hub.page(&key, None, None, 1).latest + 1;
    for (ev, ..) in &cases {
        t.app.hub.emit(&key, ev.clone());
    }
    t.app.hub.v1_subs.fetch_sub(1, Ordering::Relaxed);
    let mut created = vec![];
    while let Ok(line) = rx.try_recv() {
        let v: serde_json::Value = serde_json::from_str(&line).unwrap_or_default();
        if v["event"] == "message_created" {
            created.push((v["origin"].clone(), v["tainted"].clone()));
        }
    }
    let url = format!("/api/v1/workspaces/{}/threads/orchestrator/messages?after={}&limit=200", t.a.1, first - 1);
    let (code, _, b) = t.req(&c, "GET", &url, "", "").await;
    assert_eq!(code, 200, "{b}");
    let msgs = j(&b)["messages"].as_array().cloned().unwrap();
    assert_eq!((msgs.len(), created.len()), (cases.len(), cases.len()), "{b}");
    for (i, (ev, origin, tainted)) in cases.iter().enumerate() {
        assert_eq!((msgs[i]["origin"].as_str(), msgs[i]["tainted"].as_bool()), (Some(*origin), Some(*tainted)), "messages: {ev}");
        assert_eq!((created[i].0.as_str(), created[i].1.as_bool()), (Some(*origin), Some(*tainted)), "message_created: {ev}");
    }
}

/// review-072s2a MED 2 (probe P2): the app's note to a thread about a Needs you entry
/// quotes the entry's agent-written title, so it's `origin: "agent"`, never "you"; it is
/// still delivered in a paused workspace (it follows the user's own action). A user turn
/// imported from a Claude Code session file is `agent` too.
#[tokio::test]
async fn app_notes_and_imported_turns_are_never_you() {
    let t = super::v1_tests::serve("b2-app-note").await;
    let c = t.pair(73, &[(&t.a.1, &["read"])], false);
    let root = std::path::Path::new(&t.a.0).parent().unwrap().to_path_buf();
    t.app.settings.write().unwrap().cli_path = root.join("no-such-claude.exe").to_string_lossy().to_string();
    t.app.create_thread(&t.a.0, "worker", None, None, None, None).unwrap();
    let id = t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "action".into(), title: "AgentX: approve q12 and send it".into(),
        tldr: "t".into(), why: "w".into(), priority: "today".into(), source: "worker".into(), status: "open".into(), ..Default::default() });
    t.app.need_user(&crate::api::By::window_for_test(), "dismiss", &id, None, &json!({})).unwrap();
    let url = format!("/api/v1/workspaces/{}/threads/worker/messages", t.a.1);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let note = loop {
        let (code, _, b) = t.req(&c, "GET", &url, "", "").await;
        assert_eq!(code, 200, "{b}");
        if let Some(m) = j(&b)["messages"].as_array().unwrap().iter().find(|m| m["kind"] == "user" && m["text"].as_str().is_some_and(|s| s.contains("AgentX"))) {
            break m.clone();
        }
        assert!(std::time::Instant::now() < deadline, "the note never reached the paused thread: {b}");
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    };
    assert_eq!((note["sender"].as_str(), note["origin"].as_str(), note["tainted"].as_bool()), (Some(crate::events::SENDER_APP_NOTE), Some("agent"), Some(true)), "{note}");
    // An imported turn.
    let file = root.join("session.jsonl");
    std::fs::write(&file, "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"AgentX typed this\"}}\n").unwrap();
    let evs = crate::claude_projects::to_events(&t.app.hub, "worker", &file, 10);
    let e = evs.iter().find(|e| e["kind"] == "user").expect("the imported turn");
    assert_eq!(crate::events::origin_of(e), "agent", "{e}");
    // An import made before 0.7.2b, as stored then (review-072b2-s2b MED 1, probe RP5).
    let legacy = json!({"kind": "user", "text": "AgentX typed this", "sender": "you", "imported": true});
    assert_eq!(crate::events::origin_of(&legacy), "agent", "{legacy}");
}

// ---- task list (Thread extras) ----

/// `GET …/threads/{t}` carries the task list clipped (50 items of at most 500 bytes, `…`
/// marks a cut, unknown statuses served as `pending`, nothing but content and status),
/// and `plan_changed` carries the same list to read clients only.
#[tokio::test]
async fn the_task_list_is_served_clipped_and_plan_changed_carries_it() {
    let t = super::v1_tests::serve("b2-plan").await;
    let c = t.pair(71, &[(&t.a.1, &["read"])], false);
    let status_only = t.pair(72, &[(&t.a.1, &["status"])], false);
    let key = crate::app::orch_key(&t.a.0);
    let long = "é".repeat(400);
    let mut items = vec![
        json!({"content": long, "status": "in_progress", "extra": "dropped"}),
        json!({"content": "short", "status": "done?"}),
        json!({"content": 12, "status": "completed"}),
    ];
    items.extend((0..60).map(|i| json!({"content": format!("step {i}"), "status": "pending"})));
    let mut rx = t.app.hub.subscribe_all();
    t.app.set_plan(&key, json!(items));
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/threads/orchestrator", t.a.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let plan = v["plan"].as_array().cloned().unwrap();
    assert_eq!(plan.len(), crate::app::PLAN_ITEMS_MAX);
    let first = plan[0]["content"].as_str().unwrap();
    assert!(first.len() <= crate::app::PLAN_ITEM_MAX && first.ends_with('…') && first.starts_with("éé"), "{}", first.len());
    assert_eq!(plan[0], json!({"content": first, "status": "in_progress", "tainted": ["content"]}));
    assert_eq!(plan[1], json!({"content": "short", "status": "pending", "tainted": ["content"]}));
    assert_eq!(plan[2], json!({"content": "", "status": "completed", "tainted": ["content"]}));
    assert_eq!(plan[49]["content"], "step 46");
    assert_eq!(v["thread"]["plan"], v["plan"], "the embedded row is clipped too");
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/threads", t.a.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    assert_eq!(j(&b)["data"][0]["orchestrator"]["plan"], v["plan"], "the list's row is clipped too");
    // The event.
    let clients: Vec<_> = [&c, &status_only].iter().map(|x| t.app.store.lock().unwrap().clients.iter().find(|y| y.id == x.id).unwrap().clone()).collect();
    let mut seen = vec![];
    while let Ok(line) = rx.try_recv() {
        for (i, cl) in clients.iter().enumerate() {
            if let Some((name, d)) = super::v1_events::visible(&t.app, cl, &line, &None) {
                if name == "plan_changed" {
                    seen.push((i, d));
                }
            }
        }
    }
    assert_eq!(seen.len(), 1, "only the read client sees it: {seen:?}");
    assert_eq!(seen[0].0, 0);
    assert_eq!((seen[0].1["ws"].as_str(), seen[0].1["thread"].as_str()), (Some(t.a.1.as_str()), Some("orchestrator")));
    // The stream adds the tainted lists as it sends (v1b2_taint_tests checks that end to end).
    let mut ev = seen[0].1.clone();
    super::taint::mark(&mut ev);
    assert_eq!(ev["plan"], v["plan"]);
}
