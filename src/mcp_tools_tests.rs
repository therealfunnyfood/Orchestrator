//! Tests of the MCP tool table (mcp_tools.rs) through the MCP endpoint itself.

use crate::app::App;
use serde_json::{json, Value};
use std::sync::Arc;

const GOLDEN: &str = "tests/fixtures/mcp_tools_golden.json";

async fn tools_list(app: &Arc<App>, key: &str) -> Value {
    let r = crate::mcp::handle(app, key, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
    r["result"]["tools"].clone()
}

/// The full tools/list of every kind of caller: (kind, tools).
async fn lists_per_caller() -> Vec<(&'static str, Value)> {
    let (app, ws, orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    let ck = app.command_key();
    assert!(app.is_command(&ck));
    let mut out = vec![];
    // v1_test_app's workspace is a business one.
    out.push(("business_orchestrator", tools_list(&app, &orch).await));
    out.push(("business_thread", tools_list(&app, "w1").await));
    out.push(("unknown_key", tools_list(&app, "t-ghost").await));
    out.push(("command_chat", tools_list(&app, &ck).await));
    app.set_workspace_kind("development").unwrap();
    out.push(("dev_orchestrator", tools_list(&app, &orch).await));
    out.push(("dev_thread", tools_list(&app, "w1").await));
    out
}

/// The order of a JSON schema enum carries no meaning; batch's list of batchable tools is
/// built from the tool table's order, so it's compared as a set.
fn normalise(mut tools: Value) -> Value {
    for t in tools.as_array_mut().unwrap() {
        if t["name"] == "batch" {
            let e = &mut t["inputSchema"]["properties"]["calls"]["items"]["properties"]["tool"]["enum"];
            let mut v: Vec<String> = e.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
            v.sort();
            *e = json!(v);
        }
    }
    tools
}

/// The fixture's shape: {"lists": {kind: [names in order]}, "schemas": {name: tool}}. Every
/// caller kind is offered the same schema for a tool, so each is kept once.
fn fixture(now: &[(&str, Value)]) -> Value {
    let names = |v: &Value| v.as_array().unwrap().iter().map(|t| t["name"].clone()).collect::<Vec<_>>();
    let lists: serde_json::Map<String, Value> = now.iter().map(|(k, v)| (k.to_string(), json!(names(v)))).collect();
    let mut schemas = serde_json::Map::new();
    for (kind, tools) in now {
        for t in tools.as_array().unwrap() {
            let name = t["name"].as_str().unwrap().to_string();
            if let Some(seen) = schemas.get(&name) {
                assert_eq!(seen, t, "{kind} is offered another schema for {name}");
            }
            schemas.insert(name, t.clone());
        }
    }
    json!({"lists": lists, "schemas": schemas})
}

/// Private sessions are offered exactly the tools (names, order, schemas) they were offered
/// before the tool table: the fixture was generated from the dispatcher before the move.
/// Regenerate only on a reviewed tool change: set MCP_GOLDEN_WRITE=1 and run this test.
#[tokio::test]
async fn golden_tool_lists_unchanged() {
    let now: Vec<(&str, Value)> = lists_per_caller().await.into_iter().map(|(k, v)| (k, normalise(v))).collect();
    let got = fixture(&now);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN);
    if std::env::var("MCP_GOLDEN_WRITE").as_deref() == Ok("1") {
        std::fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
        return;
    }
    let want: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(got["lists"].as_object().unwrap().len(), now.len());
    for (kind, _) in &now {
        assert_eq!(got["lists"][kind], want["lists"][kind], "{kind}: the tool names or their order changed");
    }
    assert_eq!(got["lists"], want["lists"], "a caller kind was added or removed");
    for (name, t) in want["schemas"].as_object().unwrap() {
        assert_eq!(&got["schemas"][name], t, "{name}: its schema changed");
    }
    assert_eq!(got["schemas"], want["schemas"], "a tool was added");
}

// ---- Exposure (A3b) ----

use crate::exposure::{test_share, Exposure};
use crate::mcp::test_rpc::{list, tool};
use crate::mcp_tools::{may_call, TOOLS};

/// The shared allowlist exactly as the plan lists it (§4 A3). stop_thread isn't on it until
/// the kill fix lands (V4).
const SHARED: [&str; 26] = [
    "approve", "ask_user", "update_plan", "show_media", "message_orchestrator", "request_user_action", "list_needs_you",
    "dismiss_need", "batch", "spawn_thread", "send_to_thread", "list_threads", "read_thread", "wait_for_threads",
    "configure_thread", "set_estimate", "task_create", "task_update", "task_split", "brain_search", "brain_read",
    "brain_write", "pipeline_update", "queue_item", "list_approved", "complete_item",
];

fn sorted<'a>(v: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut v: Vec<String> = v.into_iter().map(str::to_string).collect();
    v.sort();
    v
}

