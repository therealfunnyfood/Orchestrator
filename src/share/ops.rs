//! The window's `share_*` IPC ops: one table, and the one place they are dispatched.
//!
//! `handle_ipc` (main.rs) sends every op whose name starts with `share_` here. A name that
//! isn't in [`SHARE_OPS`] is refused before any handler runs (fail closed). Each slice that
//! adds an op appends its row here, a sample request in the tests' `samples()`, and then
//! regenerates `tests/fixtures/share_replies.json` with `UPDATE_FIXTURES=1 cargo test`.
//! `api::routes`' coverage test reads the names from this table, and
//! `tests/share_contract.rs` checks them against the `ipcCall`s in `ui/share/*.js`.

use std::sync::Arc;

use serde_json::Value;

use crate::app::App;

/// A share op's handler: the request as the page sent it (with `op` and `req`) to its result.
pub type Handler = fn(&Arc<App>, &Value) -> Result<Value, String>;

/// One row of the table: the op name the page sends and its handler.
pub struct ShareOp {
    pub name: &'static str,
    pub handler: Handler,
}

/// Every share op the window may call. Keep one row per line, `ShareOp { name: "share_…", … }`:
/// `tests/share_contract.rs` reads the names from this source.
pub const SHARE_OPS: &[ShareOp] = &[];

/// Run the share op the message names, or refuse it if the table doesn't list it.
pub fn dispatch(app: &Arc<App>, msg: &Value) -> Result<Value, String> {
    dispatch_in(SHARE_OPS, app, msg)
}

fn dispatch_in(table: &[ShareOp], app: &Arc<App>, msg: &Value) -> Result<Value, String> {
    let op = msg.get("op").and_then(Value::as_str).unwrap_or("");
    match table.iter().find(|o| o.name == op) {
        Some(o) => (o.handler)(app, msg),
        None => Err(format!("unknown share op {op:?}")),
    }
}

#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
