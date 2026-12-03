//! 0.7.2b media (docs/api-design.md "Media: fetch and upload", "Response size caps"):
//! the `media` ids a listed message carries, `GET …/threads/{t}/media/{id}` (thumbnails,
//! and the file in ranges of at most `RANGE_MAX`), `POST …/threads/{t}/media` (an upload a
//! later send attaches by its `u_` id), and the one range helper the queue's attachment
//! route uses too.
//!
//! A media id is resolved only through the stored transcript (`<mid>` for an agent's
//! `show_media`, `<mid>.<i>` for a user message's i-th attachment, from 1), never from a
//! path a client gives. The file is then checked on the **opened handle**: a regular file
//! (no reparse point: symlinks and junctions refused), one hard link only, its final path
//! the stored path itself (so no directory on the way is a junction or a link), a
//! `MEDIA_EXTS` type, and nothing under the app's data or config dir but its own media
//! and uploads folders. Every refusal is the same `404 no_media`.

use super::routes::Scope;
use super::v1::{err, ok, Ctx, Err1, Reply, R1};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The largest file `size=full` serves (in ranges), and the largest a thumbnail is made
/// from: "200 MB" (MiB, as the inbox's "25 MB").
pub const MEDIA_FILE_MAX: u64 = 200 * 1024 * 1024;
/// The most bytes one range response holds: the response cap.
pub const RANGE_MAX: u64 = super::v1::RESPONSE_CAP as u64;
/// Thumbnails: JPEG, at most this many pixels a side (the queue's thumbnailer).
pub const THUMB_PX: u32 = 512;
/// One upload's largest file (the inbox's limit, 25 MiB).
pub const UPLOAD_MAX: usize = crate::app::V1_INBOX_FILE_MAX;
/// Upload bytes per client per day, and unattached uploads per client.
pub const UPLOAD_DAY_MAX: usize = 200 * 1024 * 1024;
pub const UPLOADS_UNATTACHED_MAX: usize = 50;
/// An upload no message has attached is deleted after this.
pub const UPLOAD_TTL_S: f64 = 24.0 * 3600.0;
/// An upload's name: 1 to this many of `[A-Za-z0-9._ -]`, no leading dot, no `..`.
pub const UPLOAD_NAME_MAX: usize = 96;
/// Upload types: `MEDIA_EXTS` without `svg`, plus these.
const UPLOAD_EXTRA_EXTS: [&str; 4] = ["txt", "md", "csv", "json"];
/// The image types a thumbnail is made of (the decoders the app is built with).
const THUMB_EXTS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
/// At most this many file hashes are kept for ETags.
const ETAG_CACHE_MAX: usize = 256;

/// One v1 upload, until a message attaches it (then the media index has it) or it expires.
#[derive(Clone, Debug)]
pub struct Upload {
    pub id: String,
    pub client: String,
    pub ws: String,
    pub path: PathBuf,
    pub created: f64,
}

/// The app's v1 media state: uploads, each client's bytes today, and the ETag cache.
#[derive(Default)]
pub struct Media {
    pub uploads: Mutex<Vec<Upload>>,
    /// client id -> (day number, bytes uploaded that day).
    pub day: Mutex<HashMap<String, (i64, usize)>>,
    /// (final path, size, mtime) -> SHA-256 hex.
    etags: Mutex<HashMap<(String, u64, u64), String>>,
}

fn no_media() -> Err1 {
    err(404, "no_media", "no such media in this thread")
}

fn today() -> i64 {
    (crate::store::now() / 86_400.0) as i64
}

// ---- ids in a listed message ----

/// The media a stored message showed: `(id, path, ext, caption)`.
pub fn media_of(m: &Value) -> Vec<(String, String, String, String)> {
    let mid = m["mid"].as_u64().map(|n| n.to_string()).unwrap_or_default();
    let ext = |p: &str| Path::new(p).extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    match m["kind"].as_str() {
        Some("media") => m["path"].as_str().map(|p| vec![(mid, p.to_string(), ext(p), m["caption"].as_str().unwrap_or("").to_string())]).unwrap_or_default(),
        Some("user") => m["attachments"].as_array().map(|a| {
            a.iter().filter_map(Value::as_str).enumerate().map(|(i, p)| (format!("{mid}.{}", i + 1), p.to_string(), ext(p), String::new())).collect()
        }).unwrap_or_default(),
        _ => vec![],
    }
}

