//! Workspace identity (docs/plan-shared-workspaces-v2.md §2.5, W1): a random, stable
//! `WorkspaceId` per workspace and one canonical path compare.
//!
//! - The id lives in the workspace's `ProjectNotes.id`. It is made lazily (the first time the
//!   workspace's notes are written) and is never derived from the path, so it says nothing
//!   about the folder layout and stays the same across restarts and when the notes move to a
//!   new path.
//! - Two paths name the same workspace when their lexical forms (`\\?\` dropped, `/` as `\`,
//!   no trailing separators, ASCII lowercase) are equal, or, for a path with an 8.3 short
//!   name, their final paths by handle are. `store::same_path` is a wrapper over `same`.
//! - `App::ws_by_id` / `App::ws` (in app.rs) are the registry: id ↔ path, `None` for anything
//!   unknown. They have no production caller until B0 sweeps the old `ws_of` lookups onto
//!   them, so they and `Workspace` are `#[cfg(test)]` until then (no dead code, no `#[allow]`);
//!   B0 drops those `cfg(test)` lines (the compiler points at each one).

use serde::{Deserialize, Serialize};
#[cfg(test)] // B0 removes this cfg(test)
use std::path::Path;
use std::path::PathBuf;

/// Crockford base-32 digits (no I, L, O, U).
const CROCKFORD: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// A workspace's stable id: `w_` and 26 Crockford base-32 digits of a random 128-bit value.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WorkspaceId(String);

impl WorkspaceId {
    /// A new random id (128 bits from the OS-seeded thread RNG).
    pub fn new() -> Self {
        let n: u128 = rand::random();
        // 26 digits x 5 bits = 130: the first digit holds the top 3 bits.
        let digits: String = (0..26).rev().map(|i| CROCKFORD[((n >> (5 * i)) & 31) as usize] as char).collect();
        WorkspaceId(format!("w_{digits}"))
    }
}

/// A resolved workspace: its id and its folder. The path is crate-only: nothing outside the
/// app (a guest, the wire) ever sees it; they get the id.
#[cfg(test)] // B0 removes this cfg(test)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub id: WorkspaceId,
    path: PathBuf,
}

