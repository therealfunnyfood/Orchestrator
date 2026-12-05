//! Content pipeline previews (P9, docs/content-pipeline-design.md §4 "Paths" and
//! "Serving"): `GET /api/pipelines/{id}/file?item=&stage=&path=` serves one file a stage of
//! the window's own workspace lists (an output, a choice or the check's evidence) so the
//! board can show it. `size=thumb` asks for a JPEG thumbnail of an image (same checks).
//!
//! Fail-closed, in this order, every refusal the same 404:
//! 1. the pipeline is the window's workspace's, parses and validates with no errors;
//! 2. `path` is listed, byte for byte, by that item's stage (nothing else is reachable);
//! 3. the path string is plain: `pipeline::check_path` (relative, no `..`, no `:`), and no
//!    `\\?\` or `//` prefix, no 8.3 short name (`~` then a digit), no part ending in a dot
//!    or a space, no device name (`CON`, `NUL`, `COM1`...), nothing in `.orchestrator/`
//!    (the path and `root` both);
//! 4. its type is in the allowlist (images, audio/video, plain text); no SVG, HTML or PDF;
//! 5. `pipeline::resolve` puts it under the workspace (or `root`), canonicalized: the path,
//!    `root` and the workspace are compared after links resolve;
//! 6. the file is opened and checked on the handle (`v1_media::open_attachment`): no
//!    symlink or junction, one hard link, the final path the path itself, nothing in the
//!    app's data or config dirs; then the handle's final path is checked under the base
//!    once more (the opened file, not a name that could change since).
//!
//! Responses carry the type from the checked extension, `nosniff` and a sandbox CSP.
//! Text is `text/plain` (the window shows it as text, never HTML). Size caps: text
//! `TEXT_MAX`, images `IMAGE_MAX` (served whole), audio/video in ranges up to
//! `v1_media::MEDIA_FILE_MAX`.

use crate::api::v1_media::{self, Checked, Media};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use std::io::Read;
use std::path::{Path, PathBuf};

/// Images the window shows whole in an `<img>`.
pub const IMAGE_EXTS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];
/// Audio and video, served in ranges to `<audio>` / `<video>`.
pub const AV_EXTS: [&str; 7] = ["mp4", "webm", "mov", "mp3", "wav", "ogg", "m4a"];
/// Shown as plain text.
pub const TEXT_EXTS: [&str; 5] = ["txt", "md", "srt", "vtt", "json"];
/// The largest text preview.
pub const TEXT_MAX: u64 = 1024 * 1024;
/// The largest image served (whole, no ranges).
pub const IMAGE_MAX: u64 = 25 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Image,
    Av,
    Text,
}

pub(crate) fn kind_of(ext: &str) -> Option<Kind> {
    if IMAGE_EXTS.contains(&ext) {
        Some(Kind::Image)
    } else if AV_EXTS.contains(&ext) {
        Some(Kind::Av)
    } else if TEXT_EXTS.contains(&ext) {
        Some(Kind::Text)
    } else {
        None
    }
}

/// Windows device names: a part named one of these (any case, with or without an
/// extension) opens the device, not a file.
const DEVICES: [&str; 6] = ["con", "prn", "aux", "nul", "conin$", "conout$"];

