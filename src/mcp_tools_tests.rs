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
        assert!(err && text == NOT_SHOWN, "{key} {p}: {text}");
    }
    // Shared: the thread's own folder outside the workspace no longer counts.
    test_share(&ws);
    let (err, text) = show("t-out", s(&in_cwd)).await;
    assert!(err && text == NOT_SHOWN, "{text}");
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
    // A Compress lessons run's thread (D18): exactly compress_tools(Run).
    let (capp, _, _) = crate::app::compress_test_app();
    let run = capp.lessons_compress(&crate::test_seal(), "ws", "").unwrap()["thread"].as_str().unwrap().to_string();
    out.insert("compress_thread".into(), crate::mcp::MCP_TOOL_ALLOWLIST.iter()
        .map(|t| (t.to_string(), json!(gate_fn(&capp, &run, t).map(|_| ()).err().unwrap_or_else(|| "ok".into()))))
        .collect::<serde_json::Map<String, Value>>().into());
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

// ---- review-sw2-a3b MEDs ----

/// The one refusal for a file show_media won't show, whether or not it exists.
const NOT_SHOWN: &str = "error: can't show that file: show a media file from this workspace or the app's media folder";
const NET_REFUSED: &str = "error: network and device paths can't be shown";

/// review-sw2-a3b MED 1: a network (UNC) or device path is refused by its prefix before any
/// filesystem call (no SMB connection to a host a guest names), for every kind of session.
#[tokio::test]
async fn show_media_refuses_network_and_device_paths_before_touching_disk() {
    let (app, ws, orch) = crate::app::v1_test_app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    let paths = [r"\\nohost.invalid\s\x.png", "//nohost.invalid/s/x.png", r"\/nohost.invalid\s\x.png",
        r"\\?\UNC\nohost.invalid\s\x.png", r"\\.\NUL", r"\\?\GLOBALROOT\x.png", r"\??\C:\x.png"];
    for shared in [false, true] {
        if shared {
            test_share(&ws);
        }
        for key in [orch.as_str(), "w1"] {
            for p in paths {
                crate::mcp::MEDIA_FS_CALLS.with(|c| c.set(0));
                let (err, text) = tool(&app, key, "show_media", json!({"path": p})).await;
                assert!(err && text == NET_REFUSED, "{key} {p}: {text}");
                assert_eq!(crate::mcp::MEDIA_FS_CALLS.with(|c| c.get()), 0, "{key} {p}: the disk was touched first");
            }
        }
    }
}

/// review-sw2-a3b MED 1: a missing file and a file outside the fence get the same error, so
/// show_media says nothing about what exists on the host.
#[tokio::test]
async fn show_media_error_reveals_no_existence() {
    let (app, ws, orch) = crate::app::v1_test_app();
    let outside = std::path::Path::new(&ws).parent().unwrap().join("elsewhere.png");
    png(&outside);
    test_share(&ws);
    let cases = [outside.to_string_lossy().to_string(), outside.with_file_name("missing.png").to_string_lossy().to_string(),
        std::path::Path::new(&ws).join("missing.png").to_string_lossy().to_string(), "missing.png".into()];
    for p in cases {
        let (err, text) = tool(&app, &orch, "show_media", json!({"path": p})).await;
        assert!(err && text == NOT_SHOWN, "{p}: {text}");
    }
}

/// review-sw2-a3b MED 2: in a shared workspace spawn_thread takes only the guest fields (fail
/// closed): no model, no role, no unknown field, and a cwd only inside the workspace.
#[tokio::test]
async fn shared_spawn_thread_refuses_model_role_and_outside_cwd() {
    let (app, ws, orch) = crate::app::v1_test_app();
    let root = std::path::Path::new(&ws);
    std::fs::create_dir_all(root.join("sub")).unwrap();
    let away = root.parent().unwrap().join("away");
    std::fs::create_dir_all(&away).unwrap();
    let spawn = |extra: Value| {
        let mut a = json!({"name": "g1", "task": "t"});
        a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        a
    };
    // The workspace is paused, so a spawn that passes the field checks stops at the pause.
    let paused = "the user has paused this workspace";
    let (_, text) = tool(&app, &orch, "spawn_thread", spawn(json!({"model": "m", "role": "builder"}))).await;
    assert!(text.contains(paused), "private: model and role pass: {text}");
    test_share(&ws);
    for (extra, want) in [
        (json!({"model": "m"}), "doesn't take model"),
        (json!({"role": "builder"}), "doesn't take role"),
        (json!({"backend": "local"}), "doesn't take backend"),
        (json!({"cwd": away.to_string_lossy()}), "cwd must be inside the workspace"),
        (json!({"cwd": "../away"}), "cwd must be inside the workspace"),
        (json!({"cwd": "sub/../../away"}), "cwd must be inside the workspace"),
        (json!({"cwd": r"\\nohost.invalid\s"}), "cwd must be inside the workspace"),
    ] {
        let (err, text) = tool(&app, &orch, "spawn_thread", spawn(extra.clone())).await;
        assert!(err && text.contains(want), "{extra}: {text}");
    }
    let junction = root.join("jx");
    let made = { use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&junction).arg(&away).creation_flags(0x0800_0000).output().unwrap() };
    assert!(made.status.success());
    let (err, text) = tool(&app, &orch, "spawn_thread", spawn(json!({"cwd": "jx/new"}))).await;
    assert!(err && text.contains("cwd must be inside the workspace"), "junction: {text}");
    for extra in [json!({}), json!({"cwd": "sub"}), json!({"cwd": "sub/new"}), json!({"cwd": root.join("sub").to_string_lossy(), "effort": "low", "model": null})] {
        let (_, text) = tool(&app, &orch, "spawn_thread", spawn(extra.clone())).await;
        assert!(text.contains(paused), "{extra} passes the field checks: {text}");
    }
}

