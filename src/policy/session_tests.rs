use super::*;
use crate::config::Paths;
use crate::policy::hook::{decide_with, Decision};
use crate::policy::pathrule::Os;
use serde_json::json;
use std::sync::Arc;

/// An app whose data dir and workspace are siblings under one scratch folder; the workspace
/// has a `src` folder. Returns (app, scratch root, workspace).
fn app_with_ws(tag: &str) -> (Arc<App>, PathBuf, String) {
    let root = std::env::temp_dir().join(format!("orch-b1-{tag}-{}", rand::random::<u32>()));
    let ws = root.join("ws");
    std::fs::create_dir_all(ws.join("src")).unwrap();
    std::fs::create_dir_all(root.join("data")).unwrap();
    std::fs::create_dir_all(root.join("other")).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws, root.join("other").to_string_lossy()]});
    std::fs::write(root.join("data").join("state.json"), state.to_string()).unwrap();
    let app = App::new(Paths { config_dir: root.join("data"), data_dir: root.join("data") }, "t".repeat(40));
    (app, root, ws)
}

fn private() -> SessionPolicy {
    SessionPolicy::private("bypassPermissions", false, None)
}

/// A private workspace's policy and resume pass through untouched.
#[test]
fn private_policy_unchanged() {
    let (app, _r, ws) = app_with_ws("private");
    let own = SessionPolicy::private("acceptEdits", true, Some(PathBuf::from("C:\\x")));
    let (p, resume) = SessionPolicy::for_turn(&app, &ws, Path::new(&ws), Some("sid".into()), own.clone()).unwrap();
    assert_eq!((p, resume.as_deref()), (own, Some("sid")));
}

/// W7: a turn (local or cloud) in a shared workspace takes the strictest of both: manual,
/// strict MCP, no local app-settings mode of its own, whatever its own policy says.
#[test]
fn local_in_shared_takes_strictest() {
    let (app, _r, ws) = app_with_ws("strictest");
    crate::exposure::test_share(&ws);
    for own in [private(), SessionPolicy::private("acceptEdits", false, Some(PathBuf::from("C:\\appset"))), SessionPolicy::private("plan", true, None)] {
        let (p, _) = SessionPolicy::for_turn(&app, &ws, Path::new(&ws), None, own).unwrap();
        assert_eq!((p.permission_mode.as_str(), p.strict_mcp, p.local_settings_dir.as_ref()), (SHARED_MODE, true, None));
        assert!(p.shared.is_some(), "the shared policy, never the private one");
    }
}

/// I16: a shared turn never resumes a session from before the share (no epoch, or an older
/// one); a session of the current epoch resumes.
#[test]
fn shared_turn_never_resumes_pre_share_session() {
    let (app, _r, ws) = app_with_ws("epoch");
    app.store.lock().unwrap().session_epochs.insert("now".into(), 3);
    app.store.lock().unwrap().session_epochs.insert("old".into(), 2);
    crate::exposure::test_share_epoch(&ws, 3);
    for (sid, kept) in [("private-era", false), ("old", false), ("now", true)] {
        let (_, resume) = SessionPolicy::for_turn(&app, &ws, Path::new(&ws), Some(sid.into()), private()).unwrap();
        assert_eq!(resume.is_some(), kept, "{sid}");
    }
}

/// Unsharing and sharing again starts a new epoch: the last share's session isn't resumed.
#[test]
fn reshare_starts_new_epoch() {
    let (app, _r, ws) = app_with_ws("reshare");
    crate::exposure::test_share_epoch(&ws, 1);
    app.store.lock().unwrap().session_epochs.insert("s1".into(), 1);
    let resume_of = |app: &App| SessionPolicy::for_turn(app, &ws, Path::new(&ws), Some("s1".into()), private()).unwrap();
    assert_eq!(resume_of(&app).0.shared.unwrap().epoch, 1);
    assert_eq!(resume_of(&app).1.as_deref(), Some("s1"));
    crate::exposure::test_share_epoch(&ws, 2);
    let (p, resume) = resume_of(&app);
    assert_eq!((p.shared.unwrap().epoch, resume), (2, None));
}

/// I20, session-start half: the scan runs at every shared session start, so an outside import
/// added after an earlier session refuses the next one; the folder's CLAUDE.md text and its
/// closure ride in the policy.
#[test]
fn import_scan_at_share_creation_and_session_start() {
    let (app, root, ws) = app_with_ws("scanstart");
    crate::exposure::test_share(&ws);
    std::fs::write(Path::new(&ws).join("CLAUDE.md"), "folder-rules\n@src/more.md\n").unwrap();
    std::fs::write(Path::new(&ws).join("src").join("more.md"), "more-rules\n").unwrap();
    let (p, _) = SessionPolicy::for_turn(&app, &ws, Path::new(&ws), None, private()).unwrap();
    let sh = p.shared.unwrap();
    assert!(sh.context.contains("folder-rules") && sh.context.contains("more-rules"), "{}", sh.context);
    assert_eq!(sh.closure.len(), 2);
    std::fs::write(root.join("secret.md"), "outside").unwrap();
    std::fs::write(Path::new(&ws).join("src").join("more.md"), "more-rules\n@../../secret.md\n").unwrap();
    let e = SessionPolicy::for_turn(&app, &ws, Path::new(&ws), None, private()).unwrap_err();
    assert!(e.contains("more.md:2"), "{e}");
}