/// Give a listed message its `media: [{id, ext, size, caption}]` (only one that showed
/// media). `size` is the stored one for `show_media`, else the file's (0 if it's gone).
pub fn tag_media(m: &mut Value) {
    let list = media_of(m);
    if list.is_empty() {
        return;
    }
    let stored = m["size"].as_u64();
    let media: Vec<Value> = list.into_iter().map(|(id, p, ext, caption)| {
        let size = stored.filter(|_| !id.contains('.')).unwrap_or_else(|| std::fs::metadata(&p).map(|x| x.len()).unwrap_or(0));
        json!({"id": id, "ext": ext, "size": size, "caption": caption})
    }).collect();
    m["media"] = json!(media);
}

/// `<mid>` or `<mid>.<i>` (digits, `mid` and `i` from 1), full match.
fn parse_id(id: &str) -> Option<(u64, Option<usize>)> {
    let digits = |s: &str| !s.is_empty() && s.len() <= 12 && s.bytes().all(|b| b.is_ascii_digit());
    let (m, i) = match id.split_once('.') {
        Some((m, i)) => (m, Some(i)),
        None => (id, None),
    };
    if !digits(m) || i.is_some_and(|i| !digits(i)) {
        return None;
    }
    let mid: u64 = m.parse().ok().filter(|m| *m >= 1)?;
    match i {
        None => Some((mid, None)),
        Some(i) => Some((mid, Some(i.parse().ok().filter(|i: &usize| *i >= 1)?))),
    }
}

// ---- the checked file ----

/// A media file opened and checked on its handle.
pub struct Checked {
    pub file: std::fs::File,
    pub size: u64,
    pub mtime: u64,
    pub ext: String,
    /// The final path, lowercase, without `\\?\` (the ETag cache key).
    pub key: String,
}

/// `\\?\C:\x` -> `c:\x`.
pub(crate) fn plain_lower(p: &str) -> String {
    p.strip_prefix(r"\\?\").unwrap_or(p).to_lowercase()
}

fn wide(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain(Some(0)).collect()
}

/// The path with each short (8.3) name expanded, without resolving any link.
fn long_path(p: &Path) -> String {
    use windows_sys::Win32::Storage::FileSystem::GetLongPathNameW;
    let w = wide(p);
    let mut buf = vec![0u16; 1024];
    // SAFETY: `w` is NUL-terminated; `buf` has the length passed.
    let n = unsafe { GetLongPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return p.to_string_lossy().to_string();
    }
    buf.resize(n, 0);
    String::from_utf16_lossy(&buf)
}

/// The opened file's final path (links and junctions resolved), or "" if unknown.
fn final_path(f: &std::fs::File) -> String {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, VOLUME_NAME_DOS};
    let mut buf = vec![0u16; 1024];
    // SAFETY: the handle is open for the call; `buf` has the length passed.
    let n = unsafe { GetFinalPathNameByHandleW(f.as_raw_handle(), buf.as_mut_ptr(), buf.len() as u32, FILE_NAME_NORMALIZED | VOLUME_NAME_DOS) } as usize;
    if n == 0 || n >= buf.len() {
        return String::new();
    }
    buf.resize(n, 0);
    String::from_utf16_lossy(&buf)
}

/// Open the stored path `p` and check it on the handle (the module doc). `own` are the
/// app's media and uploads folders, the only places under `app_dirs` (its data and config
/// dirs) served.
pub fn open_checked(p: &str, app_dirs: &[PathBuf], own: &[PathBuf]) -> Result<Checked, Err1> {
    let path = Path::new(p);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    if !path.is_absolute() || !crate::mcp::MEDIA_EXTS.contains(&ext.as_str()) {
        return Err(no_media());
    }
    open_on_handle(path, ext, app_dirs, own).ok_or_else(no_media)
}

/// A queue item's attachment (`feed_attachment` resolved it to a file the item names, or
/// one in a manual task's drop folder), opened for `serve_range` or `thumb` with the same
/// handle checks as media (review-072b2-s2b LOW 1): no link or junction, one hard link, the
/// final path equal to the path, nothing in the app's data or config dirs but a direct
/// child of its media or uploads folder. Any type: an agent may attach any file.
pub fn open_attachment(p: &Path, app_dirs: &[PathBuf], own: &[PathBuf]) -> Option<Checked> {
    if !p.is_absolute() {
        return None;
    }
    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    open_on_handle(p, ext, app_dirs, own)
}