/// Every tool is classified: it's in the reviewed allowlist, it's offered in private
/// workspaces (as before the table), and the tools offered in shared ones are exactly SHARED.
#[test]
fn every_tool_classified() {
    let table = sorted(TOOLS.iter().map(|t| t.name));
    assert_eq!(table, sorted(crate::mcp::MCP_TOOL_ALLOWLIST), "the table and MCP_TOOL_ALLOWLIST differ");
    for t in TOOLS {
        assert!(t.exposure.contains(&Exposure::Private), "{} isn't offered in private workspaces", t.name);
        assert!(t.exposure.iter().all(|e| [Exposure::Private, Exposure::Shared].contains(e)));
    }
    let shared = sorted(TOOLS.iter().filter(|t| t.exposure.contains(&Exposure::Shared)).map(|t| t.name));
    assert_eq!(shared, sorted(SHARED), "the shared allowlist changed");
}

async fn batch_entries(app: &Arc<App>, key: &str, calls: Value) -> Vec<Value> {
    let (err, text) = tool(app, key, "batch", json!({"calls": calls})).await;
    assert!(!err, "{text}");
    serde_json::from_str::<Value>(text.split_once('\n').unwrap().1).unwrap().as_array().unwrap().clone()
}

/// A session of a shared workspace is offered only SHARED, and calling anything else is
/// refused directly (the gate) and inside a batch (batch_one's own check).
#[tokio::test]
async fn shared_session_cannot_call_unlisted_tool() {
    let (app, ws, orch) = crate::app::v1_test_app();
    assert!(may_call(&app, &orch, "plan_usage").is_ok(), "private first");
    test_share(&ws);
    assert_eq!(app.exposure_of(&orch), Exposure::Shared);
    // tools/list: the business workspace's orchestrator would be offered all of SHARED.
    assert_eq!(sorted(list(&app, &orch).await.iter().map(String::as_str)), sorted(SHARED));
    // Direct: every tool off the list is refused by the gate.
    for t in TOOLS.iter().filter(|t| !SHARED.contains(&t.name)) {
        let e = may_call(&app, &orch, t.name).err().unwrap_or_else(|| panic!("{} callable in a shared workspace", t.name));
        assert_eq!(e, format!("{} isn't available in a shared workspace", t.name));
    }
    let (err, text) = tool(&app, &orch, "plan_usage", json!({})).await;
    assert!(err && text == "error: plan_usage isn't available in a shared workspace", "{text}");
    // Batch: every batchable tool off the list is refused by batch_one; a listed one runs.
    let off: Vec<&str> = crate::mcp_tools::batchable().into_iter().filter(|t| !SHARED.contains(t)).collect();
    assert!(off.len() >= 5);
    let mut calls: Vec<Value> = off.iter().map(|t| json!({"tool": t})).collect();
    calls.truncate(9);
    calls.push(json!({"tool": "list_threads"}));
    let e = batch_entries(&app, &orch, json!(calls)).await;
    for (c, r) in calls.iter().zip(&e).take(calls.len() - 1) {
        assert_eq!(r["error"], format!("{} isn't offered in a shared workspace", c["tool"].as_str().unwrap()), "{r}");
    }
    assert_eq!(e.last().unwrap()["ok"], true, "{e:?}");
    // configure_thread: allowed, but not its model argument.
    let (err, text) = tool(&app, &orch, "configure_thread", json!({"name": "x", "model": "m"})).await;
    assert!(err && text.contains("model is the host's choice"), "{text}");
}

fn png(p: &std::path::Path) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b"\x89PNG\r\n\x1a\n").unwrap();
}

