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
static VALUES: RwLock<Vec<(String, String)>> = RwLock::new(Vec::new());

/// Values shorter than this aren't redacted (they'd match ordinary text).
const MIN_REDACT: usize = 6;

/// Replace every secret value in `s` with [secret:NAME]. Also catches the JSON-escaped
/// form, so it works on serialized events too.
pub fn redact(s: &str) -> String {
    let values = VALUES.read().unwrap();
    if values.is_empty() {
        return s.to_string();
    }
    let mut out = s.to_string();
    for (name, value) in values.iter().filter(|(_, v)| v.len() >= MIN_REDACT) {
        let tag = format!("[secret:{name}]");
        if out.contains(value.as_str()) {
            out = out.replace(value.as_str(), &tag);
        }
        let escaped = serde_json::to_string(value).unwrap_or_default();
        let escaped = escaped.trim_matches('"');
        if escaped != value && out.contains(escaped) {
            out = out.replace(escaped, &tag);
        }
    }
    out
}

/// What `redact_clip` keeps of the redacted, shaped text.
#[derive(Clone, Copy, Debug)]
pub enum Cut {
    /// The first n chars.
    Chars(usize),
    /// The first n bytes (fewer, to end on a char boundary).
    Bytes(usize),
    /// The last n chars.
    LastChars(usize),
    /// The last n bytes (fewer, to start on a char boundary).
    LastBytes(usize),
}

/// How `redact_clip` shapes the text after redacting it and before cutting it. Shaping
/// comes after redacting: picking one line of a multi-line secret, or joining its
/// whitespace, would leave a part that no longer matches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    AsIs,
    /// All on one line, runs of whitespace as one space.
    OneLine,
    /// The first non-empty line, trimmed.
    FirstLine,
}

/// The one place free text is cut (a source scan in the tests below holds every other
/// cut to an allowlist): redact `s`, shape it, then cut it. Redacting comes first: a cut
/// through a secret leaves a part that no longer matches, so redacting afterwards would
/// leave that part in clear. (Cutting a `[secret:NAME]` tag is harmless.) Returns the
/// text and how much was dropped, in the cut's unit (0: nothing was cut).
pub fn redact_clip(s: &str, shape: Shape, cut: Cut) -> (String, usize) {
    let red = redact(s);
    let t = match shape {
        Shape::AsIs => red,
        Shape::OneLine => red.split_whitespace().collect::<Vec<_>>().join(" "),
        Shape::FirstLine => red.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string(),
    };
    let (keep, dropped) = match cut {
        Cut::Chars(n) => match t.char_indices().nth(n) {
            Some((at, _)) => (0..at, t[at..].chars().count()),
            None => (0..t.len(), 0),
        },
        Cut::LastChars(n) => {
            let skip = t.chars().count().saturating_sub(n);
            (t.char_indices().nth(skip).map_or(t.len(), |(i, _)| i)..t.len(), skip)
        }
        Cut::Bytes(n) => {
            let mut end = n.min(t.len());
            while !t.is_char_boundary(end) {
                end -= 1;
            }
            (0..end, t.len() - end)
        }
        Cut::LastBytes(n) => {
            let mut start = t.len().saturating_sub(n);
            while !t.is_char_boundary(start) {
                start += 1;
            }
            (start..t.len(), start)
        }
    };
    if dropped == 0 {
        return (t, 0);
    }
    (t[keep].to_string(), dropped)
}

/// `redact_clip` to at most `max` chars, the last one an ellipsis when it was cut: a
/// one-line title or summary.
pub fn redact_line(s: &str, shape: Shape, max: usize) -> String {
    let (mut t, cut) = redact_clip(s, shape, Cut::Chars(max));
    if cut > 0 {
        t.pop();
        t.push('…');
    }
    t
}

/// The longest form (raw or JSON-escaped) of any value `redact` replaces: a streamed text
/// must hold back one byte less than this, so a secret split across chunks is still
/// caught (external review C5).
pub fn max_len() -> usize {
    VALUES.read().unwrap().iter().filter(|(_, v)| v.len() >= MIN_REDACT)
        .map(|(_, v)| v.len().max(serde_json::to_string(v).map_or(0, |e| e.len().saturating_sub(2)))).max().unwrap_or(0)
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
/// set or clear them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AppKey {
    /// The Anthropic API key (`api` backend).
    ApiKey,
    /// The key for the user's local model server.
    LocalToken,
}

