//! The window's Brain view: two read-only reads for the page (IPC ops `brain_list`,
//! `brain_note`) and three actions (pin, commit-to-git, open in Obsidian), all window IPC only:
//! agents hold the HTTP token and notes can be orchestrator-only, so no HTTP route serves
//! them. The reads take a scope name (`ws` = the window's current workspace, `central`),
//! never a path; every note path goes through `brain::guard` inside `Brain`, and a read never
//! creates anything. Opening Obsidian happens
//! only from the user's click (IPC op `brain_open`); tests use a stub that records the URI.

use super::App;
use crate::brain::{Brain, Note, Scope};
use serde_json::{json, Value};
use std::path::PathBuf;

/// Opens one `obsidian://` URI. Real: `rundll32 url.dll,FileProtocolHandler <uri>` with no console
/// window. Under `cfg(test)` a stub that records the URI.
pub(super) type UriOpener = fn(&str) -> Result<(), String>;

pub(super) fn obsidian_opener() -> UriOpener {
    #[cfg(not(test))]
    {
        rundll
    }
    #[cfg(test)]
    {
        record
    }
}

#[cfg(not(test))]
fn rundll(uri: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    if !uri.starts_with("obsidian://open?path=") || uri.chars().any(|c| c.is_control() || c == '"' || c == ' ') {
        return Err("not an Obsidian link".into());
    }
    let root = std::env::var_os("SystemRoot").ok_or("SystemRoot isn't set")?;
    std::process::Command::new(PathBuf::from(root).join("System32").join("rundll32.exe"))
        .args(["url.dll,FileProtocolHandler", uri])
        .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .spawn().map(|_| ()).map_err(|e| format!("couldn't open Obsidian: {e}"))
}

#[cfg(test)]
thread_local! {
    /// The URIs the test opener was given, in order.
    pub(super) static OPENED: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(vec![]) };
}

#[cfg(test)]
fn record(uri: &str) -> Result<(), String> {
    OPENED.with(|o| o.borrow_mut().push(uri.to_string()));
    Ok(())
}

/// Whether an `obsidian` URL handler is registered (read-only registry check; hidden window).
/// Run only when the user clicks "Open in Obsidian". Always true under `cfg(test)`.
fn obsidian_installed() -> bool {
    #[cfg(not(test))]
    {
        use std::os::windows::process::CommandExt;
        static FOUND: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *FOUND.get_or_init(|| {
            let Some(root) = std::env::var_os("SystemRoot") else { return false };
            let reg = PathBuf::from(root).join("System32").join("reg.exe");
            ["HKCU", "HKCR"].iter().any(|hive| {
                let key = if *hive == "HKCU" { r"HKCU\Software\Classes\obsidian" } else { r"HKCR\obsidian" };
                std::process::Command::new(&reg).args(["query", key])
                    .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
                    .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
                    .status().map(|s| s.success()).unwrap_or(false)
            })
        })
    }
    #[cfg(test)]
    {
        true
    }
}

fn note_meta(rel: &str, n: &Note) -> Value {
    json!({"rel": rel, "title": n.title, "kind": n.kind.name(), "tags": n.tags, "pinned": n.pinned, "updated": n.updated, "visibility": n.visibility.name()})
}

impl App {
    fn brain_scope(&self, scope: &str) -> Result<Scope, String> {
        match scope {
            "ws" => {
                let ws = self.workspace();
                if ws.is_empty() {
                    return Err("no workspace is open".into());
                }
                Ok(Scope::Workspace(PathBuf::from(ws)))
            }
            "central" => Ok(Scope::Central(self.paths.data_dir.clone())),
            _ => Err(format!("unknown Brain scope {scope:?}")),
        }
    }

    /// IPC `brain_list` (scope `ws` or `central`): every note's metadata (pinned first, with its
    /// visibility) and whether the workspace's notes are committed to git. Creates nothing.
    pub fn brain_list_json(&self, _w: &crate::WindowSeal, scope: &str) -> Result<Value, String> {
        let sc = self.brain_scope(scope)?;
        let mut notes = Brain::open_read(&sc)?.map(|b| b.list()).unwrap_or_default();
        notes.sort_by(|a, b| b.1.pinned.cmp(&a.1.pinned).then_with(|| a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase())));
        let ws = self.workspace(); // its own lock: never call it while holding the store's
        let commit = scope == "ws" && self.store.lock().unwrap().notes(&ws).is_some_and(|n| n.brain_commit);
        Ok(json!({"scope": scope, "notes": notes.iter().map(|(r, n)| note_meta(r, n)).collect::<Vec<_>>(),
            "commit": commit}))
    }

    /// IPC `brain_note` (scope, rel): one note, body included. `rel` must be a `.md` path inside
    /// the Brain (`brain::guard` refuses anything else). Creates nothing.
    pub fn brain_note_json(&self, _w: &crate::WindowSeal, scope: &str, rel: &str) -> Result<Value, String> {
        let sc = self.brain_scope(scope)?;
        if !rel.to_ascii_lowercase().ends_with(".md") {
            return Err(format!("{rel:?} is not a note path"));
        }
        let n = Brain::open_read(&sc)?.ok_or_else(|| format!("no note {rel:?}"))?.read(rel)?;
        let mut v = note_meta(rel, &n);
        v["body"] = json!(n.body);
        v["confidence"] = json!(format!("{:?}", n.confidence).to_lowercase());
        v["source"] = json!(n.source);
        Ok(v)
    }

    /// Window: Pin / Unpin one note.
    pub fn brain_pin_user(&self, _w: &crate::WindowSeal, scope: &str, rel: &str, pinned: bool) -> Result<(), String> {
        let sc = self.brain_scope(scope)?;
        Brain::open(&sc)?.set_pinned(rel, pinned)?;
        self.touch();
        Ok(())
    }

    /// Window: commit this workspace's Brain to git, on or off.
    pub fn brain_set_commit(&self, _w: &crate::WindowSeal, on: bool) -> Result<(), String> {
        let ws = self.workspace();
        if ws.is_empty() {
            return Err("no workspace is open".into());
        }
        crate::brain::set_commit(std::path::Path::new(&ws), on)?;
        let mut st = self.store.lock().unwrap();
        st.notes_mut(&ws).brain_commit = on;
        st.save();
        drop(st);
        self.touch();
        Ok(())
    }

    /// Window: open the vault, or one note, in Obsidian (the user's click only).
    pub fn brain_open_obsidian(&self, _w: &crate::WindowSeal, scope: &str, rel: Option<&str>) -> Result<(), String> {
        let sc = self.brain_scope(scope)?;
        if !obsidian_installed() {
            return Err("Obsidian doesn't seem to be installed".into());
        }
        let b = Brain::open(&sc)?; // the user's click: makes the folder if it's missing, refuses links
        let uri = crate::brain::obsidian_uri(b.root(), rel)?;
        obsidian_opener()(&uri)
    }
}

#[cfg(test)]
#[path = "brain_app_tests.rs"]
mod tests;
