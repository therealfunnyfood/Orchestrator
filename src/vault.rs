//! Secrets vault for business workspaces.
//!
//! Values are encrypted with Windows DPAPI (bound to the Windows user account) and kept
//! in their own file (vault.json next to settings.json), never in state.json. The UI only
//! ever sees names. Each secret has a scope:
//!   - "approved" (default): only available to `run_approved`, which runs the exact command
//!     of an approved queue item with the secrets that item names;
//!   - "all": set as an environment variable in every session of the workspace.
//! App-level secrets (scope "app", device preview tokens) are kept apart from every workspace:
//! never exported as env, never handed to `run_approved`, never listed to agents.
//! Every value is redacted from whatever the app writes or shows (see `redact`).

use base64::Engine;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;
use std::sync::{Mutex, RwLock};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Secret {
    /// DPAPI-encrypted value, base64.
    pub blob: String,
    pub scope: String,
    pub added_at: f64,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct VaultFile {
    /// workspace -> name -> secret
    workspaces: BTreeMap<String, BTreeMap<String, Secret>>,
    /// App-level secrets (scope "app"): name -> secret. Set and cleared only from the window.
    app: BTreeMap<String, Secret>,
}

/// (name, value) of every secret in every workspace and the app-level namespace, for redaction.
pub(crate) static VALUES: RwLock<Vec<(String, String)>> = RwLock::new(Vec::new());

/// Bumped each time `VALUES` is rewritten, while its write lock is held: a cached
/// `scrub::SecretSet` built for an older generation is rebuilt.
pub(crate) static VAULT_GEN: AtomicU64 = AtomicU64::new(0);

/// Values shorter than this aren't redacted (they'd match ordinary text).
pub(crate) const MIN_REDACT: usize = 6;

pub use crate::scrub::{Cut, Shape};

/// Replace every secret value in `s` with [secret:NAME]. Also catches the JSON-escaped
/// form, so it works on serialized events too. Vault values only (`scrub::Secrets`).
pub fn redact(s: &str) -> String {
    crate::scrub::Secrets::global_vault_only().redact(s)
}

/// The one place free text is cut (`scrub::cut_scan_tests` holds every other cut to an
/// allowlist): redact `s`, shape it, then cut it (`scrub::Secrets::clip`).
pub fn redact_clip(s: &str, shape: Shape, cut: Cut) -> (String, usize) {
    crate::scrub::Secrets::global_vault_only().clip(s, shape, cut)
}

/// `redact_clip` to at most `max` chars, the last one an ellipsis when it was cut: a
/// one-line title or summary.
pub fn redact_line(s: &str, shape: Shape, max: usize) -> String {
    crate::scrub::Secrets::global_vault_only().line(s, shape, max)
}

/// The name of the first secret whose value appears in `s`.
pub fn contains_secret(s: &str) -> Option<String> {
    VALUES.read().unwrap().iter().find(|(_, v)| v.len() >= MIN_REDACT && s.contains(v.as_str())).map(|(n, _)| n.clone())
}

pub fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.len() <= 64 && n.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && n.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

/// The app's own provider keys (scope "app", never exported to sessions), which once sat in
/// plain text in settings.json. Only the startup migration and the window's settings path
/// (app/app_keys.rs, by its `KeyWriter`) set or clear them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppKey {
    /// The Anthropic API key (`api` backend).
    ApiKey,
    /// The key for the user's local model server.
    LocalToken,
    /// This install's shared-workspace link node key (iroh secret key, base64).
    // V1 removes this cfg(test).
    #[cfg(test)]
    PeerNode,
}

impl AppKey {
    fn name(self) -> &'static str {
        match self {
            AppKey::ApiKey => "ANTHROPIC_API_KEY",
            AppKey::LocalToken => "LOCAL_SERVER_KEY",
            // V1 removes this cfg(test).
            #[cfg(test)]
            AppKey::PeerNode => "LINK_NODE_KEY",
        }
    }
}

