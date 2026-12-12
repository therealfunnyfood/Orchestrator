//! Containment of shared-workspace sessions (docs/plan-shared-workspaces-v2.md §2.7).
//!
//! - `pathrule`: the one path rule every file path a shared session touches goes through, and
//!   the import resolver the import scan reuses.
//! - `hook`: the `PreToolUse` hook (`orchestrator.exe --policy-hook <scope file>`), a
//!   tool-name allowlist on top of the path rule.

pub mod hook;
pub mod imports;
pub mod pathrule;
pub mod session;
