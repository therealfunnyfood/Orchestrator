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
    let state = json!({"workspace": ws, "open_workspaces": [ws]});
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
    let l = app.brain_list_json("ws").unwrap();
    assert_eq!(l["notes"].as_array().unwrap().len(), 2);
    assert_eq!(l["commit"], false);
    assert_eq!(app.brain_list_json("central").unwrap()["notes"][0]["title"], "Central one");
    assert_eq!(app.brain_note_json("ws", &rel).unwrap()["body"], "see [[Beta]]");
    assert!(app.brain_list_json("elsewhere").is_err());
}

#[test]
fn note_read_refuses_escapes() {
    let (_r, app, ws) = setup("guard");
    put(&Scope::Workspace(ws.into()), "Alpha", "x");
    for bad in ["..\\x.md", "../x.md", "C:\\Windows\\win.ini", "facts/a.md:s", "BRAIN.md", "facts/alpha", "\\\\h\\s\\a.md"] {
        assert!(app.brain_note_json("ws", bad).is_err(), "{bad} must be refused");
    }
}

#[test]
fn pin_and_commit_toggle() {
    let (_r, app, ws) = setup("pin");
    let rel = put(&Scope::Workspace(ws.clone().into()), "Alpha", "x");
    app.brain_pin_user(&crate::test_seal(), "ws", &rel, true).unwrap();
    assert_eq!(app.brain_list_json("ws").unwrap()["notes"][0]["pinned"], true);
    assert!(app.brain_pin_user(&crate::test_seal(), "ws", "..\\x.md", true).is_err());
    app.brain_set_commit(&crate::test_seal(), true).unwrap();
    assert_eq!(app.brain_list_json("ws").unwrap()["commit"], true);
    assert!(std::fs::read_to_string(std::path::Path::new(&ws).join(".orchestrator/.gitignore")).unwrap().contains("!brain/"));
    app.brain_set_commit(&crate::test_seal(), false).unwrap();
    assert_eq!(app.brain_list_json("ws").unwrap()["commit"], false);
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