/// Open `path` and check it on the handle (the module doc); None if any check fails.
fn open_on_handle(path: &Path, ext: String, app_dirs: &[PathBuf], own: &[PathBuf]) -> Option<Checked> {
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT};
    // A symlink or junction is opened itself, not followed, so its attributes say so.
    let file = std::fs::OpenOptions::new().read(true).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path).ok()?;
    // SAFETY: zeroed is a valid BY_HANDLE_FILE_INFORMATION; the handle is open.
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return None;
    }
    if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0 {
        return None;
    }
    // A second hard link could be a name for any file, a data-dir file among them.
    if info.nNumberOfLinks != 1 {
        return None;
    }
    // The final path must be the stored path itself: a junction or link anywhere on the
    // way (or a subst drive, a share) gives another one.
    let fin = plain_lower(&final_path(&file));
    let want = plain_lower(&long_path(&std::path::absolute(path).ok()?));
    if fin.is_empty() || fin != want {
        return None;
    }
    let under = |dir: &Path| {
        let d = plain_lower(&dir.canonicalize().map(|d| d.to_string_lossy().to_string()).unwrap_or_else(|_| dir.to_string_lossy().to_string()));
        let d = d.trim_end_matches('\\').to_string();
        (fin.starts_with(&format!("{d}\\")), Path::new(&fin).parent().is_some_and(|x| x.to_string_lossy() == d))
    };
    if app_dirs.iter().any(|d| under(d).0) && !own.iter().any(|o| under(o).1) {
        return None;
    }
    let size = (info.nFileSizeHigh as u64) << 32 | info.nFileSizeLow as u64;
    let mtime = (info.ftLastWriteTime.dwHighDateTime as u64) << 32 | info.ftLastWriteTime.dwLowDateTime as u64;
    Some(Checked { file, size, mtime, ext, key: fin })
}

// ---- ranges ----

/// `Range: bytes=a-b` (or `a-`, or `-n` for the last n), one range only, as `(a, b)`
/// inclusive and cut to `RANGE_MAX` bytes. No header: the first `RANGE_MAX` bytes.
/// `Err` (416) for anything else, or a start past the end.
fn range_of(h: Option<&str>, size: u64) -> Result<(u64, u64), ()> {
    let (a, b) = match h {
        None => (0, size.saturating_sub(1)),
        Some(h) => {
            let r = h.trim().strip_prefix("bytes=").ok_or(())?;
            let (a, b) = r.split_once('-').ok_or(())?;
            let num = |s: &str| if !s.is_empty() && s.len() <= 20 && s.bytes().all(|c| c.is_ascii_digit()) { s.parse::<u64>().map_err(|_| ()) } else { Err(()) };
            match (a.is_empty(), b.is_empty()) {
                (false, false) => (num(a)?, num(b)?),
                (false, true) => (num(a)?, size.saturating_sub(1)),
                (true, false) => {
                    let n = num(b)?;
                    if n == 0 {
                        return Err(());
                    }
                    (size.saturating_sub(n), size.saturating_sub(1))
                }
                (true, true) => return Err(()),
            }
        }
    };
    if size == 0 || a >= size || b < a {
        return Err(());
    }
    Ok((a, b.min(size - 1).min(a + RANGE_MAX - 1)))
}

fn read_at(f: &std::fs::File, at: u64, n: usize) -> std::io::Result<Vec<u8>> {
    use std::os::windows::fs::FileExt;
    let mut buf = Vec::with_capacity(n);
    while buf.len() < n {
        let mut chunk = vec![0u8; n - buf.len()];
        let k = f.seek_read(&mut chunk, at + buf.len() as u64)?;
        if k == 0 {
            break;
        }
        chunk.resize(k, 0);
        buf.extend(chunk);
    }
    Ok(buf)
}

/// The file's SHA-256 (read from the handle), cached by final path, size and mtime.
fn etag(m: &Media, c: &Checked) -> std::io::Result<String> {
    let k = (c.key.clone(), c.size, c.mtime);
    if let Some(e) = m.etags.lock().unwrap().get(&k) {
        return Ok(e.clone());
    }
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    let mut at = 0;
    while at < c.size {
        let chunk = read_at(&c.file, at, (c.size - at).min(1 << 20) as usize)?;
        if chunk.is_empty() {
            break;
        }
        at += chunk.len() as u64;
        h.update(&chunk);
    }
    let e = format!("{:x}", h.finalize());
    let mut cache = m.etags.lock().unwrap();
    if cache.len() >= ETAG_CACHE_MAX {
        cache.clear();
    }
    cache.insert(k, e.clone());
    Ok(e)
}