pub struct Vault {
    path: PathBuf,
    data: Mutex<VaultFile>,
    /// Set when vault.json was unreadable at load: what was restored (durable.rs).
    recovered: Option<String>,
}

impl Vault {
    pub fn load(path: PathBuf) -> Vault {
        let loaded = crate::durable::load_or_recover::<VaultFile>(&path);
        // Damaged copies may still hold secrets removed since: the user decides about them.
        let copies = crate::durable::corrupt_copies(&path);
        let recovered = loaded.warning.map(|w| if copies.is_empty() { w } else {
            format!("{w} Damaged copies kept beside it: {}. They may still hold secrets you removed or replaced later; delete them yourself once you don't need them.", copies.join(", "))
        });
        let v = Vault { path, data: Mutex::new(loaded.value.unwrap_or_default()), recovered };
        v.refresh_values();
        v
    }

    /// `scrub`: a secret was removed or its value replaced, so the backups are rewritten
    /// too (a restore must not bring the old value back). Err if vault.json wasn't saved.
    fn save(&self, data: &VaultFile, scrub: bool) -> Result<(), String> {
        if let Some(dir) = self.path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let text = serde_json::to_string_pretty(data).map_err(|e| format!("vault: {e}"))?;
        crate::durable::save(&self.path, text.as_bytes(), &mut crate::durable::Saver::check::<VaultFile>(&self.path))
            .map_err(|e| format!("couldn't save the vault: {e}"))?;
        if scrub {
            if let (Err(e), Some(dir)) = (crate::durable::overwrite_backups(&self.path, text.as_bytes()), self.path.parent()) {
                crate::config::log_line(dir, &format!("vault: {e} (it may still hold a removed or replaced secret)"));
            }
        }
        Ok(())
    }

    /// What load restored after finding vault.json damaged or missing, for the user.
    pub fn recovered(&self) -> Option<String> {
        self.recovered.clone()
    }

    fn refresh_values(&self) {
        let data = self.data.lock().unwrap();
        let mut vals = vec![];
        for secrets in data.workspaces.values().chain([&data.app]) {
            for (name, s) in secrets {
                if let Some(v) = decrypt(&s.blob) {
                    vals.push((name.clone(), v));
                }
            }
        }
        // Longest first, so a value that contains another is replaced whole.
        // Tests run many apps in one process: there the list only grows, so one test's
        // vault can't wipe another's (the app has one vault, and replaces it).
        let mut all = VALUES.write().unwrap();
        if cfg!(test) {
            for v in vals {
                if !all.contains(&v) {
                    all.push(v);
                }
            }
        } else {
            *all = vals;
        }
        all.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
        // Still under the write lock: a snapshot that read the old generation rebuilds.
        VAULT_GEN.fetch_add(1, std::sync::atomic::Ordering::Release);
    }

    fn ws_key(data: &VaultFile, ws: &str) -> String {
        data.workspaces.keys().find(|k| k.eq_ignore_ascii_case(ws)).cloned().unwrap_or_else(|| ws.to_string())
    }

    /// A name and value the vault can keep (and redact). The error never holds the value.
    fn check(name: &str, value: &str) -> Result<(), String> {
        if !valid_name(name) {
            return Err("secret names are like PINTEREST_TOKEN: capital letters, digits and _".into());
        }
        if value.is_empty() {
            return Err("the value is empty".into());
        }
        if value.len() < MIN_REDACT {
            return Err(format!("values shorter than {MIN_REDACT} characters can't be redacted reliably"));
        }
        Ok(())
    }

    pub fn set(&self, ws: &str, name: &str, value: &str, scope: &str) -> Result<(), String> {
        Self::check(name, value)?;
        let scope = if scope == "all" { "all" } else { "approved" };
        let blob = encrypt(value)?;
        {
            let mut data = self.data.lock().unwrap();
            let key = Self::ws_key(&data, ws);
            let replaced = data.workspaces.entry(key).or_default().insert(name.to_string(), Secret { blob, scope: scope.into(), added_at: crate::store::now() }).is_some();
            let _ = self.save(&data, replaced);
        }
        self.refresh_values();
        Ok(())
    }