#[cfg(test)] // B0 removes this cfg(test)
impl Workspace {
    /// `path` as the registry resolved it (`resolve`).
    pub(crate) fn new(id: WorkspaceId, path: &str) -> Self {
        Workspace { id, path: resolve(path) }
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

/// The lexical form of a path: `\\?\` (and `\\?\UNC\` → `\\`) dropped, `/` as `\`, trailing
/// separators dropped, ASCII lowercase.
fn lexical(p: &str) -> String {
    let p = p.replace('/', "\\");
    let p = if let Some(rest) = p.strip_prefix("\\\\?\\UNC\\") {
        format!("\\\\{rest}")
    } else if let Some(rest) = p.strip_prefix("\\\\?\\") {
        rest.to_string()
    } else {
        p
    };
    p.trim_end_matches('\\').to_ascii_lowercase()
}

/// The folder's final path by handle (`std::fs::canonicalize`) without the `\\?\` prefix
/// when it exists; else the path as given.
pub(crate) fn resolve(p: &str) -> PathBuf {
    if p.is_empty() {
        return PathBuf::new();
    }
    match std::fs::canonicalize(p) {
        Ok(c) => {
            let s = c.to_string_lossy();
            PathBuf::from(if let Some(rest) = s.strip_prefix("\\\\?\\UNC\\") {
                format!("\\\\{rest}")
            } else if let Some(rest) = s.strip_prefix("\\\\?\\") {
                rest.to_string()
            } else {
                s.into_owned()
            })
        }
        Err(_) => PathBuf::from(p),
    }
}

/// The canonical form two paths are compared by: the lexical form of `resolve`.
fn canonical(p: &str) -> String {
    lexical(&resolve(p).to_string_lossy())
}

/// Do `a` and `b` name the same folder? Lexically equal paths are. Else, only when one of
/// them can hold an 8.3 short name (a `~`), the canonical forms decide. The disk is touched
/// only then: a canonical compare costs ~70 µs and `same_path` runs in loops under the store
/// lock. Junction and symlink aliases aren't matched here; the registry (`resolve`) and the
/// policy hook's path rule resolve them where it matters.
pub fn same(a: &str, b: &str) -> bool {
    lexical(a) == lexical(b) || ((a.contains('~') || b.contains('~')) && !a.is_empty() && !b.is_empty() && canonical(a) == canonical(b))
}

/// The event-scope index (plan §4 A4, W3): conversation key (thread name or orchestrator key)
/// → its workspace's id. `Store::save` rebuilds it from the saved state, so the Hub stamps an
/// event without taking the store lock (`emit` runs under it in places). A key the index
/// doesn't hold (made since the last save, or gone) gets no stamp: the event is unstamped and
/// never reaches a workspace subscriber (fail closed, I6).
#[cfg(test)] // V2 removes this cfg(test)
#[derive(Default)]
pub struct Scopes(std::sync::RwLock<std::collections::HashMap<String, WorkspaceId>>);

#[cfg(test)] // V2 removes this cfg(test)
impl Scopes {
    /// The id of `key`'s workspace, None when the index doesn't hold it.
    pub fn get(&self, key: &str) -> Option<WorkspaceId> {
        self.0.read().ok()?.get(key).cloned()
    }

    /// Replace the index: each project with an id is keyed by its orchestrator key; each
    /// orchestrator and thread by its own key, through its workspace folder. A folder no
    /// project with an id names gets no entry.
    pub fn rebuild<'a>(&self, projects: impl Iterator<Item = (&'a str, Option<&'a WorkspaceId>)>, convs: impl Iterator<Item = (&'a str, &'a str)>) {
        let ids: Vec<(&str, String, &WorkspaceId)> = projects.filter_map(|(p, id)| Some((p, lexical(p), id?))).collect();
        let mut m = std::collections::HashMap::new();
        for (p, _, id) in &ids {
            m.insert(crate::app::orch_key(p), (*id).clone());
        }
        for (key, ws) in convs {
            let l = lexical(ws);
            let hit = ids.iter().find(|(_, pl, _)| *pl == l).or_else(|| ids.iter().find(|(p, ..)| ws.contains('~') && same(p, ws)));
            match hit {
                Some((.., id)) => {
                    m.insert(key.to_string(), (*id).clone());
                }
                // A key whose folder has no id is never stamped, even when a project's
                // orchestrator key above happens to be the same string.
                None => {
                    m.remove(key);
                }
            }
        }
        if let Ok(mut w) = self.0.write() {
            *w = m;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// review-sw2-a4 LOW-2: a key whose own folder has no id is never stamped, even when the
    /// same string was entered for a project's orchestrator key (an orchestrator row whose
    /// folder differs from the project's). Mutation: drop the removal of such keys.
    #[test]
    fn scopes_key_whose_folder_has_no_id_is_unstamped() {
        let id: WorkspaceId = serde_json::from_value(json!("w_0AAAAAAAAAAAAAAAAAAAAAAAAA")).unwrap();
        let ka = crate::app::orch_key(r"C:\scope-a");
        let s = Scopes::default();
        s.rebuild([(r"C:\scope-a", Some(&id)), (r"C:\scope-none", None)].into_iter(), [("ta", r"C:\scope-a"), (ka.as_str(), r"C:\scope-none"), ("tn", r"C:\scope-none")].into_iter());
        assert_eq!(s.get(&ka), None, "an orchestrator key whose folder has no id kept the project's stamp");
        assert_eq!(s.get("tn"), None);
        assert_eq!(s.get("ta"), Some(id.clone()));
        // Without a conflicting row, the project's own orchestrator key is stamped.
        s.rebuild([(r"C:\scope-a", Some(&id))].into_iter(), std::iter::empty());
        assert_eq!(s.get(&ka), Some(id));
    }
    use crate::app::App;
    use crate::store::Store;
    use serde_json::json;
    use std::collections::HashSet;
    use std::sync::Arc;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orch-a1-{tag}-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// A new `App` on `root/data` (the same dir again = an app restart) with `ws` open.
    fn app_at(root: &Path, ws: &str, fresh: bool) -> Arc<App> {
        let data = root.join("data");
        std::fs::create_dir_all(&data).unwrap();
        if fresh {
            let state = json!({"workspace": ws, "open_workspaces": [ws]});
            std::fs::write(data.join("state.json"), state.to_string()).unwrap();
        }
        App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40))
    }

    #[test]
    fn ids_unique_10k() {
        let ids: HashSet<String> = (0..10_000).map(|_| WorkspaceId::new().0).collect();
        assert_eq!(ids.len(), 10_000);
        for id in ids.iter().take(50) {
            assert_eq!(id.len(), 28, "{id}");
            assert!(id.starts_with("w_"), "{id}");
            assert!(id[2..].bytes().all(|b| CROCKFORD.contains(&b)), "{id}");
            assert!(matches!(id.as_bytes()[2], b'0'..=b'7'), "the first digit holds 3 bits: {id}");
        }
    }

    #[test]
    fn canonical_forms_equal() {
        let root = scratch("canon");
        let dir = root.join("Mixed Case Folder");
        std::fs::create_dir_all(&dir).unwrap();
        let long = dir.to_string_lossy().to_string();
        let forms = [
            long.to_uppercase(),
            long.to_lowercase(),
            format!("{long}\\"),
            format!("{long}/"),
            long.replace('\\', "/"),
            format!("\\\\?\\{long}"),
            format!("\\\\?\\{}\\", long.to_lowercase()),
        ];
        for f in &forms {
            assert!(same(f, &long), "{f} vs {long}");
            assert!(same(&long, f), "{long} vs {f}");
        }
        // The same forms of a folder that doesn't exist compare lexically.
        let gone = format!("{long}-gone");
        assert!(same(&format!("\\\\?\\{}\\", gone.to_uppercase()), &gone));
        assert!(!same(&gone, &long));
        assert!(!same(&format!("{long}\\sub"), &long));
        assert!(!same("", &long));
        // The 8.3 short name, if the volume makes them.
        let short = short_name(&dir);
        if let Some(s) = &short {
            assert!(same(s, &long), "{s} vs {long}");
            assert!(same(&format!("{s}\\"), &long.to_uppercase()));
        }
        assert!(short.is_some() || std::env::var("ORCH_TEST_NO_8DOT3").is_ok(), "no 8.3 short names here: set ORCH_TEST_NO_8DOT3=1 to skip that part knowingly");
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// The 8.3 alias of an existing long-named folder, if the volume makes them.
    fn short_name(p: &Path) -> Option<String> {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
        let mut buf = vec![0u16; 1024];
        let n = unsafe { windows_sys::Win32::Storage::FileSystem::GetShortPathNameW(wide.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 || n >= buf.len() {
            return None;
        }
        let s = String::from_utf16_lossy(&buf[..n]);
        (lexical(&s) != lexical(&p.to_string_lossy()) && s.contains('~')).then_some(s)
    }

    #[test]
    fn id_stable_across_restart_and_rename() {
        let root = scratch("stable");
        let ws = root.join("Proj").to_string_lossy().to_string();
        std::fs::create_dir_all(&ws).unwrap();
        let ck = crate::app::orch_key(&ws);
        let app = app_at(&root, &ws, true);
        let first = app.ws(&ck).expect("the window's orchestrator resolves");
        assert_eq!(app.ws(&ck).unwrap().id, first.id, "asking again gives the same id");
        assert!(same(&first.path().to_string_lossy(), &ws));
        // Another spelling of the same folder is the same workspace.
        app.store.lock().unwrap().notes_mut(&format!("{}\\", ws.to_uppercase())).brief = "b".into();
        assert_eq!(app.store.lock().unwrap().notes(&ws).unwrap().id.as_ref(), Some(&first.id));
        app.store.lock().unwrap().save();
        drop(app);

        // Restart: the id comes back from disk.
        let app = app_at(&root, &ws, false);
        assert_eq!(app.ws(&ck).unwrap().id, first.id, "same id after a restart");
        assert_eq!(app.ws_by_id(&first.id).unwrap().id, first.id);

        // Rename: the folder moves and its notes move with it; the id follows the notes.
        let moved = root.join("Renamed").to_string_lossy().to_string();
        std::fs::rename(&ws, &moved).unwrap();
        {
            let mut st = app.store.lock().unwrap();
            let key = st.projects.keys().find(|k| same(k, &ws)).cloned().unwrap();
            let n = st.projects.remove(&key).unwrap();
            st.projects.insert(moved.clone(), n);
            st.save();
        }
        drop(app);
        let app = app_at(&root, &ws, false);
        let w = app.ws_by_id(&first.id).expect("the id still resolves after the rename");
        assert_eq!(w.id, first.id);
        assert!(same(&w.path().to_string_lossy(), &moved), "{:?} vs {moved}", w.path());
        drop(app);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unknown_id_is_none() {
        let root = scratch("unknown");
        let ws = root.join("Proj").to_string_lossy().to_string();
        std::fs::create_dir_all(&ws).unwrap();
        let app = app_at(&root, &ws, true);
        let known = app.ws(&crate::app::orch_key(&ws)).unwrap();
        assert_eq!(app.ws_by_id(&known.id), Some(known.clone()));
        assert_eq!(app.ws_by_id(&WorkspaceId::new()), None, "an unknown id never falls back to the window's workspace");
        assert_eq!(app.ws_by_id(&WorkspaceId(String::new())), None);
        assert_eq!(app.ws("no-such-thread"), None, "an unknown key never falls back either");
        // Two workspaces claiming one id (a hand-copied state file): ambiguous, so neither.
        {
            let mut st = app.store.lock().unwrap();
            let other = root.join("Other").to_string_lossy().to_string();
            st.notes_mut(&other).id = Some(known.id.clone());
        }
        assert_eq!(app.ws_by_id(&known.id), None, "a duplicated id resolves to nothing");
        drop(app);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn downgrade_ignores_new_fields() {
        let root = scratch("downgrade");
        let path = root.join("state.json");
        // An older file (no id): loads, and the id is made on the first write.
        std::fs::write(&path, json!({"workspace": "C:\\w", "projects": {"C:\\w": {"brief": "b"}}}).to_string()).unwrap();
        let mut st = Store::load(path.clone());
        assert_eq!(st.notes("C:\\w").unwrap().id, None);
        let id = st.notes_mut("C:\\w").id.clone().expect("made lazily");
        st.save();
        let saved: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["projects"]["C:\\w"]["id"], json!(id.0));
        // A newer file (fields this build doesn't know, beside the id): loads, nothing lost.
        let mut v = saved.clone();
        v["projects"]["C:\\w"]["from_a_later_version"] = json!({"x": 1});
        v["from_a_later_version"] = json!(true);
        std::fs::write(&path, v.to_string()).unwrap();
        let st = Store::load(path.clone());
        assert_eq!(st.notes("C:\\w").unwrap().id.as_ref(), Some(&id));
        assert_eq!(st.notes("C:\\w").unwrap().brief, "b");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