/// A file served in one range of at most `RANGE_MAX` bytes (206; a request without
/// `Range` gets the first `RANGE_MAX` bytes), `413 too_large` over `MEDIA_FILE_MAX`, 416
/// for a range it can't serve. SVG goes out as an attachment, never inline. Blocking: run
/// it on a worker.
pub fn serve_range(m: &Media, c: &Checked, range: Option<&str>) -> Result<Response, Err1> {
    if c.size > MEDIA_FILE_MAX {
        return Err(err(413, "too_large", format!("files over {MEDIA_FILE_MAX} bytes aren't served")));
    }
    let tag = etag(m, c).map_err(|_| no_media())?;
    let mut h = HeaderMap::new();
    let svg = c.ext == "svg";
    let ct = if svg { "application/octet-stream" } else { crate::web::mime_for(&c.ext) };
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(ct));
    if svg {
        h.insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment"));
    }
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("sandbox; default-src 'none'"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=300"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    if let Ok(v) = HeaderValue::from_str(&format!("\"{tag}\"")) {
        h.insert(header::ETAG, v);
    }
    if c.size == 0 && range.is_none() {
        return Ok((StatusCode::OK, h, Vec::<u8>::new()).into_response());
    }
    let Ok((a, b)) = range_of(range, c.size) else {
        return Ok(unsatisfiable(h, c.size));
    };
    let mut bytes = read_at(&c.file, a, (b - a + 1) as usize).map_err(|_| no_media())?;
    // The handle shares write, so the file may have shrunk since it was opened
    // (review-072b2-s2b LOW 2): measure it again on the handle. A range that now starts
    // past the end is 416; one that runs past it is cut there.
    let now = c.file.metadata().map(|x| x.len()).map_err(|_| no_media())?;
    bytes.truncate(now.saturating_sub(a).min(bytes.len() as u64) as usize);
    if bytes.is_empty() {
        return Ok(unsatisfiable(h, now));
    }
    let end = a.saturating_add(bytes.len() as u64).saturating_sub(1);
    if let Ok(v) = HeaderValue::from_str(&format!("bytes {a}-{end}/{now}")) {
        h.insert(header::CONTENT_RANGE, v);
    }
    Ok((StatusCode::PARTIAL_CONTENT, h, bytes).into_response())
}

/// 416 `bad_range`, with `Content-Range: bytes */<size>`.
fn unsatisfiable(mut h: HeaderMap, size: u64) -> Response {
    if let Ok(v) = HeaderValue::from_str(&format!("bytes */{size}")) {
        h.insert(header::CONTENT_RANGE, v);
    }
    let e = json!({"error": "bad_range", "message": format!("one range, bytes=a-b, inside the file's {size} bytes")});
    (StatusCode::RANGE_NOT_SATISFIABLE, h, e.to_string()).into_response()
}

/// A JPEG thumbnail (at most `THUMB_PX` a side) of an image read from the handle, else
/// `415 no_thumbnail`. Blocking.
pub fn thumb(c: &Checked) -> Result<Response, Err1> {
    let none = || err(415, "no_thumbnail", "not an image: ask for size=full");
    if !THUMB_EXTS.contains(&c.ext.as_str()) {
        return Err(none());
    }
    if c.size > MEDIA_FILE_MAX {
        return Err(err(413, "too_large", format!("files over {MEDIA_FILE_MAX} bytes aren't served")));
    }
    let bytes = read_at(&c.file, 0, c.size as usize).map_err(|_| no_media())?;
    let jpg = crate::business::thumbnail_bytes(&bytes, THUMB_PX).map_err(|_| none())?;
    let h = [(header::CONTENT_TYPE, "image/jpeg"), (header::CONTENT_SECURITY_POLICY, "sandbox; default-src 'none'"), (header::CACHE_CONTROL, "private, max-age=300")];
    Ok((h, jpg).into_response())
}

// ---- the routes ----