    pub fn remove(&self, ws: &str, name: &str) -> bool {
        let removed = {
            let mut data = self.data.lock().unwrap();
            let key = Self::ws_key(&data, ws);
            let r = data.workspaces.get_mut(&key).and_then(|m| m.remove(name)).is_some();
            let _ = self.save(&data, r);
            r
        };
        self.refresh_values();
        removed
    }

    /// Names, scopes and dates (never values) for the UI.
    pub fn list(&self, ws: &str) -> Vec<(String, String, f64)> {
        let data = self.data.lock().unwrap();
        let key = Self::ws_key(&data, ws);
        data.workspaces.get(&key).map(|m| m.iter().map(|(n, s)| (n.clone(), s.scope.clone(), s.added_at)).collect()).unwrap_or_default()
    }

    /// Add or replace an app-level secret (scope "app"; the window's ops only, by its seal).
    pub fn set_app(&self, _seal: &crate::WindowSeal, name: &str, value: &str) -> Result<(), String> {
        Self::check(name, value)?;
        let blob = encrypt(value)?;
        {
            let mut data = self.data.lock().unwrap();
            let replaced = data.app.insert(name.to_string(), Secret { blob, scope: "app".into(), added_at: crate::store::now() }).is_some();
            let _ = self.save(&data, replaced);
        }
        self.refresh_values();
        Ok(())
    }

    /// Remove an app-level secret, from the file and its backups too.
    pub fn remove_app(&self, _seal: &crate::WindowSeal, name: &str) -> bool {
        let removed = {
            let mut data = self.data.lock().unwrap();
            let r = data.app.remove(name).is_some();
            let _ = self.save(&data, r);
            r
        };
        self.refresh_values();
        removed
    }

    /// An app-level secret's value, for `src/preview/*` only (design §5), read at request time
    /// and handed straight to the HTTP client's stdin config. None if unset or undecryptable.
    pub(crate) fn get_app(&self, name: &str) -> Option<String> {
        self.app_value(name)
    }

    fn app_value(&self, name: &str) -> Option<String> {
        self.data.lock().unwrap().app.get(name).and_then(|s| decrypt(&s.blob))
    }

    /// Set or replace one of the app's own provider keys. Ok only once vault.json is saved.
    /// Unlike `set_app`, a short value is kept (it just isn't redacted): a local server's key
    /// is whatever the user chose. Only app/app_keys.rs can build the `KeyWriter`.
    pub(crate) fn set_key(&self, _w: &crate::app::KeyWriter, key: AppKey, value: &str) -> Result<(), String> {
        if value.is_empty() {
            return Err("the value is empty".into());
        }
        let blob = encrypt(value)?;
        let saved = {
            let mut data = self.data.lock().unwrap();
            let replaced = data.app.insert(key.name().to_string(), Secret { blob, scope: "app".into(), added_at: crate::store::now() }).is_some();
            self.save(&data, replaced)
        };
        self.refresh_values();
        saved
    }

    /// Remove one of the app's own provider keys, from the file and its backups too.
    pub(crate) fn clear_key(&self, _w: &crate::app::KeyWriter, key: AppKey) -> Result<(), String> {
        let saved = {
            let mut data = self.data.lock().unwrap();
            let removed = data.app.remove(key.name()).is_some();
            self.save(&data, removed)
        };
        self.refresh_values();
        saved
    }

    /// One of the app's own provider keys. None if unset or undecryptable.
    pub(crate) fn get_key(&self, key: AppKey) -> Option<String> {
        self.app_value(key.name())
    }

    /// App-level secrets' names and dates (never values) for the UI.
    pub fn list_app(&self) -> Vec<(String, f64)> {
        self.data.lock().unwrap().app.iter().map(|(n, s)| (n.clone(), s.added_at)).collect()
    }