/// A shared session's working folder must be inside the workspace.
#[test]
fn shared_cwd_outside_refused() {
    let (app, root, ws) = app_with_ws("cwd");
    crate::exposure::test_share(&ws);
    std::fs::create_dir_all(root.join("elsewhere")).unwrap();
    assert!(SessionPolicy::for_turn(&app, &ws, &root.join("elsewhere"), None, private()).is_err());
    assert!(SessionPolicy::for_turn(&app, &ws, &Path::new(&ws).join("src"), None, private()).is_ok());
}

/// H3: the CLI's config dir (transcripts, memory files) is read-denied even when it sits
/// inside the shared root (CLAUDE_CONFIG_DIR may put it anywhere), as are the app's data dir
/// and other workspaces.
#[test]
fn hook_denies_cli_config_dir() {
    let (app, root, ws) = app_with_ws("cfgdir");
    let cfg = Path::new(&ws).join("cli-config");
    std::fs::create_dir_all(cfg.join("projects")).unwrap();
    std::fs::write(cfg.join("projects").join("t.jsonl"), "transcript").unwrap();
    crate::config::TEST_CLAUDE_DIR.with(|d| *d.borrow_mut() = Some(cfg.clone()));
    crate::exposure::test_share(&ws);
    let (p, _) = SessionPolicy::for_turn(&app, &ws, Path::new(&ws), None, private()).unwrap();
    crate::config::TEST_CLAUDE_DIR.with(|d| *d.borrow_mut() = None);
    let sh = p.shared.unwrap();
    let read = |f: &Path| decide_with(&sh.scope, &sh.closure, &json!({"tool_name": "Read", "tool_input": {"file_path": f.to_string_lossy()}, "cwd": ws}), &Os);
    assert!(matches!(read(&cfg.join("projects").join("t.jsonl")), Decision::Block(_)));
    assert_eq!(read(&Path::new(&ws).join("src").join("a.rs")), Decision::Allow);
    assert!(sh.scope.read_deny.iter().any(|d| d == &root.join("data")), "the app's data dir");
    assert!(sh.scope.read_deny.iter().any(|d| d == &root.join("other")), "other workspaces");
}

/// W6: the chain thread → workspace → saved default is explicit; an unknown or empty value
/// runs as manual, never as a bypass.
#[test]
fn no_implicit_bypass() {
    let (app, _r, ws) = app_with_ws("nobypass");
    let mut s = app.settings();
    for bad in ["", "dangerously", " bypassPermissions"] {
        s.permission_default = bad.into();
        assert_eq!(s.permission_fallback(), "manual", "{bad:?}");
    }
    app.store.lock().unwrap().permissions.insert(ws.clone(), "garbage".into());
    assert_eq!(app.permission_in(&ws), "manual");
}

/// W6 (the deviation from the plan's per-workspace migration, docs/plan-shared-workspaces-v2.md
/// W6 note): lowering the default for new projects lowers an existing workspace that has no
/// level of its own; a workspace with its own level keeps it.
#[test]
fn lowering_permission_default_lowers_unset_workspace() {
    let (app, root, ws) = app_with_ws("lower");
    let own = root.join("own").to_string_lossy().to_string();
    app.set_permission_in(&own, "acceptEdits").unwrap();
    assert_eq!(app.permission_in(&ws), "bypassPermissions", "today's default");
    app.update_settings(&json!({"permission_default": "manual"})).unwrap();
    assert_eq!(app.permission_in(&ws), "manual", "an unset workspace follows the default down");
    assert_eq!(app.permission_in(&own), "acceptEdits");
}

/// W6 migration: a settings file without `permission_default` gets today's value written on
/// load, so the level is a value on disk.
#[test]
fn migration_writes_explicit_mode() {
    let root = std::env::temp_dir().join(format!("orch-b1-migrate-{}", rand::random::<u32>()));
    std::fs::create_dir_all(&root).unwrap();
    let paths = Paths { config_dir: root.clone(), data_dir: root.clone() };
    std::fs::write(paths.settings_file(), "{\"orch_model\": \"opus\"}").unwrap();
    let s = crate::config::Settings::load(&paths);
    assert_eq!(s.permission_default, "bypassPermissions");
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(paths.settings_file()).unwrap()).unwrap();
    assert_eq!(v["permission_default"], "bypassPermissions", "written explicitly");
    assert_eq!(v["orch_model"], "opus", "the rest kept");
    let _ = std::fs::remove_dir_all(&root);
}

/// review-sw2-b1 LOW c: noting a session's epoch drops the entries of sessions no thread or
/// orchestrator holds any more; live ones stay.
#[test]
fn session_epochs_pruned() {
    let (app, _r, ws) = app_with_ws("prune");
    let mut st = app.store.lock().unwrap();
    st.session_epochs.insert("gone".into(), 1);
    st.session_epochs.insert("live".into(), 1);
    st.orchestrators.entry(crate::app::orch_key(&ws)).or_default().session_id = Some("live".into());
    st.note_session_epoch("new", 2);
    assert_eq!(st.session_epochs.keys().map(String::as_str).collect::<Vec<_>>(), vec!["live", "new"]);
}
