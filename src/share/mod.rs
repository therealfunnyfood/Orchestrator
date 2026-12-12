//! Shared workspaces (docs/plan-shared-workspaces-v2.md).

/// The guest event allowlist (A4, H2/I6).
#[cfg(test)] // V2 removes this cfg(test)
pub mod guest_events;
pub mod ops;
