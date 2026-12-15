//! `SessionPolicy` (docs/plan-shared-workspaces-v2.md B1, W6/W7, H3/I16/I20): the one place a
//! turn's containment is decided, for private turns (unchanged), local turns and sessions of a
//! shared workspace (strictest of both wins). The runner builds the CLI's arguments and env
//! from it alone.
//!
//! A shared session (decision A, docs/sw2/b1-probe.md):
//! - `--permission-mode manual` whatever the thread, workspace or local level says, prompts to
//!   the app's `approve` cards; `--setting-sources=` and one app-owned settings file (deny
//!   rules, an `ask` floor, the `PreToolUse` hook with `onFailure: block`); `--strict-mcp-config`;
//! - `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1` (no user, ancestor, project CLAUDE.md or auto-memory
//!   file loaded by the CLI) and `CLAUDE_CODE_DISABLE_AUTO_MEMORY=1`, set last so nothing
//!   from the business secrets can turn them back on; the folder's own root CLAUDE.md and its
//!   in-root import closure (`policy::imports`) go into the appended system prompt instead;
//! - never resumes a session started before the current share epoch.

use super::imports;
use super::pathrule::{self, Scope};
use crate::app::App;
use std::path::{Path, PathBuf};

/// The permission mode of every shared session.
pub const SHARED_MODE: &str = "manual";

/// The env every shared session runs with, set after everything else (documented switches,
/// docs/sw2/b1-probe.md).
pub const SHARED_ENV: [(&str, &str); 3] = [("CLAUDE_CODE_DISABLE_CLAUDE_MDS", "1"), (crate::config::AUTO_MEMORY_OFF_ENV, "1"), (crate::config::CLAUDEAI_MCP_ENV, "false")];

/// How one turn's session is contained.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionPolicy {
    /// The CLI permission mode: always explicit (the runner refuses an empty one).
    pub permission_mode: String,
    /// Load only the app's MCP server (`--strict-mcp-config`).
    pub strict_mcp: bool,
    /// A local turn's app-owned settings dir (docs/local-ai-design.md §5.4); None for others.
    pub local_settings_dir: Option<PathBuf>,
    /// Set for a session of a shared workspace.
    pub shared: Option<SharedSession>,
}

/// What a shared session carries into the runner.
#[derive(Clone, Debug, PartialEq)]
pub struct SharedSession {
    /// The hook's scope: the shared root and the read-deny list.
    pub scope: Scope,
    /// The import closure: files the hook write-denies.
    pub closure: Vec<PathBuf>,
    /// The folder's CLAUDE.md and its imports, for the appended system prompt.
    pub context: String,
    /// The share epoch the session runs in.
    pub epoch: u64,
}

impl SessionPolicy {
    /// A private turn's policy: what the app passed before `SessionPolicy`, made explicit.
    pub fn private(permission_mode: impl Into<String>, strict_mcp: bool, local_settings_dir: Option<PathBuf>) -> Self {
        SessionPolicy { permission_mode: permission_mode.into(), strict_mcp, local_settings_dir, shared: None }
    }

    /// The policy of a turn in workspace `ws` with working folder `cwd`, and the session it may
    /// resume. A private workspace: `private` and `resume` unchanged. A shared one: the shared
    /// policy (strictest of `private` and the share; `private`'s mode, MCP and local settings
    /// never loosen it) and `resume` only when that session was started in the current share
    /// epoch. Any part of a shared session that can't be built refuses the turn.
    pub fn for_turn(app: &App, ws: &str, cwd: &Path, resume: Option<String>, private: SessionPolicy) -> Result<(SessionPolicy, Option<String>), String> {
        let Some(epoch) = app.share_epoch(ws) else { return Ok((private, resume)) };
        let shared = shared_session(app, ws, cwd, epoch)?;
        let resume = resume.filter(|sid| app.store.lock().unwrap().session_epochs.get(sid) == Some(&epoch));
        Ok((SessionPolicy { permission_mode: SHARED_MODE.into(), strict_mcp: true, local_settings_dir: None, shared: Some(shared) }, resume))
    }
}

/// A turn of `key` (in `ws`) that didn't start because its policy couldn't be built: a notice
/// in its chat and a heads-up for the host naming why (e.g. the CLAUDE.md file and line).
pub fn refused(app: &App, key: &str, ws: &str, why: &str) {
    app.hub.emit(key, serde_json::json!({"kind": "notice", "text": format!("This turn didn't start: {why}")}));
    app.need_add(crate::needs::Need {
        workspace: ws.to_string(),
        kind: "heads_up".into(),
        title: "A shared workspace's turn didn't start".into(),
        tldr: "A shared workspace's turn didn't start".into(),
        details: why.to_string(),
        source: key.to_string(),
        minutes: 1,
        ..Default::default()
    });
}

/// The shared parts of a turn in `ws`: its scope (root, read-deny), the import scan's closure
/// and context. The working folder must be inside the root.
fn shared_session(app: &App, ws: &str, cwd: &Path, epoch: u64) -> Result<SharedSession, String> {
    let root = PathBuf::from(ws);
    let home = crate::config::home_dir();
    let mut read_deny = pathrule::other_roots(&root, other_workspaces(app, ws));
    read_deny.extend(pathrule::home_deny(Some(&home), Some(&crate::config::claude_config_dir())));
    read_deny.push(app.paths.data_dir.clone());
    let scope = Scope { root: root.clone(), read_deny };
    let cwd_text = cwd.to_str().ok_or("the thread's folder isn't valid text")?;
    pathrule::resolve_import(&scope, &root, cwd_text, None, &pathrule::Os)
        .map_err(|e| format!("a shared workspace's session works inside its folder: {e}"))?;
    let found = imports::scan(&scope, Some(&home), &pathrule::Os).map_err(|e| format!("this shared workspace's CLAUDE.md can't be used: {e}"))?;
    Ok(SharedSession { scope, closure: found.files, context: found.context, epoch })
}

/// Every other workspace the app knows (open, recent, with notes).
fn other_workspaces(app: &App, ws: &str) -> Vec<PathBuf> {
    let st = app.store.lock().unwrap();
    let mut all: Vec<String> = st.open_workspaces.iter().chain(st.recent_workspaces.iter()).chain(st.projects.keys()).cloned().collect();
    all.push(st.workspace.clone());
    drop(st);
    let mut out: Vec<PathBuf> = vec![];
    for w in all {
        if !w.is_empty() && !crate::workspaces::same(&w, ws) && !out.iter().any(|o| crate::workspaces::same(&o.to_string_lossy(), &w)) {
            out.push(PathBuf::from(w));
        }
    }
    out
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
