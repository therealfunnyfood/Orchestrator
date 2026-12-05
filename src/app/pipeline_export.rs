//! Content pipelines: open a stage's output folder (P28) and export an item's report (P29)
//! (docs/pipeline-wave4-plan.md Slice 3). Window only: each op takes a `WindowSeal`, and is
//! never an HTTP route, an MCP tool or a phone op. Seam only (S0): Slice 3 fills them in.
//!
//! Tests never reach Explorer: under `cfg(test)` the opener only records the path.

use super::App;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;

/// Opens one checked folder on the desktop.
pub(super) type Opener = fn(&Path) -> Result<(), String>;

/// The real opener; under `cfg(test)` a stub that records the path instead.
pub(super) fn opener() -> Opener {
    #[cfg(not(test))]
    {
        explorer
    }
    #[cfg(test)]
    {
        record
    }
}

/// Explorer on `p`, run directly (no shell), after `shell_safe`.
#[cfg(not(test))]
fn explorer(p: &Path) -> Result<(), String> {
    let arg = super::shell_safe(p)?;
    let exe = std::env::var_os("SystemRoot").map(|r| std::path::PathBuf::from(r).join("explorer.exe")).ok_or("SystemRoot isn't set")?;
    std::process::Command::new(exe).arg(arg).spawn().map(|_| ()).map_err(|e| format!("couldn't open the folder: {e}"))
}

#[cfg(test)]
thread_local! {
    /// The paths the test opener was given, in order.
    pub(super) static OPENED: std::cell::RefCell<Vec<std::path::PathBuf>> = const { std::cell::RefCell::new(vec![]) };
}

#[cfg(test)]
fn record(p: &Path) -> Result<(), String> {
    OPENED.with(|o| o.borrow_mut().push(p.to_path_buf()));
    Ok(())
}

impl App {
    /// The window's "Open folder" on one stage of one item (IPC op "pipeline_open_folder").
    pub fn pipeline_open_folder(self: &Arc<Self>, _w: &crate::WindowSeal, _args: &Value) -> Result<Value, String> {
        Err("not built yet".into())
    }

    /// The window's report export for one item (IPC op "pipeline_report").
    pub fn pipeline_report(self: &Arc<Self>, _w: &crate::WindowSeal, _args: &Value) -> Result<Value, String> {
        Err("not built yet".into())
    }
}

#[cfg(test)]
#[path = "pipeline_export_tests.rs"]
mod tests;
