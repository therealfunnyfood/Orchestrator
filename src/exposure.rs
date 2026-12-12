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

/// The shared workspaces' paths. Empty outside tests (V1: the share registry).
static SHARED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Tests: mark workspace `ws` shared.
#[cfg(test)]
pub fn test_share(ws: &str) {
    SHARED.lock().unwrap_or_else(|e| e.into_inner()).push(ws.to_string());
}

impl App {
    /// The exposure of workspace `ws` (a path): `Shared` when it's shared, else `Private`.
    pub fn exposure(&self, ws: &str) -> Exposure {
        let shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
        if shared.iter().any(|s| crate::workspaces::same(s, ws)) { Exposure::Shared } else { Exposure::Private }
    }

    /// The exposure of the workspace session `key` works in. A key the app doesn't know counts
    /// as the window's workspace (as `ws_of` does), so it is never looser than that one.
    pub fn exposure_of(&self, key: &str) -> Exposure {
        self.exposure(&self.ws_of(key))
    }
}