// ---- Slim roles (S1) ----

/// A slim role's thread is offered exactly `SLIM_TOOLS`; a builder, a researcher and a role-less
/// thread keep today's full list.
#[tokio::test]
async fn a_slim_threads_tool_list_is_exactly_the_slim_set() {
    let (app, ws, _orch) = crate::app::v1_test_app();
    app.set_workspace_kind("development").unwrap();
    app.create_thread(&ws, "plain", None, None, None, None).unwrap();
    let names = |v: Value| -> Vec<String> { v.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect() };
    let full = names(tools_list(&app, "plain").await);
    assert!(full.len() > crate::mcp_tools::SLIM_TOOLS.len(), "{full:?}");
    for r in crate::roles::ROLES.iter() {
        app.create_thread_as(&ws, &format!("t-{}", r.name), None, None, None, None, Some(r)).unwrap();
        let got = names(tools_list(&app, &format!("t-{}", r.name)).await);
        if r.slim {
            // review_verdict only once bound to a review packet (reviews_tests).
            let mut want: Vec<String> = crate::mcp_tools::SLIM_TOOLS.iter().filter(|s| **s != "review_verdict").map(|s| s.to_string()).collect();
            let mut have = got.clone();
            want.sort();
            have.sort();
            assert_eq!(have, want, "{}: a slim role is offered exactly SLIM_TOOLS", r.name);
        } else {
            assert_eq!(got, full, "{}: a non-slim role's list is today's", r.name);
        }
    }
}

/// A slim caller calling a tool outside the set is refused, directly and inside a batch; the
/// slim set's own tools still work for it.
#[tokio::test]
async fn a_slim_caller_is_refused_hidden_tools() {
    let (app, ws, _orch) = crate::app::v1_test_app();
    app.set_workspace_kind("development").unwrap();
    let r = crate::roles::of("reviewer").unwrap();
    app.create_thread_as(&ws, "rv", None, None, None, None, Some(r)).unwrap();
    app.create_thread(&ws, "plain", None, None, None, None).unwrap();
    for hidden in ["ask_user", "generate_image", "update_plan", "show_media", "request_user_action", "list_needs_you", "batch"] {
        let (err, text) = crate::mcp::test_rpc::tool(&app, "rv", hidden, json!({})).await;
        assert!(err && text.contains("isn't available to this thread's role"), "{hidden}: {text}");
        let (_, text) = crate::mcp::test_rpc::tool(&app, "plain", hidden, json!({})).await;
        assert!(!text.contains("isn't available to this thread's role"), "{hidden} for a role-less thread: {text}");
    }
    assert!(crate::mcp_tools::may_call(&app, "rv", "brain_search").is_ok());
    assert!(crate::mcp_tools::may_call(&app, "rv", "plan_usage").is_ok());
    assert!(crate::mcp_tools::may_call(&app, "rv", "message_orchestrator").is_ok());
}

/// The slim set keeps `approve`: a turn run with --permission-prompt-tool mcp__app__approve
/// has it in its list.
#[tokio::test]
async fn a_slim_threads_list_keeps_the_permission_prompt_tool() {
    let (app, ws, _orch) = crate::app::v1_test_app();
    app.set_workspace_kind("development").unwrap();
    let r = crate::roles::of("plan-reviewer").unwrap();
    app.create_thread_as(&ws, "pr", None, None, None, None, Some(r)).unwrap();
    let got: Vec<String> = tools_list(&app, "pr").await.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect();
    assert!(got.contains(&"approve".to_string()), "{got:?}");
}

/// The slim worker text names only tools a slim thread is offered, and keeps the ones it has.
#[test]
fn the_slim_worker_text_names_only_offered_tools() {
    let text = crate::app::WORKER_APPEND_SLIM;
    for t in crate::mcp_tools::TOOLS.iter() {
        let named = text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == t.name);
        // review_verdict is offered only to a thread bound to a packet: its CONTEXT.md and role text name it.
        assert_eq!(named, crate::mcp_tools::SLIM_TOOLS.contains(&t.name) && t.name != "approve" && t.name != "review_verdict", "{}: named in the slim text iff offered", t.name);
    }
}