/// show_media shows files only from the workspace and the app's media folder, plus, in a
/// private workspace, the calling thread's own folder; '..' and junctions out are refused.
#[tokio::test]
async fn show_media_outside_root_refused() {
    use std::os::windows::process::CommandExt;
    let (app, ws, orch) = crate::app::v1_test_app();
    let out = std::path::Path::new(&ws).parent().unwrap().join("outside");
    let cwd = out.join("cwd");
    std::fs::create_dir_all(&cwd).unwrap();
    let (in_root, in_media, in_cwd, beside) = (std::path::Path::new(&ws).join("a.png"), app.hub.media_dir.join("m.png"), cwd.join("b.png"), out.join("secret.png"));
    for p in [&in_root, &in_media, &in_cwd, &beside] {
        png(p);
    }
    png(&out.join("real").join("x.png"));
    let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(cwd.join("jx")).arg(out.join("real"))
        .creation_flags(0x0800_0000).output().unwrap();
    assert!(made.status.success(), "mklink /J: {}", String::from_utf8_lossy(&made.stderr));
    app.create_thread(&ws, "t-out", Some(&cwd.to_string_lossy()), None, None, None).unwrap();
    app.create_thread(&ws, "t-home", None, None, None, None).unwrap();
    let show = |key: &'static str, p: String| {
        let app = app.clone();
        async move { tool(&app, key, "show_media", json!({"path": p})).await }
    };
    let s = |p: &std::path::Path| p.to_string_lossy().to_string();
    let o: &'static str = Box::leak(orch.clone().into_boxed_str());
    // Private: root and media dir for everyone; a thread's own folder for that thread only.
    for (key, p) in [(o, s(&in_root)), (o, s(&in_media)), ("t-out", s(&in_cwd)), ("t-out", "b.png".into()), ("t-home", s(&in_root))] {
        let (err, text) = show(key, p.clone()).await;
        assert!(!err, "{key} {p}: {text}");
    }
    for (key, p) in [(o, s(&beside)), (o, s(&in_cwd)), ("t-home", s(&in_cwd)), ("t-out", "../secret.png".into()),
        ("t-out", s(&cwd.join("jx").join("x.png"))), ("t-out", "jx/x.png".into())] {
        let (err, text) = show(key, p.clone()).await;
        assert!(err && text.contains("is outside this workspace"), "{key} {p}: {text}");
    }
    // Shared: the thread's own folder outside the workspace no longer counts.
    test_share(&ws);
    let (err, text) = show("t-out", s(&in_cwd)).await;
    assert!(err && text.contains("is outside this workspace"), "{text}");
    for (key, p) in [(o, s(&in_root)), ("t-out", s(&in_media))] {
        let (err, text) = show(key, p.clone()).await;
        assert!(!err, "{key} {p}: {text}");
    }
}

fn need_id(text: &str) -> String {
    text.strip_prefix("added ").unwrap().split(' ').next().unwrap().to_string()
}

