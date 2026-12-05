//! 0.8.0 pipeline board reads (docs/pipeline-wave5-plan.md, Slice 1): a workspace's
//! pipelines, one board, and one cell's file by slot, read-only with `read`. Until Slice 1
//! every route checks the grant and answers 404.

use super::routes::Scope;
use super::v1::{err, ok, Ctx, R1};

/// `GET /workspaces/{ws}/pipelines`.
pub fn list(c: &Ctx) -> R1 {
    c.ws(Scope::Read)?;
    Err(err(404, "not_found", "no pipelines here"))
}

/// `GET /workspaces/{ws}/pipelines/{pid}` (the board, `App::pipeline_v1_view`).
pub fn board(c: &Ctx) -> R1 {
    let w = c.ws(Scope::Read)?;
    ok(c.app.pipeline_v1_view(&w, c.p("pid"))?)
}

/// `GET …/pipelines/{pid}/items/{item}/stages/{stage}/files/{slot}`.
pub fn file(c: &Ctx) -> R1 {
    c.ws(Scope::Read)?;
    Err(err(404, "not_found", "no such file"))
}