/// The app's data and config dirs (nothing under them is served), and the two folders in
/// them that are: media and uploads (their direct children only). For `open_checked` and
/// `open_attachment`.
pub fn served_dirs(app: &crate::app::App) -> (Vec<PathBuf>, Vec<PathBuf>) {
    (vec![app.paths.data_dir.clone(), app.paths.config_dir.clone()], vec![app.hub.media_dir.clone(), app.paths.data_dir.join("uploads")])
}

/// `GET …/threads/{t}/media/{id}?size=thumb|full&epoch=` (scope read; `full` by default).
pub async fn fetch(c: &Ctx<'_>) -> R1 {
    let w = c.ws(Scope::Read)?;
    let key = super::v1_routes::thread_key(c, &w)?;
    let size = c.query.get("size").map(String::as_str).unwrap_or("full");
    if size != "thumb" && size != "full" {
        return Err(err(400, "bad_request", "size is thumb or full"));
    }
    let (mid, i) = parse_id(c.p("id")).ok_or_else(no_media)?;
    let page = c.app.hub.page(&key, Some(mid - 1), None, 1);
    if let Some(e) = c.query.get("epoch") {
        if !crate::api::auth::ct_eq(e.as_bytes(), page.epoch.as_bytes()) {
            return Err(err(409, "epoch_changed", format!("this thread was reset or recreated (epoch {}): drop your copy and reload it", page.epoch)));
        }
    }
    let m = page.messages.into_iter().find(|m| m["mid"].as_u64() == Some(mid)).ok_or_else(no_media)?;
    let want = match i {
        None => mid.to_string(),
        Some(i) => format!("{mid}.{i}"),
    };
    let (_, path, _, _) = media_of(&m).into_iter().find(|(id, ..)| *id == want).ok_or_else(no_media)?;
    let (app_dirs, own) = served_dirs(c.app);
    let range = c.headers.get(header::RANGE).map(|v| v.to_str().map(str::to_string).unwrap_or_else(|_| "?".into()));
    let app = c.app.clone();
    let full = size == "full";
    let r = tokio::task::spawn_blocking(move || {
        let f = open_checked(&path, &app_dirs, &own)?;
        if full { serve_range(&app.v1.media, &f, range.as_deref()) } else { thumb(&f) }
    }).await.map_err(|_| no_media())??;
    Ok(Reply::Raw(r))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UploadBody {
    name: String,
    data: String,
}

/// An upload's name and type (the design's rules); its extension, lowercase.
fn upload_ext(name: &str) -> Result<String, Err1> {
    let bad = |why: &str| err(400, "bad_request", format!("name: {why}"));
    if name.is_empty() || name.len() > UPLOAD_NAME_MAX {
        return Err(bad(&format!("1 to {UPLOAD_NAME_MAX} characters")));
    }
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._ -".contains(&b)) {
        return Err(bad("only letters, digits, '.', '_', ' ' and '-'"));
    }
    if name.starts_with('.') || name.contains("..") {
        return Err(bad("no leading dot and no '..'"));
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let ok = (crate::mcp::MEDIA_EXTS.contains(&ext.as_str()) && ext != "svg") || UPLOAD_EXTRA_EXTS.contains(&ext.as_str());
    if !ok {
        return Err(err(400, "bad_request", format!("type .{ext} isn't taken: images, video, audio, PDF (not SVG), txt, md, csv, json")));
    }
    Ok(ext)
}

/// Is `p` attached to some message (in the media index)?
fn attached(app: &crate::app::App, p: &Path) -> bool {
    !app.hub.media_keys_of(p).is_empty()
}

/// Drop uploads past `UPLOAD_TTL_S`, deleting the file of each that no message attached.
fn sweep(app: &crate::app::App) {
    let now = crate::store::now();
    let gone: Vec<Upload> = {
        let mut u = app.v1.media.uploads.lock().unwrap();
        let (old, keep): (Vec<Upload>, Vec<Upload>) = std::mem::take(&mut *u).into_iter().partition(|x| now - x.created > UPLOAD_TTL_S);
        *u = keep;
        old
    };
    for x in gone.iter().filter(|x| !attached(app, &x.path)) {
        let _ = std::fs::remove_file(&x.path);
        crate::config::log_line(&app.paths.data_dir, &format!("v1 upload {} expired unattached: deleted", x.id));
    }
    // Uploads from before a restart (the list is in memory): an old `u_…` file no message
    // attached goes too. The window's own uploads (other names) are never touched.
    let Ok(dir) = std::fs::read_dir(app.paths.data_dir.join("uploads")) else { return };
    let known: std::collections::HashSet<PathBuf> = app.v1.media.uploads.lock().unwrap().iter().map(|x| x.path.clone()).collect();
    for e in dir.flatten() {
        let (p, name) = (e.path(), e.file_name().to_string_lossy().to_string());
        let old = e.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|d| d.as_secs_f64() > UPLOAD_TTL_S);
        if old && is_upload_id(name.split('.').next().unwrap_or("")) && !known.contains(&p) && !attached(app, &p) {
            let _ = std::fs::remove_file(&p);
            crate::config::log_line(&app.paths.data_dir, &format!("v1 upload {name} from before a restart expired unattached: deleted"));
        }
    }
}

