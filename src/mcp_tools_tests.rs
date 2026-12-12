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