impl AppKey {
    fn name(self) -> &'static str {
        match self {
            AppKey::ApiKey => "ANTHROPIC_API_KEY",
            AppKey::LocalToken => "LOCAL_SERVER_KEY",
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
    /// is whatever the user chose. Callers are held to an allowlist (`app_key_scan_tests`).
    pub(crate) fn set_key(&self, key: AppKey, value: &str) -> Result<(), String> {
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
    pub(crate) fn clear_key(&self, key: AppKey) -> Result<(), String> {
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
        let mut rx = hub.tx.subscribe();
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

/// The source scan behind `redact_clip`: every other cut in src/ is on the allowlist, with
/// the reason it can't hold part of a secret [review-wsredact round 2: fail closed, not
/// another hand sweep]. A new cut fails `every_cut_in_src_is_redact_clip_or_allowlisted`.
#[cfg(test)]
mod cut_scan_tests {
    use super::{redact_clip, redact_line, Cut, Shape};
    use std::path::{Path, PathBuf};

    /// (file under src/, a substring of the cut's line, why it's safe). One entry may
    /// cover several lines of one file.
    const ALLOWED: &[(&str, &str, &str)] = &[
        // The helper itself.
        ("vault.rs", "t.char_indices().nth(", "redact_clip: cuts text it has just redacted"),
        ("vault.rs", "(0..at, t[at..]", "redact_clip: cuts text it has just redacted"),
        // Content pipelines: caps on lists (error messages, file ids), not cuts of text.
        ("pipeline.rs", "e.truncate(MAX_ERRORS)", "caps the number of error lines, each kept whole"),
        ("pipeline.rs", "ids.truncate(MAX_PIPELINES)", "caps how many pipeline files are listed"),
        ("app/pipeline_trail.rs", "&h[..32]", "trail file name: 32 hex characters of a SHA-256"),
        ("app/pipeline_trail.rs", "ev.drain(..ev.len() - MAX_PER_ITEM)", "caps a trail's events per item, each kept whole"),
        ("app/pipeline_trail.rs", "ev.drain(..n.min(ev.len()))", "drops a trail's oldest events for its size cap, each kept whole"),
        // The local-server preflight reads an HTTP status line from loopback; nothing shown.
        ("runner.rs", "head.extend_from_slice(&buf[..n])", "local preflight: raw response bytes, never shown"),
        ("runner.rs", "r.get(2..5)", "local preflight: the 3-digit HTTP status code"),
        // The eval's Bash splitter cuts a Vec<char> (no char boundary to split); nothing shown.
        ("local_eval.rs", "(c[from..end.unwrap_or(c.len())]", "eval shell_split: a char-slice cut, only matched against"),
        // The streaming scrubbers: they hold back the tail and redact before sending.
        ("events.rs", "e.held[..e.ctx]", "TurnScrub: the context part of its own held text"),
        ("events.rs", "buf[from..cut]", "TurnScrub: sends redacted text before the held tail"),
        ("events.rs", "e.held = buf[cut..]", "TurnScrub: keeps the tail of text it redacted"),
        // Search snippets: search_lines redacts each text before snippet() cuts it.
        ("events.rs", "text.chars().take(120)", "snippet: its text is redacted in search_lines first"),
        ("events.rs", "lower[..at]", "snippet: counts chars before the match (redacted text)"),
        ("events.rs", "chars[start..end]", "snippet: the window around the match (redacted text)"),
        // Hashes, ids, random tokens and codes: no free text in them.
        ("api/v1_routes.rs", "sha256_hex", "hex prefix of a SHA-256 (event and draft ids)"),
        ("api/v1_routes.rs", "l.truncate(*max)", "cap_embedded: a list of entries cut to its count, not text"),
        ("events.rs", "sha256_hex(first.trim_end()).chars().take(8)", "hex prefix of a SHA-256 (transcript epoch)"),
        ("app/v1_intents_app.rs", "&original[..12]", "hex prefixes of payload hashes in an audit line"),
        ("app.rs", "&original[..12]", "hex prefixes of payload hashes in an audit line"),
        ("queue.rs", "format!(\"{:x}\", h)[..16]", "hex prefix of the audit chain hash"),
        ("app/pipeline_takes.rs", "decision_key(ws, pid, item, stage))[..32]", "hex prefix of a hash: a takes folder name"),
        ("api/clients.rs", "CROCKFORD[r.random_range(0..32)]", "a random id's alphabet index, not a cut"),
        ("app.rs", "CHARS[rng.random_range(0..CHARS.len())]", "a random token's alphabet index, not a cut"),
        ("main.rs", "CHARS[rng.random_range(0..CHARS.len())]", "a random token's alphabet index, not a cut"),
        ("phone.rs", "&chars[..5], &chars[5..]", "the 10-char fingerprint of a key, split for display"),
        ("native_allow.rs", "typed.chars().chain(std::iter::repeat('_')).take(FP_LEN)", "the typed fingerprint code, padded to its length"),
        // Slugs: queue::slug redacts first, and keeps only lowercase ASCII.
        ("app.rs", "crate::queue::slug(&summary).chars().take(30)", "a slug of redacted text (queue::slug redacts)"),
        ("inbox.rs", "s.chars().take(40)", "a slug of redacted text (queue::slug redacts)"),
        // Parsing: slices between delimiters found in the same text, or fixed formats.
        ("claude_projects.rs", "&rest[i..]", "parsing: from a tag found with find"),
        ("claude_projects.rs", "&after[..open_end]", "parsing: a tag's header"),
        ("claude_projects.rs", "&after[open_end + 1..]", "parsing: after a tag's header"),
        ("claude_projects.rs", "body[..close]", "parsing: a tag's whole body"),
        ("claude_projects.rs", "&body[close + 10..]", "parsing: after a closing tag"),
        ("claude_projects.rs", "&t[i + 6..]", "parsing: an attribute value"),
        ("claude_projects.rs", "t[a + 6..b]", "parsing: an attribute value"),
        ("claude_projects.rs", "&rest[..i]", "parsing: the text before a tag"),
        ("claude_projects.rs", "rest[i..].find(&close)", "parsing: looking for a closing tag"),
        ("claude_projects.rs", "&rest[i + j + close.len()..]", "parsing: after a closing tag"),
        ("claude_projects.rs", "&line[i + 7..]", "parsing: a JSON field's value"),
        ("claude_projects.rs", "&rest[..end]", "parsing: a whole JSON string value"),
        ("claude_projects.rs", "&line[i + 8..]", "parsing: a JSON field's value"),
        ("claude_projects.rs", "rest[..end].to_string()", "parsing: a whole JSON string value"),
        ("api/v1.rs", "&b[i + 1..i + 3]", "URL decoding: the two hex digits of %XX"),
        ("api/vectors.rs", "&hex[i..i + 2]", "hex decoding of the test vectors"),
        ("app/clients_app.rs", "body.split_at(19)", "the fixed-width timestamp of an audit line"),
        ("business.rs", "s.get(..10)", "the YYYY-MM-DD of a stored date"),
        ("events.rs", "buf[at..].iter()", "finding line ends in a byte buffer"),
        ("main.rs", "&buf[..n]", "the bytes read from a health-check response"),
        ("pipeline_decide.rs", "h.update(&buf[..k])", "output bytes fed to SHA-256, never shown"),
        ("main.rs", "px[i..i + 4]", "one RGBA pixel of the tray icon"),
        ("phone.rs", "parts.get(4..)", "parsing: the pipe-separated fields of a pairing line"),
        // Lists, not text.
        ("api/auth.rs", "v.drain(..extra)", "a Vec of request times"),
        ("api/v1_routes.rs", "hits.truncate(limit)", "a Vec of search hits"),
        ("api/v1_media.rs", "bytes.truncate(now.saturating_sub(a)", "a media file's range of raw bytes cut at the file's end now, not text"),
        ("app.rs", "hits.truncate(limit)", "a Vec of search hits"),
        ("app.rs", "decided.truncate(40)", "a Vec of decided queue items"),
        ("app.rs", ".drain(..over)", "a capped Vec (audit lines, alerts, keys, sent pushes, revisions)"),
        ("app/setreq_app.rs", "st.audit.drain(..over)", "a capped Vec of audit lines"),
        ("app/xws_app.rs", "st.audit.drain(..over)", "a capped Vec of audit lines"),
        ("app/digest_app.rs", "&n.held[start..]", "a Vec of held notifications (summary_line redacted each)"),
        ("claude_projects.rs", "events.drain(..skip)", "a Vec of transcript events"),
        ("events.rs", "lines[start..]", "a Vec of transcript lines"),
        ("store.rs", "recent_workspaces.truncate(12)", "a Vec of workspace paths"),
        ("store.rs", "self.efficiency.drain(", "a capped Vec of efficiency records"),
        // Prose in prompt constants that happens to contain "[...]".
        ("app.rs", "([now: ...])", "prompt prose, not code"),
        ("app.rs", "[Scheduled run ...]", "prompt prose, not code"),
        ("api/v1_preview.rs", "match keys[..]", "matches the list of frame-key headers (exactly one), not text"),
        ("preview/mac_ssh.rs", "self.buf.drain(..", "Splitter: drains a binary JPEG byte buffer, never text"),
        ("preview/mac_ssh.rs", "self.buf[2..].windows(2)", "Splitter: searches a binary JPEG byte buffer, never text"),
        ("preview/mac_ssh.rs", "sp.push(&buf[..n])", "the bytes ssh just sent, read into a binary buffer, never text"),
    ];

    /// The non-test .rs files under `dir`.
    fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().filter_map(Result::ok) {
            let p = e.path();
            let name = p.file_name().unwrap().to_string_lossy().to_string();
            if p.is_dir() {
                rs_files(&p, out);
            } else if name.ends_with(".rs") && name != "tests.rs" && !name.ends_with("_tests.rs") {
                out.push(p);
            }
        }
    }

    /// The code lines of `text` outside `#[cfg(test)]` items and `//` comment lines, with
    /// method-chain continuations (a line starting with `.`) joined to the line before.
    /// (line number, text) for each.
    fn code_lines(text: &str) -> Vec<(usize, String)> {
        let lines: Vec<&str> = text.lines().collect();
        let mut out: Vec<(usize, String)> = vec![];
        let mut i = 0;
        while i < lines.len() {
            let l = lines[i];
            let t = l.trim();
            if t == "#[cfg(test)]" {
                let indent = &l[..l.len() - l.trim_start().len()];
                let close = format!("{indent}}}");
                i += 1;
                if lines.get(i).is_some_and(|n| n.trim_end().ends_with(';')) {
                    i += 1;
                    continue;
                }
                while i < lines.len() && lines[i].trim_end() != close {
                    i += 1;
                }
                i += 1;
                continue;
            }
            if t.starts_with("//") {
                i += 1;
                continue;
            }
            match out.last_mut() {
                Some((_, prev)) if t.starts_with('.') => prev.push_str(t),
                _ => out.push((i + 1, l.to_string())),
            }
            i += 1;
        }
        out
    }

    /// Whether `l` cuts something: a range index or `.get` with a range, `.truncate`,
    /// `.drain`, `split_at`/`split_off`, a char `take`, `char_indices().nth`.
    fn is_cut(l: &str) -> bool {
        let range_in = |open: &str, close: char| {
            l.match_indices(open).any(|(at, _)| l[at + open.len()..].split(close).next().is_some_and(|inner| inner.contains("..")))
        };
        range_in("[", ']')
            || range_in(".get(", ')')
            || [".truncate(", ".drain(", ".split_at(", ".split_off(", "char_indices().nth(", "floor_char_boundary("].iter().any(|p| l.contains(p))
            || (l.contains(".chars()") && l.contains(".take("))
    }

    /// (file, line number, line) of every cut in the non-test code under `src`.
    fn cuts(src: &Path) -> Vec<(String, usize, String)> {
        let mut files = vec![];
        rs_files(src, &mut files);
        let mut out = vec![];
        for f in files {
            let rel = f.strip_prefix(src).unwrap().to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&f).unwrap();
            for (n, l) in code_lines(&text) {
                if is_cut(&l) {
                    out.push((rel.clone(), n, l.trim().to_string()));
                }
            }
        }
        out
    }

    #[test]
    fn every_cut_in_src_is_redact_clip_or_allowlisted() {
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let found = cuts(&src);
        assert!(found.len() > 20, "the scan found almost nothing: {found:?}");
        let unlisted: Vec<String> = found.iter()
            .filter(|(f, _, l)| !ALLOWED.iter().any(|(af, sub, _)| af == f && l.contains(sub)))
            .map(|(f, n, l)| format!("src/{f}:{n}: {l}"))
            .collect();
        assert!(unlisted.is_empty(), "free text cut without vault::redact_clip (use it, or allowlist the line with a reason):\n{}", unlisted.join("\n"));
        for (f, sub, why) in ALLOWED {
            assert!(why.len() > 10, "{f} {sub}: say why the cut is safe");
            assert!(found.iter().any(|(ff, _, l)| ff == f && l.contains(sub)), "stale allowlist entry: {f} {sub}");
        }
    }

    /// The scan's own checks: it sees each kind of cut, joins chains split over lines,
    /// and skips test code.
    #[test]
    fn the_scan_sees_each_kind_of_cut() {
        for l in ["let t: String = s.chars().take(10).collect();", "s.truncate(5);", "&s[..n]", "&s[n..]", "&s[a..b]", "s.get(..4)", "s.split_at(3)", "s.drain(..2)"] {
            assert!(is_cut(l), "{l}");
        }
        for l in ["let v = a[i];", "xs.iter().take(3)", "for i in 0..n {", "format!(\"[{a}]\")"] {
            assert!(!is_cut(l), "{l}");
        }
        let text = "fn a() {\n    let t: String = s\n        .chars()\n        .take(10)\n        .collect();\n}\n#[cfg(test)]\nmod tests {\n    fn b() { s.truncate(1); }\n}\n#[cfg(test)]\nmod more_tests;\n// s.truncate(2) in a comment\nfn c() {}\n";
        let lines = code_lines(text);
        let hits: Vec<&(usize, String)> = lines.iter().filter(|(_, l)| is_cut(l)).collect();
        assert_eq!(hits.len(), 1, "{lines:?}");
        assert_eq!(hits[0].0, 2);
        assert!(lines.iter().any(|(_, l)| l == "fn c() {}"), "code after the test module is scanned: {lines:?}");
    }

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

    /// Each cut and shape, at and around the limit, on multi-byte text; and the secret is
    /// redacted before every cut, so no 6 bytes of it are left at any cut point.
    #[test]
    fn redact_clip_cuts_after_redacting_at_every_point() {
        let _g = super::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(redact_clip("héllo", Shape::AsIs, Cut::Chars(2)), ("hé".to_string(), 3));
        assert_eq!(redact_clip("héllo", Shape::AsIs, Cut::Chars(5)), ("héllo".to_string(), 0));
        assert_eq!(redact_clip("héllo", Shape::AsIs, Cut::Bytes(2)), ("h".to_string(), 5));
        assert_eq!(redact_clip("héllo", Shape::AsIs, Cut::LastChars(4)), ("éllo".to_string(), 1));
        assert_eq!(redact_clip("héllo", Shape::AsIs, Cut::LastBytes(5)), ("éllo".to_string(), 1));
        assert_eq!(redact_clip("héllo", Shape::AsIs, Cut::LastBytes(4)), ("llo".to_string(), 3));
        assert_eq!(redact_clip("héllo", Shape::AsIs, Cut::LastBytes(9)), ("héllo".to_string(), 0));
        assert_eq!(redact_clip("\n  \n  first  line \nsecond", Shape::FirstLine, Cut::Chars(99)).0, "first  line");
        assert_eq!(redact_clip(" a \n\t b  ", Shape::OneLine, Cut::Chars(99)).0, "a b");
        assert_eq!(redact_line("abcdef", Shape::AsIs, 4), "abc…");
        assert_eq!(redact_line("abcd", Shape::AsIs, 4), "abcd");
        let secret = "cutscan_Q7wE4rT9yU2i";
        super::tests::add_secret("CUT_SCAN", secret);
        // A two-line secret: picking the first line before redacting would leave half.
        let two = "cutscan_line1_Zx8Kq\ncutscan_line2_Vb5Np";
        super::tests::add_secret("CUT_SCAN_TWO", two);
        let leaks = |t: &str| super::tests::leak(t, secret).or(super::tests::leak(t, "cutscan_line1_Zx8Kq")).or(super::tests::leak(t, "cutscan_line2_Vb5Np"));
        for pad in 0..30 {
            let s = format!("{}{secret} {two} tail", "é".repeat(pad));
            for n in 0..s.len() + 2 {
                for cut in [Cut::Chars(n), Cut::Bytes(n), Cut::LastChars(n), Cut::LastBytes(n)] {
                    for shape in [Shape::AsIs, Shape::OneLine, Shape::FirstLine] {
                        let (t, _) = redact_clip(&s, shape, cut);
                        assert_eq!(leaks(&t), None, "{shape:?} {cut:?} pad {pad}: {t}");
                    }
                }
            }
        }
    }
}

/// The app's provider keys (`AppKey`) are written only by the startup migration and the
/// window's settings path (wry IPC, `WindowSeal`): never from HTTP, the shared token, MCP or a
/// phone. A source scan holds every write and every caller of those two to an allowlist.
#[cfg(test)]
mod app_key_scan_tests {
    use crate::test_scan::{production, sources};

    /// (call, file under src/, the fn it may be called in).
    const ALLOWED: &[(&str, &str, &str)] = &[
        ("set_key", "app.rs", "load_app_keys"),
        ("clear_key", "app.rs", "update_app_keys"),
        ("set_key", "app.rs", "update_app_keys"),
        ("load_app_keys", "app.rs", "new"),
        ("update_app_keys", "main.rs", "user_op"),
    ];

    /// Where `word` starts in `l` as a whole word.
    fn word_at(l: &str, word: &str) -> Vec<usize> {
        let ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        l.match_indices(word).map(|(at, _)| at)
            .filter(|&at| (at == 0 || !ident(l.as_bytes()[at - 1])) && l.as_bytes().get(at + word.len()).is_none_or(|&b| !ident(b)))
            .collect()
    }

    /// The name of the fn `l` declares, if it declares one.
    fn declares(l: &str) -> Option<String> {
        let at = *word_at(l, "fn").first()?;
        Some(l[at + 2..].trim_start().split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap_or("").to_string())
    }

    /// `src` with the insides of its comments, string literals (raw too) and char literals
    /// blanked out, newlines kept: a `fn` or a call written inside one isn't code
    /// [review-mp-1a LOW: a `" fn update_app_keys"` string hid the call below it].
    fn code_only(src: &str) -> String {
        let c: Vec<char> = src.chars().collect();
        let ident = |i: usize| i < c.len() && (c[i].is_alphanumeric() || c[i] == '_');
        let mut out = String::with_capacity(src.len());
        let blank = |out: &mut String, ch: char| out.push(if ch == '\n' { '\n' } else { ' ' });
        // A raw string opening at `i` (r"…", r#"…"#, br"…"): where its text starts, and its #s.
        let raw_open = |i: usize| {
            let at = match (c[i], c.get(i + 1)) {
                ('r', _) => i + 1,
                ('b', Some('r')) => i + 2,
                _ => return None,
            };
            let hashes = c[at..].iter().take_while(|&&h| h == '#').count();
            (c.get(at + hashes) == Some(&'"')).then_some((at + hashes + 1, hashes))
        };
        let mut i = 0;
        while i < c.len() {
            let prev_ident = i > 0 && ident(i - 1);
            if c[i] == '/' && c.get(i + 1) == Some(&'/') {
                while i < c.len() && c[i] != '\n' {
                    blank(&mut out, c[i]);
                    i += 1;
                }
            } else if c[i] == '/' && c.get(i + 1) == Some(&'*') {
                // Block comments nest.
                let mut depth = 0;
                while i < c.len() {
                    let two = (c[i], c.get(i + 1).copied());
                    if two == ('/', Some('*')) || two == ('*', Some('/')) {
                        depth += if two.0 == '/' { 1 } else { -1 };
                        out.push_str("  ");
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        blank(&mut out, c[i]);
                        i += 1;
                    }
                }
            } else if let Some((start, hashes)) = raw_open(i).filter(|_| !prev_ident) {
                let close: Vec<char> = std::iter::once('"').chain(std::iter::repeat_n('#', hashes)).collect();
                out.extend(&c[i..start]);
                i = start;
                while i < c.len() && !c[i..].starts_with(&close) {
                    blank(&mut out, c[i]);
                    i += 1;
                }
                out.extend(&c[i..(i + close.len()).min(c.len())]);
                i += close.len();
            } else if c[i] == '"' {
                out.push('"');
                i += 1;
                while i < c.len() && c[i] != '"' {
                    if c[i] == '\\' {
                        blank(&mut out, c[i]);
                        i += 1;
                    }
                    if i < c.len() {
                        blank(&mut out, c[i]);
                        i += 1;
                    }
                }
                out.push('"');
                i += 1;
            } else if c[i] == '\'' && !prev_ident && (c.get(i + 1) == Some(&'\\') || c.get(i + 2) == Some(&'\'')) {
                // A char literal ('x', '\n', '\u{..}'); a lifetime ('a) has no closing quote.
                out.push('\'');
                i += 1;
                while i < c.len() && c[i] != '\'' {
                    if c[i] == '\\' {
                        blank(&mut out, c[i]);
                        i += 1;
                    }
                    if i < c.len() {
                        blank(&mut out, c[i]);
                        i += 1;
                    }
                }
                out.push('\'');
                i += 1;
            } else {
                out.push(c[i]);
                i += 1;
            }
        }
        out
    }

    /// (name, enclosing fn, line) of every use of the fns `calls` (other than their
    /// definitions) in the code of one file.
    fn calls_in(code: &str, calls: &[&str]) -> Vec<(String, String, usize)> {
        let mut out = vec![];
        let mut in_fn = String::new();
        for (n, l) in code_only(code).lines().enumerate() {
            let declared = declares(l);
            if let Some(f) = &declared {
                in_fn = f.clone();
            }
            for c in calls.iter().filter(|c| !word_at(l, c).is_empty() && declared.as_deref() != Some(**c)) {
                out.push((c.to_string(), in_fn.clone(), n + 1));
            }
        }
        out
    }

    /// (name, file, enclosing fn, line) of every use of the fns `calls` (other than their
    /// definitions) in the production code under src/ (test modules and `*tests.rs` files
    /// left out).
    fn calls(calls: &[&str]) -> Vec<(String, String, String, usize)> {
        sources().into_iter().filter(|(n, _)| !n.ends_with("tests.rs"))
            .flat_map(|(name, src)| calls_in(&production(&name, &src), calls).into_iter().map(move |(c, f, n)| (c, name.clone(), f, n)))
            .collect()
    }

    /// The scan isn't fooled by a `fn` written in a string or a comment, and still sees code
    /// after strings, char literals, lifetimes and comments.
    #[test]
    fn the_scan_ignores_fn_in_strings_and_comments() {
        let names = ["set_key", "update_app_keys"];
        let disguised = [
            "fn wrapper() {\n    let s = \" fn update_app_keys\";\n    app.vault.set_key(AppKey::ApiKey, \"x\");\n}\n",
            "fn wrapper() {\n    let s = r#\" \" fn update_app_keys \" \"#;\n    app.vault.set_key(k, v);\n}\n",
            "fn wrapper() {\n    /* fn update_app_keys\n       /* nested */ fn update_app_keys */\n    app.vault.set_key(k, v);\n}\n",
            "fn wrapper() {\n    let q = '\"'; let e = \"\\\" fn update_app_keys\";\n    app.vault.set_key(k, v);\n}\n",
            "fn wrapper<'a>(x: &'a str) {\n    // fn update_app_keys\n    app.vault.set_key(k, v);\n}\n",
        ];
        for src in disguised {
            let line = src.lines().position(|l| l.contains(".set_key(")).unwrap() + 1;
            assert_eq!(calls_in(src, &names), [("set_key".to_string(), "wrapper".to_string(), line)], "{src}");
        }
        // Text in a string is not a call; the real call after it is.
        assert_eq!(calls_in("fn a() {\n    log(\"set_key failed\"); x.set_key(k, v);\n}\n", &names).len(), 1);
        assert!(calls_in("fn a() {\n    log(\"set_key\");\n}\n", &names).is_empty());
    }

    #[test]
    fn app_keys_are_written_only_by_the_migration_and_the_window() {
        let found = calls(&["set_key", "clear_key", "load_app_keys", "update_app_keys"]);
        let unlisted: Vec<String> = found.iter()
            .filter(|(c, f, func, _)| !ALLOWED.iter().any(|(ac, af, afn)| ac == c && af == f && afn == func))
            .map(|(c, f, func, n)| format!("src/{f}:{n} in fn {func}: {c}"))
            .collect();
        assert!(unlisted.is_empty(), "an app key is written, or its writer called, outside the migration and the window's IPC path:\n{}", unlisted.join("\n"));
        for (c, f, func) in ALLOWED {
            assert!(found.iter().any(|(fc, ff, ffn, _)| fc == c && ff == f && ffn == func), "stale allowlist entry: {c} in {f} fn {func}");
        }
        // The window path takes the seal (only main.rs's window module can build one).
        assert!(include_str!("app.rs").contains("pub fn update_app_keys(&self, _seal: &crate::WindowSeal,"), "update_app_keys must take a WindowSeal");
    }
}
