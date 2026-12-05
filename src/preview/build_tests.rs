//! Device preview S7, app and MCP level: an agent's build waits for the user's approval in
//! the window; an agent's upload is checked and staged; and
//! (the S6 LOW) a web screenshot while the panel shows the cloud takes the web path and
//! leaves the panel alone. No test here reaches GitHub or Appetize: no token is stored, so
//! every worker stops at "no token" before any request.

use crate::preview::github;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::{Duration, Instant};

async fn tool(app: &Arc<crate::app::App>, key: &str, name: &str, args: Value) -> (bool, String) {
    let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let r = crate::mcp::handle(app, key, &msg).await.unwrap();
    (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
}

fn setup() -> (Arc<crate::app::App>, String, String) {
    // The workspace sits beside the app's data dir, not inside it (uploads from the app's own
    // dirs are refused). Paused (business): the agent notes the approval sends never start a turn.
    let root = std::env::temp_dir().join(format!("orch-s7-{}", rand::random::<u64>()));
    let (data, ws) = (root.join("data"), root.join("ws"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    std::fs::write(data.join("state.json"), json!({"workspace": ws, "open_workspaces": [ws], "projects": {ws.clone(): {"kind": "business", "paused": true}}}).to_string()).unwrap();
    let app = crate::app::App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    let orch = crate::app::orch_key(&ws);
    app.store.lock().unwrap().orchestrators.insert(orch.clone(), crate::store::OrchRow { workspace: ws.clone(), ..Default::default() });
    (app, ws, orch)
}

fn last(app: &crate::app::App, ws: &str) -> crate::preview::GhRun {
    app.store.lock().unwrap().notes(ws).map(|n| n.preview.gh.last.clone()).unwrap_or_default()
}

fn needs_of(app: &crate::app::App, ws: &str) -> Vec<crate::needs::Need> {
    app.store.lock().unwrap().needs.iter().filter(|n| n.workspace == ws && n.kind == "preview_build").cloned().collect()
}

/// Wait (at most 10 s) for the build worker to finish.
fn settle(app: &crate::app::App, ws: &str) -> crate::preview::GhRun {
    let t = Instant::now();
    while (github::running(ws) || last(app, ws).status == "dispatching") && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    last(app, ws)
}

/// §3: `preview_build start` from an agent creates a Needs-you approval and dispatches
/// nothing; the agent can't dismiss or mark it done, and no need action approves it; only
/// the window's `preview_build_decide` (with its seal) starts exactly the stored inputs. A
/// denial runs nothing. With the user's opt-in (window only) it starts at once. Mutation:
/// remove the approval gate in `preview_build_request` and this fails.
#[tokio::test]
async fn an_agents_build_waits_for_the_users_approval_in_the_window() {
    let (app, ws, orch) = setup();
    let seal = crate::test_seal();
    let start = json!({"action": "start", "scheme": "App", "ref": "main", "why": "check the new login screen"});
    // No repo set yet; bad inputs: refused, nothing waits.
    let (err, text) = tool(&app, &orch, "preview_build", start.clone()).await;
    assert!(err && text.contains("Set the GitHub repo"), "{text}");
    app.preview_prefs_user_in(&seal, &ws, &json!({"gh_owner": "octo-org", "gh_repo": "my-app"})).unwrap();
    for bad in [json!({"action": "start", "scheme": "a$(id)"}), json!({"action": "start", "ref": "-x"}), json!({"action": "start", "owner": "evil"}), json!({"action": "start", "agents_start_builds": true})] {
        let (err, text) = tool(&app, &orch, "preview_build", bad.clone()).await;
        assert!(err, "{bad}: {text}");
    }
    assert!(needs_of(&app, &ws).is_empty());
    // The request: an approval entry, nothing dispatched.
    let (err, text) = tool(&app, &orch, "preview_build", start.clone()).await;
    assert!(!err && text.contains("Waiting for the user's approval"), "{text}");
    let n = needs_of(&app, &ws);
    assert_eq!(n.len(), 1);
    let id = n[0].id.clone();
    assert!(n[0].details.contains("octo-org/my-app") && n[0].why.contains("login screen"));
    let l = last(&app, &ws);
    assert_eq!((l.status.as_str(), l.need_id.as_str(), l.request_id.as_str()), ("waiting_approval", id.as_str(), ""), "nothing dispatched");
    assert!(!github::running(&ws));
    let (err, text) = tool(&app, &orch, "preview_build", start.clone()).await;
    assert!(err && text.contains("already waiting"), "{text}");
    // The agent can't close it; no need action approves it.
    let (err, text) = tool(&app, &orch, "dismiss_need", json!({"id": id, "reason": "approving myself"})).await;
    assert!(err, "{text}");
    let by = crate::api::By::window_for_test();
    assert!(app.need_user(&by, "done", &id, None, &json!({})).is_err());
    assert!(app.need_user(&by, "approve", &id, None, &json!({})).is_err());
    assert!(app.preview_build_decide(&seal, "approve", &json!({"id": "n999"})).is_err());
    assert_eq!(last(&app, &ws).status, "waiting_approval");
    // The window approves: the stored inputs start (and stop at "no token": no request).
    app.preview_build_decide(&seal, "approve", &json!({"id": id})).unwrap();
    assert_eq!(app.store.lock().unwrap().needs.iter().find(|n| n.id == id).unwrap().status, "done");
    let l = settle(&app, &ws);
    assert_eq!(l.status, "failed");
    assert!(l.note.contains("No GitHub token") && l.request_id.len() == 32, "{l:?}");
    assert_eq!(l.args.unwrap().scheme, "App");
    assert!(app.preview_build_decide(&seal, "approve", &json!({"id": id})).is_err(), "approved once");
    // Another request, dismissed in the window: denied, nothing runs.
    tool(&app, &orch, "preview_build", start.clone()).await;
    let id2 = needs_of(&app, &ws).into_iter().find(|n| n.status == "open").unwrap().id;
    app.need_user(&by, "dismiss", &id2, None, &json!({})).unwrap();
    let l = last(&app, &ws);
    assert_eq!((l.status.as_str(), l.request_id.as_str()), ("denied", ""));
    assert!(app.preview_build_decide(&seal, "approve", &json!({"id": id2})).is_err());
    // The user's opt-in: it starts at once, no entry.
    app.preview_prefs_user_in(&seal, &ws, &json!({"agents_start_builds": true})).unwrap();
    let before = needs_of(&app, &ws).len();
    let (err, text) = tool(&app, &orch, "preview_build", start).await;
    assert!(!err && text.starts_with("Started"), "{text}");
    assert_eq!(needs_of(&app, &ws).len(), before);
    assert!(settle(&app, &ws).note.contains("No GitHub token"));
    // status: the honest state, never a token.
    let (err, text) = tool(&app, &orch, "preview_build", json!({"action": "status"})).await;
    let v: Value = serde_json::from_str(&text).unwrap();
    assert!(!err && v["status"] == "failed" && v["repo"] == "octo-org/my-app", "{text}");
    let _ = std::fs::remove_dir_all(std::path::Path::new(&ws).parent().unwrap());
}

/// `preview_build upload`: the path is checked inside the workspace before anything runs, and
/// a good file is staged (copied into the app's folder) and the stage removed afterwards.
#[tokio::test]
async fn an_agents_upload_is_checked_and_staged() {
    let _busy = crate::preview::cloud::SERIAL.lock().await;
    let (app, ws, orch) = setup();
    let outside = std::path::Path::new(&ws).parent().unwrap().join("outside.apk");
    std::fs::write(&outside, b"x").unwrap();
    for p in ["../outside.apk".to_string(), outside.to_string_lossy().into_owned(), "notes.txt".into(), String::new()] {
        let (err, text) = tool(&app, &orch, "preview_build", json!({"action": "upload", "path": p})).await;
        assert!(err && text.contains("can't upload"), "{p}: {text}");
        assert!(!crate::preview::cloud::busy());
    }
    let (err, text) = tool(&app, &orch, "preview_build", json!({"action": "upload", "path": "a.apk", "platform": "ios"})).await;
    assert!(err && text.contains("only action and path"), "{text}");
    std::fs::write(std::path::Path::new(&ws).join("app.apk"), b"apk").unwrap();
    let (err, text) = tool(&app, &orch, "preview_build", json!({"action": "upload", "path": "app.apk"})).await;
    assert!(!err && text.starts_with("Uploading"), "{text}");
    // The worker releases the flag, then drops the staged copy: wait for both.
    let stage = app.paths.data_dir.join("preview-upload");
    let staged = || std::fs::read_dir(&stage).map(|d| d.count()).unwrap_or(0);
    let t = Instant::now();
    while (crate::preview::cloud::busy() || staged() > 0) && t.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(50));
    }
    let status = app.store.lock().unwrap().notes(&ws).unwrap().preview.cloud_status.clone();
    assert!(status.contains("No Appetize API token"), "stopped before any request: {status}");
    assert_eq!(staged(), 0, "the staged copy is gone");
    let _ = std::fs::remove_dir_all(std::path::Path::new(&ws).parent().unwrap());
}

/// The S6 re-review LOW: `preview_screenshot` with `source: "web"` while the panel shows the
/// cloud device takes the web path (the panel's saved web URL, checked by the S1 rules), not
/// Unsupported, and the panel's state is unchanged (a copy is used).
#[tokio::test]
async fn a_web_screenshot_while_the_cloud_shows_takes_the_web_path_and_keeps_the_panel() {
    let (app, ws, orch) = setup();
    app.store.lock().unwrap().notes_mut(&ws).preview.source = "cloud".into();
    let before = app.store.lock().unwrap().notes(&ws).unwrap().preview.clone();
    let (err, text) = tool(&app, &orch, "preview_screenshot", json!({"source": "web"})).await;
    assert!(err && text.contains("has no URL") && !text.contains("Unsupported"), "{text}");
    app.store.lock().unwrap().notes_mut(&ws).preview.web_url = "https://example.com/app".into();
    let before2 = app.store.lock().unwrap().notes(&ws).unwrap().preview.clone();
    let (err, text) = tool(&app, &orch, "preview_screenshot", json!({"source": "web", "device": "pixel-8"})).await;
    assert!(err && !text.contains("Unsupported"), "the web rules refuse a host the user hasn't loaded: {text}");
    assert_eq!(app.store.lock().unwrap().notes(&ws).unwrap().preview, before2, "the panel is unchanged");
    assert_eq!(before.source, "cloud");
    let (err, text) = tool(&app, &orch, "preview_screenshot", json!({})).await;
    assert!(err && text.contains("Unsupported"), "no source: the panel's view, the cloud: {text}");
    let _ = std::fs::remove_dir_all(std::path::Path::new(&ws).parent().unwrap());
}
