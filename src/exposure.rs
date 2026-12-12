//! A workspace's exposure (docs/plan-shared-workspaces-v2.md, A3): `Private` (only the host
//! uses it) or `Shared` (guests may steer its sessions). The MCP tool table (mcp_tools.rs)
//! offers and allows a tool in a shared workspace only when the tool lists `Shared`.
//!
//! Until V1 there is no share registry, so nothing outside tests marks a workspace shared:
//! `App::exposure` reads the shared list below, which only `test_share` fills. V1 replaces
//! the list with the share registry.

use crate::app::App;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Exposure {
    Private,
    Shared,
}

/// The shared workspaces' paths and share epochs (new on every share create). Empty outside
/// tests (V1: the share registry).
static SHARED: Mutex<Vec<(String, u64)>> = Mutex::new(Vec::new());

/// Tests: mark workspace `ws` shared (epoch 1).
#[cfg(test)]
pub fn test_share(ws: &str) {
    test_share_epoch(ws, 1);
}

/// Tests: share workspace `ws` in `epoch` (a re-share replaces the old epoch).
#[cfg(test)]
pub fn test_share_epoch(ws: &str, epoch: u64) {
    let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    shared.retain(|(s, _)| !crate::workspaces::same(s, ws));
    shared.push((ws.to_string(), epoch));
}

impl App {
    /// The exposure of workspace `ws` (a path): `Shared` when it's shared, else `Private`.
    pub fn exposure(&self, ws: &str) -> Exposure {
        if self.share_epoch(ws).is_some() { Exposure::Shared } else { Exposure::Private }
    }

    /// The share epoch of workspace `ws` when it is shared (I16: a shared session resumes only
    /// a session started in this epoch).
    pub fn share_epoch(&self, ws: &str) -> Option<u64> {
        let shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        shared.iter().find(|(s, _)| crate::workspaces::same(s, ws)).map(|(_, e)| *e)
    }

    /// The exposure of the workspace session `key` works in. A key the app doesn't know counts
    /// as the window's workspace (as `ws_of` does), so it is never looser than that one.
    pub fn exposure_of(&self, key: &str) -> Exposure {
        self.exposure(&self.ws_of(key))
    }
}
