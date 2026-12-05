//! 0.8.0 pipeline board reads (docs/pipeline-wave5-plan.md, Slice 1): a workspace's
//! pipelines, one board, and one cell's file by slot, read-only with `read`. The bodies are
//! built in `app/v1_pipelines_app.rs`; building one may hash outputs, so it runs on a
//! blocking worker with owned values (`v1_media::fetch` is the model).

use super::routes::Scope;
use super::v1::{err, Ctx, Reply, R1};
use crate::app::App;
use axum::http::header;

fn not_found() -> super::v1::Err1 {
    App::pipeline_v1_none()
}

/// Run `f` on a blocking worker with the app; a worker that died is the same 404.
async fn blocking<T: Send + 'static>(c: &Ctx<'_>, f: impl FnOnce(&App) -> T + Send + 'static) -> Result<T, super::v1::Err1> {
    let app = c.app.clone();
    tokio::task::spawn_blocking(move || f(&app)).await.map_err(|_| not_found())
}

/// `GET /workspaces/{ws}/pipelines`.
pub async fn list(c: &Ctx<'_>) -> R1 {
    let w = c.ws(Scope::Read)?;
    let body = blocking(c, move |app| app.pipeline_v1_list(&w, &|b| super::v1_routes::body_rev(app, b))).await?;
    super::v1_routes::tagged(c, None, body)
}

/// `GET /workspaces/{ws}/pipelines/{pid}` (the board, `App::pipeline_v1_view`; ETag = `rev`).
pub async fn board(c: &Ctx<'_>) -> R1 {
    let w = c.ws(Scope::Read)?;
    let pid = c.p("pid").to_string();
    crate::pipeline::check_id("pipeline id", &pid).map_err(|_| not_found())?;
    let body = blocking(c, move |app| app.pipeline_v1_view(&w, &pid)).await??;
    super::v1_routes::tagged(c, None, body)
}

/// `GET …/pipelines/{pid}/items/{item}/stages/{stage}/files/{slot}?size=thumb|full`: the
/// slot is resolved from the manifest's lists only, then opened through
/// `pipeline_preview::open` (the window preview's checks: listed, a previewable type, a
/// plain file inside the workspace or `root`, not a link, junction or second hard link, not
/// in the app's dirs). Every refusal is the same 404.
pub async fn file(c: &Ctx<'_>) -> R1 {
    let w = c.ws(Scope::Read)?;
    let size = c.query.get("size").map(String::as_str).unwrap_or("full");
    if size != "thumb" && size != "full" {
        return Err(err(400, "bad_request", "size is thumb or full"));
    }
    let full = size == "full";
    let ids: Vec<String> = ["pid", "item", "stage"].iter().map(|k| c.p(k).to_string()).collect();
    if ids.iter().any(|id| crate::pipeline::check_id("id", id).is_err()) {
        return Err(not_found());
    }
    let slot = c.p("slot").to_string();
    let range = c.headers.get(header::RANGE).map(|v| v.to_str().map(str::to_string).unwrap_or_else(|_| "?".into()));
    let r = blocking(c, move |app| {
        let [pid, item, stage] = [&ids[0], &ids[1], &ids[2]];
        let path = app.pipeline_v1_slot(&w, pid, item, stage, &slot).ok_or_else(not_found)?;
        let (dirs, own) = super::v1_media::served_dirs(app);
        let (f, _) = crate::pipeline_preview::open(std::path::Path::new(&w.path), pid, item, stage, &path, &dirs, &own).ok_or_else(not_found)?;
        if full { super::v1_media::serve_range(&app.v1.media, &f, range.as_deref()) } else { super::v1_media::thumb(&f) }
    }).await??;
    Ok(Reply::Raw(r))
}