/// A shared session may dismiss only its workspace's own cards (audience Workspace, I10);
/// until V1 gives entries an audience it may dismiss none.
#[tokio::test]
async fn shared_dismiss_need_only_workspace_cards() {
    let (app, ws, _orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    let ask = json!({"title": "Sign in", "tldr": "sign in", "why": "it unlocks the upload", "goal": "an account", "done_when": "they are signed in", "steps": [{"do": "open the page", "expect": "a form"}]});
    let (err, text) = tool(&app, "w1", "request_user_action", ask.clone()).await;
    assert!(!err, "{text}");
    let (err, text) = tool(&app, "w1", "dismiss_need", json!({"id": need_id(&text), "reason": "done"})).await;
    assert!(!err, "private: its own card is dismissed: {text}");
    test_share(&ws);
    let (err, text) = tool(&app, "w1", "request_user_action", ask).await;
    assert!(!err, "{text}");
    let id = need_id(&text);
    let (err, text) = tool(&app, "w1", "dismiss_need", json!({"id": id, "reason": "done"})).await;
    assert!(err && text.contains("only this workspace's own cards"), "{text}");
    let (_, text) = tool(&app, "w1", "list_needs_you", json!({})).await;
    assert!(text.contains(&id), "the card is still there: {text}");
}

/// stop_thread stays private until the kill fix (W15): a shared workspace isn't offered it and
/// can't call it, directly or in a batch.
#[tokio::test]
async fn shared_stop_thread_not_offered_before_killfix() {
    let (app, ws, orch) = crate::app::v1_test_app();
    assert_eq!(crate::mcp_tools::find("stop_thread").unwrap().exposure, &[Exposure::Private]);
    assert!(list(&app, &orch).await.contains(&"stop_thread".to_string()), "private: offered");
    test_share(&ws);
    assert!(!list(&app, &orch).await.contains(&"stop_thread".to_string()));
    let (err, text) = tool(&app, &orch, "stop_thread", json!({"name": "x"})).await;
    assert!(err && text == "error: stop_thread isn't available in a shared workspace", "{text}");
    let e = batch_entries(&app, &orch, json!([{"tool": "stop_thread", "arguments": {"name": "x"}}])).await;
    assert_eq!(e[0]["ok"], false);
}

use crate::mcp_tools::may_call as gate_fn;

// ---- may_call golden (review-sw2-a3a LOW) ----

const MAY_CALL_GOLDEN: &str = "tests/fixtures/mcp_may_call_golden.json";

/// may_call's answer (ok, or the refusal text) for every tool and every kind of caller,
/// the local AI setup thread included: {kind: {tool: "ok" | error}}.
async fn may_call_matrix() -> Value {
    let (app, ws, orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    let setup = crate::local_setup::SETUP_THREAD;
    let row = app.create_thread(&ws, setup, None, Some("plan"), None, None).unwrap();
    app.store.lock().unwrap().local_setup_thread = row.created_at.to_bits();
    assert!(app.is_setup_thread(setup));
    let ck = app.command_key();
    let row = |key: &str| -> Value {
        crate::mcp::MCP_TOOL_ALLOWLIST.iter()
            .map(|t| (t.to_string(), json!(gate_fn(&app, key, t).map(|_| ()).err().unwrap_or_else(|| "ok".into()))))
            .collect::<serde_json::Map<String, Value>>().into()
    };
    let mut out = serde_json::Map::new();
    for (kind, key) in [("business_orchestrator", orch.as_str()), ("business_thread", "w1"), ("setup_thread", setup), ("unknown_key", "t-ghost"), ("command_chat", ck.as_str())] {
        out.insert(kind.into(), row(key));
    }
    app.set_workspace_kind("development").unwrap();
    for (kind, key) in [("dev_orchestrator", orch.as_str()), ("dev_thread", "w1"), ("dev_setup_thread", setup)] {
        out.insert(kind.into(), row(key));
    }
    out.into()
}

/// Private sessions may call exactly what they could before the tool table: the fixture was
/// generated from the old may_call (at f5c6de8). Regenerate only on a reviewed change, with
/// MCP_GOLDEN_WRITE=1.
#[tokio::test]
async fn golden_may_call_unchanged() {
    let got = may_call_matrix().await;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(MAY_CALL_GOLDEN);
    if std::env::var("MCP_GOLDEN_WRITE").as_deref() == Ok("1") {
        std::fs::write(&path, serde_json::to_string_pretty(&got).unwrap() + "\n").unwrap();
        return;
    }
    let want: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    for (kind, tools) in want.as_object().unwrap() {
        for (t, w) in tools.as_object().unwrap() {
            assert_eq!(&got[kind][t], w, "{kind} calling {t}");
        }
    }
    assert_eq!(got, want);
}

/// review-sw2-a3a LOW: an unknown tool is "unknown tool X" to every session; a real tool the
/// session may not call keeps its own refusal.
#[tokio::test]
async fn unknown_tool_is_unknown_to_every_session() {
    let (app, ws, orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    for key in [orch.as_str(), "w1", "t-ghost", app.command_key().as_str()] {
        let (err, text) = tool(&app, key, "no_such_tool", json!({})).await;
        assert!(err && text == "error: unknown tool no_such_tool", "{key}: {text}");
    }
    let (err, text) = tool(&app, "w1", "spawn_thread", json!({"name": "x", "task": "y"})).await;
    assert!(err && text == "error: spawn_thread is only available to the orchestrator", "{text}");
}
