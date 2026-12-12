//! Tests for the window's Brain view (docs/plan-brain.md Part B). Nothing here launches
//! Obsidian: the opener is the recording stub under `cfg(test)`.

use super::*;
use crate::brain::{Brain, Note, Scope};
use std::sync::Arc;

fn setup(tag: &str) -> (crate::pipeline::tests::Tmp, Arc<App>, String) {
    let root = crate::pipeline::tests::tmp(&format!("brainb-{tag}"));
    let (data, ws) = (root.join("data"), root.join("ws"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    // Already migrated, so App::new (C2) leaves no Brain behind: these tests are about what B does.
    let state = json!({"workspace": ws, "open_workspaces": [ws], "brain_migrated": 1});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    let app = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    (root, app, ws)
}

fn put(scope: &Scope, title: &str, body: &str) -> String {
    Brain::open(scope).unwrap().write(&Note { title: title.into(), body: body.into(), ..Default::default() }).unwrap()
}

#[test]
fn list_and_note_read_both_scopes() {
    let (_r, app, ws) = setup("list");
    put(&Scope::Workspace(ws.clone().into()), "Beta", "b");
    let rel = put(&Scope::Workspace(ws.clone().into()), "Alpha", "see [[Beta]]");
    put(&Scope::Central(app.paths.data_dir.clone()), "Central one", "x");
    let l = app.brain_list_json(&crate::test_seal(), "ws").unwrap();
    assert_eq!(l["notes"].as_array().unwrap().len(), 2);
    assert_eq!(l["commit"], false);
    assert_eq!(app.brain_list_json(&crate::test_seal(), "central").unwrap()["notes"][0]["title"], "Central one");
    assert_eq!(app.brain_note_json(&crate::test_seal(), "ws", &rel).unwrap()["body"], "see [[Beta]]");
    assert!(app.brain_list_json(&crate::test_seal(), "elsewhere").is_err());
}

#[test]
fn note_read_refuses_escapes() {
    let (_r, app, ws) = setup("guard");
    put(&Scope::Workspace(ws.into()), "Alpha", "x");
    for bad in ["..\\x.md", "../x.md", "C:\\Windows\\win.ini", "facts/a.md:s", "BRAIN.md", "facts/alpha", "\\\\h\\s\\a.md"] {
        assert!(app.brain_note_json(&crate::test_seal(), "ws", bad).is_err(), "{bad} must be refused");
    }
}

#[test]
fn pin_and_commit_toggle() {
    let (_r, app, ws) = setup("pin");
    let rel = put(&Scope::Workspace(ws.clone().into()), "Alpha", "x");
    app.brain_pin_user(&crate::test_seal(), "ws", &rel, true).unwrap();
    assert_eq!(app.brain_list_json(&crate::test_seal(), "ws").unwrap()["notes"][0]["pinned"], true);
    assert!(app.brain_pin_user(&crate::test_seal(), "ws", "..\\x.md", true).is_err());
    app.brain_set_commit(&crate::test_seal(), true).unwrap();
    assert_eq!(app.brain_list_json(&crate::test_seal(), "ws").unwrap()["commit"], true);
    assert!(std::fs::read_to_string(std::path::Path::new(&ws).join(".orchestrator/.gitignore")).unwrap().contains("!brain/"));
    app.brain_set_commit(&crate::test_seal(), false).unwrap();
    assert_eq!(app.brain_list_json(&crate::test_seal(), "ws").unwrap()["commit"], false);
}

#[test]
fn obsidian_open_records_only_an_obsidian_uri() {
    let (_r, app, ws) = setup("obs");
    let rel = put(&Scope::Workspace(ws.into()), "Alpha", "x");
    OPENED.with(|o| o.borrow_mut().clear());
    app.brain_open_obsidian(&crate::test_seal(), "ws", Some(&rel)).unwrap();
    app.brain_open_obsidian(&crate::test_seal(), "central", None).unwrap();
    assert!(app.brain_open_obsidian(&crate::test_seal(), "ws", Some("..\\x.md")).is_err());
    OPENED.with(|o| {
        let o = o.borrow();
        assert_eq!(o.len(), 2);
        assert!(o.iter().all(|u| u.starts_with("obsidian://open?path=")), "{o:?}");
    });
}

/// The real opener is rundll32 from %SystemRoot%, with no console window, and refuses anything
/// that isn't an obsidian link (read from the source: the real opener is cfg(not(test))).
#[test]
fn real_opener_is_hidden_rundll_and_checks_the_uri() {
    let src = include_str!("brain_app.rs");
    assert!(src.contains("rundll32.exe") && src.contains("CREATE_NO_WINDOW") && src.contains("starts_with(\"obsidian://open?path=\")"));
}

/// Every agent holds the HTTP token, so the Brain reads (which can show orchestrator-only
/// notes) are window IPC only: no web.rs route and no v1 route serves them.
#[test]
fn no_http_or_v1_route_serves_the_brain_reads() {
    let web = crate::test_scan::production("web.rs", include_str!("../web.rs"));
    assert!(!web.contains("/api/brain") && !web.contains("brain_list") && !web.contains("brain_note"), "web.rs must not serve Brain notes");
    for r in crate::api::routes::ROUTES {
        assert!(!r.path.contains("brain") && r.ipc.is_none_or(|o| !o.starts_with("brain_")), "{} {} reaches the Brain", r.method, r.path);
    }
}

/// The reads never write: a workspace or central Brain that doesn't exist yet stays absent
/// (no folders, BRAIN.md or .gitignore), and the list is just empty.
#[test]
fn reads_create_nothing() {
    let (_r, app, ws) = setup("ro");
    let seal = crate::test_seal();
    assert_eq!(app.brain_list_json(&seal, "ws").unwrap()["notes"].as_array().unwrap().len(), 0);
    assert_eq!(app.brain_list_json(&seal, "central").unwrap()["notes"].as_array().unwrap().len(), 0);
    assert!(app.brain_note_json(&seal, "ws", "facts/a.md").is_err());
    assert!(app.brain_note_json(&seal, "central", "facts/a.md").is_err());
    assert!(!std::path::Path::new(&ws).join(".orchestrator").exists(), "a read made .orchestrator");
    assert!(!app.paths.data_dir.join("brain").exists(), "a read made the central brain");
}

/// Visibility is in every note's metadata; a note with none counts as orchestrator-only.
#[test]
fn list_and_note_show_visibility() {
    let (_r, app, ws) = setup("vis");
    let sc = Scope::Workspace(ws.clone().into());
    let b = Brain::open(&sc).unwrap();
    let rel = b.write(&Note { title: "Open".into(), body: "x".into(), visibility: crate::brain::Visibility::Shared, ..Default::default() }).unwrap();
    put(&sc, "Closed", "y");
    let seal = crate::test_seal();
    let l = app.brain_list_json(&seal, "ws").unwrap();
    let vis = |t: &str| l["notes"].as_array().unwrap().iter().find(|n| n["title"] == t).unwrap()["visibility"].clone();
    assert_eq!(vis("Open"), "shared");
    assert_eq!(vis("Closed"), "orchestrator");
    assert_eq!(app.brain_note_json(&seal, "ws", &rel).unwrap()["visibility"], "shared");
}