/// `POST …/threads/{t}/media {name, data}` (scope chat, request auth): store the file
/// under a new id (never its name), for a later send in this workspace by this client.
pub fn upload(c: &Ctx) -> R1 {
    use base64::Engine;
    let w = c.ws(Scope::Chat)?;
    super::v1_routes::thread_key(c, &w)?;
    let b: UploadBody = c.body_as()?;
    let ext = upload_ext(&b.name)?;
    let bytes = base64::engine::general_purpose::STANDARD.decode(b.data.trim()).map_err(|e| err(400, "bad_request", format!("data isn't standard base64: {e}")))?;
    if bytes.len() > UPLOAD_MAX {
        return Err(err(413, "too_large", format!("files over {UPLOAD_MAX} bytes aren't taken")));
    }
    let app = c.app;
    let client = c.authed.client.id.clone();
    sweep(app);
    let waiting = app.v1.media.uploads.lock().unwrap().iter().filter(|x| x.client == client && !attached(app, &x.path)).count();
    if waiting >= UPLOADS_UNATTACHED_MAX {
        let mut e = err(429, "rate_limited", format!("at most {UPLOADS_UNATTACHED_MAX} uploads no message has attached yet: send or wait for them to expire"));
        e.retry_after = Some(3600);
        return Err(e);
    }
    {
        let mut day = app.v1.media.day.lock().unwrap();
        let d = day.entry(client.clone()).or_insert((today(), 0));
        if d.0 != today() {
            *d = (today(), 0);
        }
        if d.1 + bytes.len() > UPLOAD_DAY_MAX {
            let mut e = err(429, "rate_limited", format!("at most {UPLOAD_DAY_MAX} bytes of uploads a day"));
            e.retry_after = Some(3600);
            return Err(e);
        }
        d.1 += bytes.len();
    }
    let dir = app.paths.data_dir.join("uploads");
    let id = format!("u_{}", super::clients::random_crockford(10));
    let path = dir.join(format!("{id}.{ext}"));
    let write = std::fs::create_dir_all(&dir).and_then(|_| {
        use std::io::Write;
        std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?.write_all(&bytes)
    });
    if write.is_err() {
        let _ = std::fs::remove_file(&path);
        return Err(err(500, "internal", "the upload couldn't be saved"));
    }
    let sha256 = crate::phone::sha256_hex_bytes(&bytes);
    app.v1.media.uploads.lock().unwrap().push(Upload { id: id.clone(), client: client.clone(), ws: w.path.clone(), path, created: crate::store::now() });
    crate::config::log_line(&app.paths.data_dir, &format!("v1 upload {id}: {} bytes by client {client}", bytes.len()));
    ok(json!({"id": id, "sha256": sha256, "size": bytes.len()}))
}

/// Is `a` an upload id (`u_` and 10 Crockford characters)?
pub fn is_upload_id(a: &str) -> bool {
    a.strip_prefix("u_").is_some_and(|r| r.len() == 10 && r.bytes().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase()))
}

/// The file of upload `id`, if `client` made it in workspace `ws` and it hasn't expired.
pub fn upload_path(app: &crate::app::App, client: &str, ws: &str, id: &str) -> Option<String> {
    let now = crate::store::now();
    let u = app.v1.media.uploads.lock().unwrap();
    let x = u.iter().find(|x| x.id == id && x.client == client && crate::store::same_path(&x.ws, ws) && now - x.created <= UPLOAD_TTL_S)?;
    x.path.is_file().then(|| x.path.to_string_lossy().to_string())
}