fn is_device(seg: &str) -> bool {
    let stem = seg.split('.').next().unwrap_or("").trim_end_matches(' ').to_lowercase();
    if DEVICES.contains(&stem.as_str()) {
        return true;
    }
    // COM0-9 and LPT0-9, and the superscript digits Windows also maps (¹ ² ³).
    let rest = stem.strip_prefix("com").or_else(|| stem.strip_prefix("lpt"));
    rest.is_some_and(|d| matches!(d, "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
}

/// Path forms `check_path` lets through but a preview refuses: a `\\?\`-style or `//`
/// prefix, an 8.3 short name (a `~` followed by a digit), a part ending in a dot or space
/// (Windows drops those, so the name opened isn't the name listed), a device name (`CON`,
/// `NUL`, `COM1`...), and the app's own `.orchestrator` folder anywhere on the way.
pub fn plain_path(p: &str) -> bool {
    if crate::pipeline::check_path(p).is_err() || p.starts_with("\\\\") || p.starts_with("//") || p.contains("\\\\?") {
        return false;
    }
    p.split(['/', '\\']).filter(|s| !s.is_empty() && *s != ".").all(|seg| {
        let b = seg.as_bytes();
        let short = b.windows(2).any(|w| w[0] == b'~' && w[1].is_ascii_digit());
        !short && !seg.ends_with('.') && !seg.ends_with(' ') && !is_device(seg) && !seg.eq_ignore_ascii_case(crate::tasks::DIR)
    })
}

/// Every file a stage lists: its outputs, its choices' paths, its check's evidence.
pub(crate) fn listed(st: &crate::pipeline::StageState) -> impl Iterator<Item = &str> {
    st.outputs.iter().map(String::as_str)
        .chain(st.choices.iter().filter_map(|c| c.path.as_deref()))
        .chain(st.check.iter().filter_map(|c| c.evidence.as_deref()))
}

/// A path as a comparison key, the same form as `Checked::key` (`v1_media::plain_lower`),
/// without a trailing separator.
pub(crate) fn key(p: &Path) -> String {
    v1_media::plain_lower(&p.to_string_lossy()).trim_end_matches('\\').to_string()
}

/// `fin` (a key) is strictly inside `base` (a key).
pub fn within(base: &str, fin: &str) -> bool {
    !base.is_empty() && fin.strip_prefix(base).is_some_and(|rest| rest.starts_with('\\') && rest.len() > 1)
}

/// Open the file `path` of pipeline `id`'s item `item`, stage `stage`, in workspace `ws`,
/// with every check in the module doc. None for any refusal.
pub fn open(ws: &Path, id: &str, item: &str, stage: &str, path: &str, app_dirs: &[PathBuf], own: &[PathBuf]) -> Option<(Checked, Kind)> {
    let parsed = crate::pipeline::load(ws, id).ok()?;
    if !parsed.errors.is_empty() {
        return None;
    }
    let m = parsed.manifest?;
    let st = m.items.iter().find(|i| i.id == item)?.stages.get(stage)?;
    if !listed(st).any(|x| x == path) {
        return None;
    }
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let kind = kind_of(&ext)?;
    Some((open_plain(ws, m.root.as_deref(), path, app_dirs, own)?, kind))
}

/// Steps 3, 5 and 6 of the module doc for one path of a pipeline (any type): a plain path,
/// under the workspace (or `root`) after links resolve, opened and checked on the handle
/// (a regular file, no link or junction, one hard link, not in the app's dirs). Content
/// pipeline decisions hash outputs through this too (pipeline_decide::fingerprint).
pub fn open_plain(ws: &Path, root: Option<&str>, path: &str, app_dirs: &[PathBuf], own: &[PathBuf]) -> Option<Checked> {
    if !plain_path(path) || root.is_some_and(|r| !plain_path(r)) {
        return None;
    }
    let canon_ws = ws.canonicalize().ok()?;
    let full = crate::pipeline::resolve(&canon_ws, root, path).ok()?;
    let base = crate::pipeline::base_dir(&canon_ws, root).ok()?.canonicalize().ok()?;
    let base_key = key(&base);
    let ws_key = key(&canon_ws);
    if base_key != ws_key && !within(&ws_key, &base_key) {
        return None;
    }
    if !within(&base_key, &key(&full.canonicalize().ok()?)) {
        return None;
    }
    let c = v1_media::open_attachment(&full, app_dirs, own)?;
    if !within(&base_key, &c.key) {
        return None;
    }
    Some(c)
}

fn refused() -> Response {
    (StatusCode::NOT_FOUND, "no such file").into_response()
}

fn too_large(max: u64) -> Response {
    (StatusCode::PAYLOAD_TOO_LARGE, format!("previews are at most {max} bytes")).into_response()
}

pub(crate) fn headers(ct: &'static str) -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h
}

/// The whole file, read from the handle, if it is at most `max` bytes.
fn whole(c: &Checked, max: u64, ct: &'static str) -> Response {
    if c.size > max {
        return too_large(max);
    }
    let mut buf = Vec::new();
    if (&c.file).take(max + 1).read_to_end(&mut buf).is_err() || buf.len() as u64 > max {
        return if buf.len() as u64 > max { too_large(max) } else { refused() };
    }
    (StatusCode::OK, headers(ct), buf).into_response()
}

/// The response for one preview request (the module doc). Blocking: run it on a worker.
/// `thumb` (`size=thumb`): an image comes back as a JPEG thumbnail made from the same checked
/// handle (`v1_media::thumb`), under the same `IMAGE_MAX` cap; any failure is the same 404.
/// Other kinds ignore it.
#[allow(clippy::too_many_arguments)]
pub fn serve(media: &Media, ws: &Path, id: &str, item: &str, stage: &str, path: &str, app_dirs: &[PathBuf], own: &[PathBuf], range: Option<&str>, thumb: bool) -> Response {
    let Some((c, kind)) = open(ws, id, item, stage, path, app_dirs, own) else {
        return refused();
    };
    match kind {
        Kind::Text => whole(&c, TEXT_MAX, "text/plain; charset=utf-8"),
        Kind::Image if thumb => {
            if c.size > IMAGE_MAX {
                return too_large(IMAGE_MAX);
            }
            v1_media::thumb(&c).unwrap_or_else(|_| refused())
        }
        Kind::Image => whole(&c, IMAGE_MAX, crate::web::mime_for(&c.ext)),
        Kind::Av => match v1_media::serve_range(media, &c, range) {
            Ok(r) => r,
            Err(e) if e.status == 413 => too_large(v1_media::MEDIA_FILE_MAX),
            Err(_) => refused(),
        },
    }
}

#[cfg(test)]
#[path = "pipeline_preview_tests.rs"]
mod tests;
