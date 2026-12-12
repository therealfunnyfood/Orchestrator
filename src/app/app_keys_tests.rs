//! The API key and the local server key live in the vault (scope app), never in settings.json:
//! a plain-text key an older version left there is moved on start, the settings output shows
//! only `*_set`, and the window's settings path sets and clears the vault entries.

use super::*;
use crate::vault::tests::leak;
use crate::vault::{AppKey, Vault};

const API: &str = "sk-test-legacy-Q7xV2mK9pL4wZ8nB";
const LOCAL: &str = "lt-legacy-R5tY8uI1oP3sD6";

fn root(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("orch-appkeys-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    std::fs::write(root.join("state.json"), json!({"workspace": ws, "open_workspaces": [ws]}).to_string()).unwrap();
    root
}

fn open(root: &Path) -> Arc<App> {
    App::new(Paths { config_dir: root.to_path_buf(), data_dir: root.to_path_buf() }, "t".repeat(40))
}

/// settings.json and its backups, as they are on disk.
fn settings_files(root: &Path) -> String {
    ["settings.json", "settings.json.bak", "settings.json.bak2"].iter().map(|f| std::fs::read_to_string(root.join(f)).unwrap_or_default()).collect::<Vec<_>>().join("\n")
}

/// What an older version saved: the keys in plain text, in the file and in both backups.
fn write_legacy(root: &Path) {
    let old = json!({"api_key": API, "local_token": LOCAL, "theme": "light"}).to_string();
    for f in ["settings.json", "settings.json.bak", "settings.json.bak2"] {
        std::fs::write(root.join(f), &old).unwrap();
    }
}

fn assert_clean(root: &Path) {
    let files = settings_files(root);
    for v in [API, LOCAL] {
        assert_eq!(leak(&files, v), None, "a key is still in plain text in settings.json or a backup: {files}");
    }
    let s: Value = serde_json::from_str(&std::fs::read_to_string(root.join("settings.json")).unwrap()).unwrap();
    assert!(s.get("api_key").is_none() && s.get("local_token").is_none(), "{s}");
    let vault = std::fs::read_to_string(root.join("vault.json")).unwrap();
    assert!(leak(&vault, API).is_none() && leak(&vault, LOCAL).is_none(), "the vault holds them encrypted");
}

/// Round trip: the keys move to the vault, leave settings.json and its backups, and come back
/// from the vault on the next start; other settings are kept.
#[test]
fn legacy_keys_move_to_the_vault_and_leave_settings_json() {
    let root = root("migrate");
    write_legacy(&root);
    let app = open(&root);
    let s = app.settings();
    assert_eq!((s.api_key.as_str(), s.local_token.as_str(), s.theme.as_str()), (API, LOCAL, "light"));
    assert_clean(&root);
    drop(app);
    let again = open(&root);
    let s = again.settings();
    assert_eq!((s.api_key.as_str(), s.local_token.as_str()), (API, LOCAL), "read back from the vault");
    assert_eq!(again.settings_json()["api_key_set"], true);
    assert_clean(&root);
    let _ = std::fs::remove_dir_all(&root);
}

/// A crash after the vault saved the keys but before settings.json was wiped: both hold them,
/// and the next start finishes the move.
#[test]
fn a_crash_between_the_vault_write_and_the_wipe_is_finished_next_start() {
    let root = root("crash");
    write_legacy(&root);
    let vault = Vault::load(root.join("vault.json"));
    vault.set_key(&super::app_keys::test_key_writer(), AppKey::ApiKey, API).unwrap();
    vault.set_key(&super::app_keys::test_key_writer(), AppKey::LocalToken, LOCAL).unwrap();
    drop(vault);
    let app = open(&root);
    assert_eq!((app.settings().api_key.as_str(), app.settings().local_token.as_str()), (API, LOCAL));
    assert_clean(&root);
    let _ = std::fs::remove_dir_all(&root);
}

/// A crash after settings.json was saved but before its backups were rewritten: the next start
/// sees a backup still holding a key and rewrites them.
#[test]
fn a_crash_before_the_backups_were_rewritten_is_finished_next_start() {
    let root = root("crash-bak");
    write_legacy(&root);
    drop(open(&root));
    let old = json!({"api_key": API, "local_token": LOCAL}).to_string();
    std::fs::write(root.join("settings.json.bak"), &old).unwrap();
    let app = open(&root);
    assert_eq!(app.settings().api_key, API);
    assert_clean(&root);
    let _ = std::fs::remove_dir_all(&root);
}

/// The vault couldn't save: the plain-text key isn't wiped, so nothing is lost, and the app
/// still uses it.
#[test]
fn a_key_the_vault_cant_save_stays_in_settings_json() {
    let root = root("novault");
    write_legacy(&root);
    // vault.json can't be replaced: it's read-only.
    std::fs::write(root.join("vault.json"), "{}").unwrap();
    let writable = std::fs::metadata(root.join("vault.json")).unwrap().permissions();
    let mut ro = writable.clone();
    ro.set_readonly(true);
    std::fs::set_permissions(root.join("vault.json"), ro).unwrap();
    let app = open(&root);
    assert_eq!((app.settings().api_key.as_str(), app.settings().local_token.as_str()), (API, LOCAL), "the app still works");
    let s: Value = serde_json::from_str(&std::fs::read_to_string(root.join("settings.json")).unwrap()).unwrap();
    assert_eq!((s["api_key"].as_str(), s["local_token"].as_str()), (Some(API), Some(LOCAL)), "not wiped before the vault confirmed");
    std::fs::set_permissions(root.join("vault.json"), writable).unwrap();
    let _ = std::fs::remove_dir_all(&root);
}

/// review-mp-1a MED: the vault couldn't save at start, so the plain-text keys stayed in
/// settings.json; the window then replaces one key and clears the other. The next start must
/// not bring the old keys back from settings.json or its backups.
#[test]
fn a_key_changed_after_a_failed_migration_does_not_come_back() {
    let root = root("redo");
    write_legacy(&root);
    std::fs::write(root.join("vault.json"), "{}").unwrap();
    let writable = std::fs::metadata(root.join("vault.json")).unwrap().permissions();
    let mut ro = writable.clone();
    ro.set_readonly(true);
    std::fs::set_permissions(root.join("vault.json"), ro).unwrap();
    let app = open(&root);
    assert_eq!(app.settings().api_key, API, "still on the plain-text key");
    std::fs::set_permissions(root.join("vault.json"), writable).unwrap();
    let newer = "sk-test-newer-T6yU9iO2pA5sD8";
    app.update_app_keys(&crate::test_seal(), &mut json!({"api_key": newer, "local_token": ""})).unwrap();
    drop(app);
    let files = settings_files(&root);
    for v in [API, LOCAL] {
        assert_eq!(leak(&files, v), None, "an old key is still in settings.json or a backup: {files}");
    }
    let again = open(&root);
    assert_eq!((again.settings().api_key.as_str(), again.settings().local_token.as_str()), (newer, ""), "the old keys came back");
    let _ = std::fs::remove_dir_all(&root);
}

/// The window's path sets and clears the vault entries; no settings output (the settings view,
/// /api/state's defaults, setup status, settings.json) ever holds a value; update_settings (the
/// HTTP and agent paths) refuses the keys.
#[test]
fn keys_are_set_and_cleared_in_the_vault_and_never_shown() {
    let root = root("ipc");
    let app = open(&root);
    let api = "sk-test-ipc-H3jK8lM2nB5vC9xZ";
    let local = "lt-ipc-W4eR7tY1uIoP";
    let mut patch = json!({"api_key": api, "local_token": local, "theme": "light"});
    app.update_app_keys(&crate::test_seal(), &mut patch).unwrap();
    assert_eq!(patch, json!({"theme": "light"}), "the keys are taken out of the patch");
    app.update_settings(&patch).unwrap();
    let vault = Vault::load(root.join("vault.json"));
    assert_eq!((vault.get_key(AppKey::ApiKey).as_deref(), vault.get_key(AppKey::LocalToken).as_deref()), (Some(api), Some(local)));
    let shown = [app.settings_json(), app.state_json(), crate::setup::status(&app.settings())].iter().map(Value::to_string).collect::<Vec<_>>().join("\n")
        + &settings_files(&root);
    for v in [api, local] {
        assert_eq!(leak(&shown, v), None, "a key value is in the settings output: {shown}");
    }
    let sj = app.settings_json();
    assert_eq!((&sj["api_key_set"], &sj["local_token_set"]), (&json!(true), &json!(true)));
    for k in APP_KEY_SETTINGS {
        let e = app.update_settings(&json!({k: "sk-test-sneaky-123456"})).unwrap_err();
        assert!(e.contains("only from the app's window"), "{k}: {e}");
    }
    assert_eq!(app.settings().api_key, api, "the refused patch changed nothing");
    app.update_app_keys(&crate::test_seal(), &mut json!({"clear_api_key": true, "local_token": ""})).unwrap();
    let sj = app.settings_json();
    assert_eq!((&sj["api_key_set"], &sj["local_token_set"]), (&json!(false), &json!(false)));
    drop(app);
    let vault = Vault::load(root.join("vault.json"));
    assert_eq!((vault.get_key(AppKey::ApiKey), vault.get_key(AppKey::LocalToken)), (None, None), "cleared from the vault");
    let again = open(&root);
    assert!(again.settings().api_key.is_empty() && again.settings().local_token.is_empty(), "still cleared after a restart");
    let _ = std::fs::remove_dir_all(&root);
}

/// Every vault mutator refreshes the redaction list through `refresh_values`, which bumps the
/// generation: the next snapshot sees a key set by `set_key` (scrub plan review N1), and
/// `clear_key` moves the generation too.
#[test]
fn mutator_refresh_bumps_generation() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = root("gen");
    let vault = Vault::load(root.join("vault.json"));
    let value = format!("sk-gen-{:016x}", rand::random::<u64>());
    assert_eq!(crate::vault::redact(&value), value, "a snapshot without it is cached");
    vault.set_key(&super::app_keys::test_key_writer(), AppKey::ApiKey, &value).unwrap();
    assert_eq!(crate::vault::redact(&value), "[secret:ANTHROPIC_API_KEY]");
    let g = crate::vault::VAULT_GEN.load(std::sync::atomic::Ordering::Acquire);
    vault.clear_key(&super::app_keys::test_key_writer(), AppKey::ApiKey).unwrap();
    assert!(crate::vault::VAULT_GEN.load(std::sync::atomic::Ordering::Acquire) > g);
    let _ = std::fs::remove_dir_all(&root);
}

/// The link node key (`AppKey::PeerNode`): made on first use and kept in the vault, the same
/// key on every later call and start; a stored value that doesn't read as a key is an error,
/// never silently replaced (members pin the node id it proves).
#[test]
fn link_node_key_is_made_once_kept_and_never_silently_replaced() {
    let root = root("node");
    let app = open(&root);
    assert_eq!(app.vault.get_key(AppKey::PeerNode), None, "nothing is made before it's needed");
    let k = app.link_node_key().unwrap();
    assert_eq!(app.link_node_key().unwrap(), k);
    assert!(app.vault.get_key(AppKey::PeerNode).is_some());
    drop(app);
    let app = open(&root);
    assert_eq!(app.link_node_key().unwrap(), k, "kept across a restart");
    app.vault.set_key(&super::app_keys::test_key_writer(), AppKey::PeerNode, "not-a-key").unwrap();
    assert!(app.link_node_key().is_err());
    assert_eq!(app.vault.get_key(AppKey::PeerNode).as_deref(), Some("not-a-key"), "an unreadable key is left for the user, not replaced");
    let _ = std::fs::remove_dir_all(&root);
}