    /// Secrets scoped "all": environment variables for every session in the workspace.
    pub fn env_all(&self, ws: &str) -> Vec<(String, String)> {
        let data = self.data.lock().unwrap();
        let key = Self::ws_key(&data, ws);
        data.workspaces
            .get(&key)
            .map(|m| m.iter().filter(|(_, s)| s.scope == "all").filter_map(|(n, s)| decrypt(&s.blob).map(|v| (n.clone(), v))).collect())
            .unwrap_or_default()
    }

    /// Named secrets (any scope) for an approved command.
    pub fn get(&self, ws: &str, names: &[String]) -> Result<Vec<(String, String)>, String> {
        let data = self.data.lock().unwrap();
        let key = Self::ws_key(&data, ws);
        let m = data.workspaces.get(&key);
        names
            .iter()
            .map(|n| {
                let s = m.and_then(|m| m.get(n)).ok_or(format!("no secret named {n} in this workspace (add it in Settings → Secrets)"))?;
                decrypt(&s.blob).map(|v| (n.clone(), v)).ok_or(format!("secret {n} can't be decrypted on this Windows account"))
            })
            .collect()
    }
}

fn encrypt(value: &str) -> Result<String, String> {
    let bytes = dpapi(value.as_bytes(), true).ok_or("Windows couldn't encrypt the secret (DPAPI)")?;
    Ok(base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn decrypt(blob: &str) -> Option<String> {
    let bytes = base64::engine::general_purpose::STANDARD.decode(blob).ok()?;
    String::from_utf8(dpapi(&bytes, false)?).ok()
}

/// DPAPI encrypt/decrypt for the current Windows user.
#[cfg(windows)]
fn dpapi(input: &[u8], encrypt: bool) -> Option<Vec<u8>> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB};
    let inp = CRYPT_INTEGER_BLOB { cbData: input.len() as u32, pbData: input.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(&inp, std::ptr::null(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&inp, std::ptr::null_mut(), std::ptr::null(), std::ptr::null(), std::ptr::null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        }
    };
    if ok == 0 || out.pbData.is_null() {
        return None;
    }
    let v = unsafe { std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec() };
    unsafe { LocalFree(out.pbData as _) };
    Some(v)
}

#[cfg(not(windows))]
fn dpapi(_input: &[u8], _encrypt: bool) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The tests share the global list of values used for redaction.
    pub static SERIAL: Mutex<()> = Mutex::new(());

    /// Add a secret to the redaction list for a test (in tests the list only grows).
    pub fn add_secret(name: &str, value: &str) {
        let dir = std::env::temp_dir().join(format!("orch-vault-add-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Vault::load(dir.join("vault.json")).set(r"C:\test", name, value, "approved").unwrap();
    }

    /// A run of 6 bytes (the shortest value redacted) of `secret`, raw or JSON-escaped,
    /// that appears in `seen`.
    pub fn leak(seen: &str, secret: &str) -> Option<String> {
        let esc = serde_json::to_string(secret).unwrap();
        let esc = esc.trim_matches('"').to_string();
        for form in [secret, esc.as_str()] {
            let b = form.as_bytes();
            for at in 0..=b.len().saturating_sub(6) {
                if let Ok(w) = std::str::from_utf8(&b[at..at + 6]) {
                    if seen.contains(w) {
                        return Some(w.to_string());
                    }
                }
            }
        }
        None
    }

    #[test]
    fn dpapi_round_trip_and_no_plain_text_on_disk() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("orch-vault-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let v = Vault::load(dir.join("vault.json"));
        v.set("C:\\ws", "TEST_TOKEN", "tok_live_ABCDEF123456", "approved").unwrap();
        let on_disk = std::fs::read_to_string(dir.join("vault.json")).unwrap();
        assert!(!on_disk.contains("tok_live_ABCDEF123456"), "the value must not be stored in plain text");
        assert_eq!(v.get("c:\\WS", &["TEST_TOKEN".into()]).unwrap()[0].1, "tok_live_ABCDEF123456");
        assert!(v.env_all("C:\\ws").is_empty(), "approved-only secrets aren't environment variables");
        assert!(v.set("C:\\ws", "bad name", "xxxxxxxx", "all").is_err());
        assert!(v.remove("C:\\ws", "TEST_TOKEN"));
        assert!(v.get("C:\\ws", &["TEST_TOKEN".into()]).is_err());
    }

    /// A crash left vault.json empty or NUL-filled: the .bak is loaded, the damaged file
    /// kept, the user told, and a save never rotates the damaged bytes into a backup.
    #[test]
    fn a_damaged_vault_loads_its_backup_and_is_kept() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        for (n, damaged) in [(0, vec![]), (1, vec![0u8; 512])] {
            let dir = std::env::temp_dir().join(format!("orch-vault-durable-{n}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let v = Vault::load(dir.join("vault.json"));
            v.set(r"C:\ws", "KEEP_ME", "keep_value_123456", "approved").unwrap();
            assert_eq!(v.recovered(), None);
            std::fs::copy(dir.join("vault.json"), dir.join("vault.json.bak")).unwrap();
            std::fs::write(dir.join("vault.json"), &damaged).unwrap();
            // A damaged copy from an earlier crash: named too, it may hold removed secrets.
            std::fs::write(dir.join("vault.corrupt-20250101-000000.json"), b"").unwrap();
            let v = Vault::load(dir.join("vault.json"));
            assert_eq!(v.list(r"C:\ws").len(), 1, "the secret came back from the .bak");
            assert!(v.recovered().is_some_and(|w| w.contains("vault.json.bak")));
            assert!(v.recovered().is_some_and(|w| w.contains("vault.corrupt-20250101-000000.json") && w.contains("removed")), "the warning names every damaged copy: {:?}", v.recovered());
            let kept: Vec<Vec<u8>> = std::fs::read_dir(&dir).unwrap().flatten()
                .filter(|e| e.file_name().to_string_lossy().starts_with("vault.corrupt-"))
                .map(|e| std::fs::read(e.path()).unwrap()).collect();
            assert!(kept.contains(&damaged) && kept.len() == 2, "the damaged file is kept");
            v.set(r"C:\ws", "TWO", "second_value_123456", "approved").unwrap();
            for b in ["vault.json", "vault.json.bak"] {
                assert!(serde_json::from_slice::<serde_json::Value>(&std::fs::read(dir.join(b)).unwrap()).is_ok(), "{b} is good");
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// review-durable MED: a removed secret must not linger in a backup (a restore would
    /// bring it back): removing rewrites both backups.
    #[test]
    fn a_removed_secret_is_in_no_backup() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("orch-vault-gone-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let v = Vault::load(dir.join("vault.json"));
        for n in ["GONE_KEY", "STAY_ONE", "STAY_TWO", "STAY_THREE"] {
            v.set(r"C:\ws", n, "some_value_123456", "approved").unwrap();
        }
        assert!(std::fs::read_to_string(dir.join("vault.json.bak")).unwrap().contains("GONE_KEY"), "the backups had it");
        assert!(v.remove(r"C:\ws", "GONE_KEY"));
        for f in ["vault.json", "vault.json.bak", "vault.json.bak2"] {
            let t = std::fs::read_to_string(dir.join(f)).unwrap_or_default();
            assert!(!t.contains("GONE_KEY"), "{f} still has the removed secret");
            assert!(t.is_empty() || t.contains("STAY_THREE"), "{f} has the current secrets");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// rereview-durable MED: replacing a secret's value must not leave the old value in a
    /// backup (a restore would bring it back): a replace rewrites both backups.
    #[test]
    fn a_replaced_secret_value_is_in_no_backup() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("orch-vault-replace-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let v = Vault::load(dir.join("vault.json"));
        v.set(r"C:\ws", "ROTATED_KEY", "old_value_123456", "approved").unwrap();
        let blob = |t: &str| serde_json::from_str::<VaultFile>(t).ok().and_then(|f| f.workspaces.values().find_map(|m| m.get("ROTATED_KEY").map(|s| s.blob.clone())));
        let old = blob(&std::fs::read_to_string(dir.join("vault.json")).unwrap()).unwrap();
        v.set(r"C:\ws", "OTHER_ONE", "some_value_123456", "approved").unwrap();
        v.set(r"C:\ws", "OTHER_TWO", "some_value_123456", "approved").unwrap();
        assert!(std::fs::read_to_string(dir.join("vault.json.bak2")).unwrap().contains(&old), "the backups had the old value");
        v.set(r"C:\ws", "ROTATED_KEY", "new_value_123456", "approved").unwrap();
        for f in ["vault.json", "vault.json.bak", "vault.json.bak2"] {
            let t = std::fs::read_to_string(dir.join(f)).unwrap();
            assert!(!t.contains(&old), "{f} still has the old value");
            assert!(blob(&t).is_some(), "{f} has the current secret");
        }
        assert_eq!(v.get(r"C:\ws", &["ROTATED_KEY".into()]).unwrap()[0].1, "new_value_123456");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn secrets_are_redacted_in_stored_transcripts() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("orch-redact-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let v = Vault::load(dir.join("vault.json"));
        v.set("C:\\ws", "PIN_TOKEN", "pina_SECRET\"value\\42", "all").unwrap();
        let hub = crate::events::Hub::new(dir.join("transcripts"), dir.join("media"));
        hub.emit("t1", serde_json::json!({"kind": "tool_use", "name": "Bash", "input": "curl -H 'Authorization: Bearer pina_SECRET\"value\\42' https://api.example"}));
        hub.emit("t1", serde_json::json!({"kind": "text", "text": "the token is pina_SECRET\"value\\42"}));
        let saved = std::fs::read_to_string(hub.path("t1")).unwrap();
        assert!(!saved.contains("pina_SECRET"), "secret leaked into the transcript: {saved}");
        assert_eq!(saved.matches("[secret:PIN_TOKEN]").count(), 2);
        assert_eq!(redact("plain text"), "plain text");
        v.remove("C:\\ws", "PIN_TOKEN");
    }

    /// Scrub plan review N1: text redacted before `Vault::load` caches a snapshot without the
    /// vault's values; the load bumps the generation, so the next redaction (and the next
    /// line a hub saves and sends) has them. Asserts on a unique value only.
    #[test]
    fn snapshot_before_load_then_load_redacts() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("orch-vault-gen-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let value = format!("gen_{:016x}_unique", rand::random::<u64>());
        let hub = crate::events::Hub::new(dir.join("t"), dir.join("m"));
        let mut rx = hub.subscribe_all();
        assert_eq!(redact(&value), value, "not in the vault yet: a snapshot without it is cached");
        hub.emit("g1", serde_json::json!({"kind": "text", "text": value}));
        // vault.json as an earlier run left it: only `load` reads it in.
        let mut file = VaultFile::default();
        file.workspaces.entry(r"C:\ws".into()).or_default().insert("GEN_KEY".into(), Secret { blob: encrypt(&value).unwrap(), scope: "approved".into(), added_at: 0.0 });
        std::fs::write(dir.join("vault.json"), serde_json::to_string(&file).unwrap()).unwrap();
        let _v = Vault::load(dir.join("vault.json"));
        assert_eq!(redact(&value), "[secret:GEN_KEY]");
        hub.emit("g1", serde_json::json!({"kind": "text", "text": value}));
        let saved = std::fs::read_to_string(hub.path("g1")).unwrap();
        let lines: Vec<&str> = saved.lines().collect();
        assert!(lines[0].contains(&value), "before the load: {saved}");
        assert!(!lines[1].contains(&value) && lines[1].contains("[secret:GEN_KEY]"), "after the load: {saved}");
        let (first, second) = (rx.try_recv().unwrap(), rx.try_recv().unwrap());
        assert!(first.contains(&value) && !second.contains(&value) && second.contains("[secret:GEN_KEY]"), "{second}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Device preview §5: an app-level secret is redacted like any other (its value is in
    /// `VALUES`), in events, saved transcripts and broadcasts, and no workspace can read it.
    #[test]
    fn app_secrets_are_redacted_and_no_workspace_reads_them() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("orch-vault-app-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let v = Vault::load(dir.join("vault.json"));
        let value = "apptok_9f3Kq\"only\\here";
        v.set_app(&crate::test_seal(), "APP_TEST_TOKEN", value).unwrap();
        // Redaction: plain, JSON-escaped (events), saved and broadcast.
        assert_eq!(redact(&format!("provider said: bad token {value}")), "provider said: bad token [secret:APP_TEST_TOKEN]");
        let hub = crate::events::Hub::new(dir.join("transcripts"), dir.join("media"));
        let mut rx = hub.subscribe_all();
        hub.emit("t1", serde_json::json!({"kind": "text", "text": format!("token {value}")}));
        hub.broadcast(serde_json::json!({"kind": "toast", "text": format!("error: {value}")}));
        let saved = std::fs::read_to_string(hub.path("t1")).unwrap();
        assert_eq!(leak(&saved, value), None, "the value leaked into the transcript: {saved}");
        assert!(saved.contains("[secret:APP_TEST_TOKEN]"));
        let mut sent = String::new();
        while let Ok(m) = rx.try_recv() {
            sent.push_str(&m);
        }
        assert!(sent.contains("[secret:APP_TEST_TOKEN]"), "{sent}");
        assert_eq!(leak(&sent, value), None, "the value leaked into a broadcast: {sent}");
        // Names and dates only, and only from the app-level list.
        let listed = v.list_app();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].0, "APP_TEST_TOKEN");
        assert!(listed[0].1 > 0.0, "set on a date");
        // No workspace sees it: not by name, not as env, not in its list (any casing of a path).
        for ws in [r"C:\ws", "app", ""] {
            assert!(v.get(ws, &["APP_TEST_TOKEN".into()]).is_err(), "workspace {ws:?} read an app secret");
            assert!(v.env_all(ws).is_empty(), "workspace {ws:?} got an app secret as env");
            assert!(v.list(ws).is_empty(), "workspace {ws:?} lists an app secret");
        }
        // On disk: encrypted, apart from the workspaces.
        let text = std::fs::read_to_string(dir.join("vault.json")).unwrap();
        assert_eq!(leak(&text, value), None, "plain value on disk");
        let file: VaultFile = serde_json::from_str(&text).unwrap();
        assert!(file.workspaces.is_empty() && file.app.contains_key("APP_TEST_TOKEN"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Clearing an app-level secret removes it from the vault, the file and its backups, and
    /// a reload doesn't bring it back.
    #[test]
    fn clearing_an_app_secret_really_removes_it() {
        let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("orch-vault-app-clear-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let v = Vault::load(dir.join("vault.json"));
        v.set_app(&crate::test_seal(), "CLEARED_TOKEN", "cleared_value_123456").unwrap();
        for n in ["STAY_ONE", "STAY_TWO", "STAY_THREE"] {
            v.set_app(&crate::test_seal(), n, "some_value_123456").unwrap();
        }
        let blob = |t: &str| serde_json::from_str::<VaultFile>(t).ok().and_then(|f| f.app.get("CLEARED_TOKEN").map(|s| s.blob.clone()));
        let old = blob(&std::fs::read_to_string(dir.join("vault.json")).unwrap()).expect("stored");
        assert!(std::fs::read_to_string(dir.join("vault.json.bak")).unwrap().contains(&old), "the backups had it");
        assert!(v.remove_app(&crate::test_seal(), "CLEARED_TOKEN"));
        assert!(!v.remove_app(&crate::test_seal(), "CLEARED_TOKEN"), "already gone");
        assert!(!v.list_app().iter().any(|(n, _)| n == "CLEARED_TOKEN"));
        for f in ["vault.json", "vault.json.bak", "vault.json.bak2"] {
            let t = std::fs::read_to_string(dir.join(f)).unwrap_or_default();
            assert!(!t.contains("CLEARED_TOKEN") && !t.contains(&old), "{f} still has the cleared secret");
        }
        let again = Vault::load(dir.join("vault.json"));
        assert_eq!(again.list_app().into_iter().map(|(n, _)| n).collect::<Vec<_>>(), ["STAY_ONE", "STAY_THREE", "STAY_TWO"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `redact_clip`'s own behavior on search snippets and slugs (the source scan that holds every
/// other cut to an allowlist is `scrub::cut_scan_tests`).
#[cfg(test)]
mod snippet_cut_tests {
    /// Search snippets and file-name slugs are cut from free text too: a secret saved in
    /// clear before it was added to the vault (or in a capture's first line) is redacted
    /// before the cut, whole and across it.
    #[test]
    fn snippets_and_slugs_are_cut_after_redacting() {
        let _g = super::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let secret = "snipslug7q2w9e4r6t1y";
        super::tests::add_secret("SNIP_SLUG", secret);
        for pad in [0, 50, 55, 60, 65, 100] {
            let text = format!("{} findme {secret} after", "p".repeat(pad));
            let line = serde_json::json!({"kind": "text", "text": text}).to_string();
            let hits = crate::events::search_lines(&line, "k", "t", "findme", 5);
            assert_eq!(hits.len(), 1);
            let snip = hits[0]["snippet"].as_str().unwrap();
            assert_eq!(super::tests::leak(snip, secret), None, "pad {pad}: {snip}");
        }
        for pad in [0, 20, 30, 35] {
            let text = format!("{} {secret} after\nmore", "s".repeat(pad));
            for slug in [crate::queue::slug(&text), crate::inbox::slug_from(&text)] {
                assert_eq!(super::tests::leak(&slug, secret), None, "pad {pad}: {slug}");
            }
        }
    }
}

/// The app's provider keys (`AppKey`) are written only by app/app_keys.rs (the startup
/// migration and the window's settings path): `set_key`/`clear_key` take a `KeyWriter`, and the
/// compiler stops any other module from building one. This only checks the type stays that
/// way: its field private, and defined and built in that one file.
#[cfg(test)]
mod app_key_writer_tests {
    use crate::test_scan::{production, sources};

    #[test]
    fn only_app_keys_rs_can_build_a_key_writer() {
        let files = sources();
        let keys = &files.iter().find(|(n, _)| n == "app/app_keys.rs").expect("app/app_keys.rs").1;
        assert!(keys.contains("
pub(crate) struct KeyWriter(());
"), "KeyWriter's field must stay private");
        assert!(!keys.lines().any(|l| l.trim_start().starts_with("mod ") || l.trim_start().starts_with("pub mod ")), "app_keys.rs has no child modules (they could build one)");
        // Inside it, one is built only as a direct argument to a write, or by the test helper:
        // never returned, stored or handed out.
        let lines: Vec<&str> = keys.lines().collect();
        for (i, l) in lines.iter().enumerate() {
            let built = if l.starts_with("pub(crate) struct KeyWriter(());") { 0 } else { l.matches("KeyWriter(())").count() };
            let as_arg = l.matches(".set_key(&KeyWriter(()), ").count() + l.matches(".clear_key(&KeyWriter(()), ").count();
            let test_helper = l.trim() == "KeyWriter(())" && i >= 2 && lines[i - 1].trim() == "pub(super) fn test_key_writer() -> KeyWriter {" && lines[i - 2].trim() == "#[cfg(test)]";
            assert!(built == as_arg || (built == 1 && test_helper), "app/app_keys.rs:{}: a KeyWriter built other than as a write's argument: {l}", i + 1);
        }
        for (name, src) in files.iter().filter(|(n, _)| n != "app/app_keys.rs") {
            let code = production(name, src);
            assert!(!code.contains("struct KeyWriter") && !code.contains("KeyWriter(()"), "{name} defines or builds a KeyWriter: only app/app_keys.rs may");
        }
    }
}
