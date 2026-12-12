//! The only code that writes the app's provider keys (the API key and the local server key)
//! to the vault: the startup migration and the window's settings path. The vault's
//! `set_key`/`clear_key` take a `KeyWriter`, which only this module can build, so the compiler
//! keeps every other module (HTTP routes, MCP, the phone API) from writing them.

use super::*;
use crate::vault::AppKey;

/// Proof that a key write comes from this module: its field is private, so nothing outside
/// can build one. Never handed out (no Clone, no fn returns one outside tests).
pub(crate) struct KeyWriter(());

/// For tests elsewhere in the app module: a key writer.
#[cfg(test)]
pub(super) fn test_key_writer() -> KeyWriter {
    KeyWriter(())
}

/// The API key and the local server key live in the vault (scope app). A key an older version
/// left in plain text in settings.json is moved there first and wiped from the file (and its
/// backups) only once the vault has saved it: a crash in between leaves it in both places, and
/// the next start finishes the move. A key the vault can't take stays in the file and is used
/// as is. Never logs a value.
pub(super) fn load_app_keys(s: &mut Settings, vault: &crate::vault::Vault, paths: &Paths) {
    let mut moved = false;
    for (key, what, legacy, value) in [
        (AppKey::ApiKey, "API key", &mut s.legacy_api_key, &mut s.api_key),
        (AppKey::LocalToken, "local server key", &mut s.legacy_local_token, &mut s.local_token),
    ] {
        let plain = legacy.trim().to_string();
        if plain.is_empty() {
            moved |= !legacy.is_empty();
            legacy.clear();
            *value = vault.get_key(key).unwrap_or_default();
            continue;
        }
        match vault.set_key(&KeyWriter(()), key, &plain) {
            Ok(()) => {
                legacy.clear();
                moved = true;
            }
            Err(e) => crate::config::log_line(&paths.data_dir, &format!("vault: couldn't move the {what} out of settings.json yet ({e}); it stays there until the next start")),
        }
        *value = plain;
    }
    if moved || Settings::backups_hold_keys(paths) {
        if let Err(e) = s.save_scrubbed(paths) {
            crate::config::log_line(&paths.data_dir, &format!("settings: couldn't wipe a key moved to the vault from settings.json ({e}); the next start tries again"));
        }
    }
}

impl App {
    /// This install's link node key (`AppKey::PeerNode`, vault scope app, DPAPI): made on first
    /// use only (the link endpoint asks when it comes up). A stored value that isn't a key is
    /// an error, never replaced: guests pin the node id it proves.
    // V1 removes this cfg(test) (the endpoint lifecycle it wires is the first caller).
    #[cfg(test)]
    pub(crate) fn link_node_key(&self) -> Result<[u8; 32], String> {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD;
        if let Some(v) = self.vault.get_key(AppKey::PeerNode) {
            return b64.decode(v.trim()).ok().and_then(|b| <[u8; 32]>::try_from(b).ok()).ok_or_else(|| "the link node key in the vault is unreadable".to_string());
        }
        let k: [u8; 32] = rand::random();
        self.vault.set_key(&KeyWriter(()), AppKey::PeerNode, &b64.encode(k))?;
        Ok(k)
    }

    /// The API key and the local server key, from the window only (IPC `settings_user`): taken
    /// out of `patch` and saved to the vault (scope app), never to settings.json. An empty
    /// `local_token` or `clear_api_key: true` clears the key. The rest of the patch is for
    /// `update_settings`.
    pub fn update_app_keys(&self, _seal: &crate::WindowSeal, patch: &mut Value) -> Result<(), String> {
        let Some(obj) = patch.as_object_mut() else { return Ok(()) };
        let text = |v: Option<Value>| v.as_ref().and_then(Value::as_str).map(|v| v.trim().to_string());
        let mut changes = vec![];
        if let Some(v) = text(obj.remove("api_key")).filter(|v| !v.is_empty()) {
            changes.push((AppKey::ApiKey, v));
        }
        if obj.remove("clear_api_key").and_then(|v| v.as_bool()) == Some(true) {
            changes.push((AppKey::ApiKey, String::new()));
        }
        if let Some(v) = text(obj.remove("local_token")) {
            changes.push((AppKey::LocalToken, v));
        }
        // A plain-text key the start couldn't move (the vault didn't save) is replaced now: it
        // goes from settings.json and its backups too, or the next start would bring it back.
        let mut wipe = false;
        for (key, v) in changes {
            if v.is_empty() { self.vault.clear_key(&KeyWriter(()), key)? } else { self.vault.set_key(&KeyWriter(()), key, &v)? }
            let mut s = self.settings.write().unwrap();
            let s = &mut *s;
            let (value, legacy) = if key == AppKey::ApiKey { (&mut s.api_key, &mut s.legacy_api_key) } else { (&mut s.local_token, &mut s.legacy_local_token) };
            *value = v;
            wipe |= !legacy.is_empty();
            legacy.clear();
        }
        if wipe {
            self.settings().save_scrubbed(&self.paths).map_err(|e| format!("the key is saved, but its old copy couldn't be wiped from settings.json: {e}"))?;
        }
        self.touch();
        Ok(())
    }
}
