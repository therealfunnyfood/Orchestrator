//! Cloud device source: Appetize (docs/device-preview-design.md §1b, §5, §6). Health, upload
//! (create, or update the workspace's app), delete, the embed URL, and error mapping.
//!
//! - Requests go through `http::Http` pinned to `API_BASE`; the token is read from the vault
//!   at request time (`key`) and goes only into curl's stdin config.
//! - Every provider text that may reach the user, an agent, the state or a log passes
//!   `clean`: the token itself replaced, then `vault::redact` (every stored secret), one line,
//!   capped.
//! - An upload's file passes `check_upload` first (inside the workspace, checked on its handle:
//!   no link or junction, one hard link, final path re-checked; `.apk` or `.app.zip`; at most
//!   `UPLOAD_MAX`). Anything else is refused before any network call.

use super::http::{Http, HttpError, Method, Request, Response};
use super::{BuildRef, Health, PreviewError};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const API_BASE: &str = "https://api.appetize.io/v1";
pub const EMBED_BASE: &str = "https://appetize.io/embed/";
/// The vault (app-level) name of the token.
pub const TOKEN: &str = "APPETIZE_API_TOKEN";
pub const UPLOAD_MAX: u64 = 500 * 1024 * 1024;
const T_SHORT: Duration = Duration::from_secs(30);
const T_UPLOAD: Duration = Duration::from_secs(900);
/// Embed `device` values offered by the card (anything else is left out of the URL).
pub const DEVICES: &[(&str, &str)] = &[("iphone15pro", "iPhone 15 Pro"), ("iphone15", "iPhone 15"), ("ipadair4thgeneration", "iPad Air"), ("pixel8", "Pixel 8"), ("pixel7", "Pixel 7")];

pub struct Appetize<'a> {
    pub http: &'a dyn Http,
    /// Reads the token from the vault (`vault.get_app(TOKEN)`), at request time only.
    pub key: &'a dyn Fn() -> Option<String>,
}

/// A publicKey as Appetize gives it: 1-64 of `A-Z a-z 0-9 _ -` (it goes into a path and a URL).
pub fn public_key_ok(k: &str) -> bool {
    !k.is_empty() && k.len() <= 64 && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Provider or curl text made safe to show: the token replaced (even if too short for the
/// vault's list), every stored secret redacted, one line, at most 300 characters.
pub fn clean(text: &str, key: &str) -> String {
    super::http::clean(text, key, TOKEN)
}

/// The message in an error body: its JSON `message`/`error`, else the body itself.
fn body_message(body: &str) -> String {
    let v: serde_json::Value = serde_json::from_str(body).unwrap_or_default();
    ["message", "error", "detail"]
        .iter()
        .find_map(|k| v.get(k).and_then(|m| m.as_str()).map(str::to_string))
        .unwrap_or_else(|| body.to_string())
}

/// An HTTP error status and body as a `PreviewError` (§6). The message is cleaned.
pub fn map_status(status: u16, body: &str, key: &str) -> PreviewError {
    let msg = clean(&body_message(body), key);
    let low = msg.to_lowercase();
    match status {
        401 | 403 => PreviewError::Auth,
        404 => PreviewError::NotFound(msg),
        402 | 429 => PreviewError::Quota(msg),
        400..=499 if ["quota", "minutes", "limit exceeded", "usage limit"].iter().any(|w| low.contains(w)) => PreviewError::Quota(msg),
        500..=599 => PreviewError::Offline,
        _ => PreviewError::Provider { status, msg },
    }
}

fn map_http(e: HttpError, key: &str) -> PreviewError {
    match e {
        HttpError::Offline(_) => PreviewError::Offline,
        HttpError::Timeout => PreviewError::Timeout,
        HttpError::Refused(m) => PreviewError::Refused(clean(&m, key)),
    }
}

/// `.apk` (Android) or `.app.zip` (an iOS simulator build).
pub fn platform_of(p: &Path) -> Option<&'static str> {
    let n = p.file_name()?.to_str()?.to_lowercase();
    if n.ends_with(".apk") && n.len() > 4 {
        Some("android")
    } else if n.ends_with(".app.zip") && n.len() > 8 {
        Some("ios")
    } else {
        None
    }
}

/// A checked upload copied from the handle that was checked into a fresh app-owned folder
/// under `stage_root`, so the file sent is the file checked: nothing can swap it (a link, a
/// junction, other bytes) between the check and curl opening it (the S5 follow-up). The
/// folder is removed when this is dropped.
pub struct Staged {
    dir: PathBuf,
    pub file: PathBuf,
    pub platform: &'static str,
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `check_upload`, then the copy (at most `UPLOAD_MAX` bytes) into `stage_root`.
pub fn stage_upload(p: &str, ws_root: &Path, app_dirs: &[PathBuf], stage_root: &Path) -> Result<Staged, PreviewError> {
    use std::io::Read;
    let (path, platform, c) = check_upload(p, ws_root, app_dirs)?;
    let fail = |e: std::io::Error| PreviewError::Refused(format!("can't stage the upload: {e}"));
    let dir = stage_root.join(format!("up-{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).map_err(fail)?;
    let staged = Staged { file: dir.join(path.file_name().unwrap_or_default()), dir, platform };
    let mut out = std::fs::File::create(&staged.file).map_err(fail)?;
    let n = std::io::copy(&mut c.file.take(UPLOAD_MAX + 1), &mut out).map_err(fail)?;
    if n > UPLOAD_MAX {
        return Err(PreviewError::Refused("can't upload that file: it is larger than 500 MB".into()));
    }
    Ok(staged)
}

/// The file an upload may send: `p` (absolute, or relative to `ws_root`) opened and checked
/// on its handle (`v1_media::open_attachment`: no link or junction, one hard link, final path
/// equal to the path, nothing in the app's own dirs), inside `ws_root`, `.apk`/`.app.zip`,
/// at most `UPLOAD_MAX`. Returns the path as given (`p`, joined to `ws_root` if relative;
/// the handle check made it equal its final path), the platform and the checked handle
/// (`stage_upload` copies from it).
pub fn check_upload(p: &str, ws_root: &Path, app_dirs: &[PathBuf]) -> Result<(PathBuf, &'static str, crate::api::v1_media::Checked), PreviewError> {
    let refuse = |why: &str| PreviewError::Refused(format!("can't upload that file: {why}"));
    let rel = Path::new(p.trim());
    if p.trim().is_empty() || rel.components().any(|c| matches!(c, std::path::Component::ParentDir)) {
        return Err(refuse("give a file inside the workspace folder, without .."));
    }
    let path = if rel.is_absolute() { rel.to_path_buf() } else { ws_root.join(rel) };
    let platform = platform_of(&path).ok_or_else(|| refuse("it must be an .apk or an .app.zip (a zipped iOS simulator .app)"))?;
    let c = crate::api::v1_media::open_attachment(&path, app_dirs, &[]).ok_or_else(|| refuse("not a plain file (missing, a link, or a junction on the way)"))?;
    let root = ws_root.canonicalize().map_err(|_| refuse("the workspace folder can't be read"))?;
    let root = crate::api::v1_media::plain_lower(&root.to_string_lossy());
    if !c.key.starts_with(&format!("{}\\", root.trim_end_matches('\\'))) {
        return Err(refuse("it is outside the workspace folder"));
    }
    if c.size > UPLOAD_MAX {
        return Err(refuse("it is larger than 500 MB"));
    }
    Ok((path, platform, c))
}

impl Appetize<'_> {
    fn key(&self) -> Result<String, PreviewError> {
        (self.key)().filter(|k| !k.is_empty()).ok_or(PreviewError::NeedsSetup)
    }

    fn call(&self, key: &str, req: Request) -> Result<Response, PreviewError> {
        let r = self.http.send(key, &req).map_err(|e| map_http(e, key))?;
        if (200..300).contains(&r.status) { Ok(r) } else { Err(map_status(r.status, &r.body, key)) }
    }

    /// Cheap and spends no minutes: lists the account's apps (`GET /apps`).
    pub fn health(&self) -> Health {
        let key = match self.key() {
            Ok(k) => k,
            Err(_) => return Health::NeedsSetup(format!("Add your Appetize API token ({TOKEN}) below")),
        };
        match self.call(&key, Request { path: "/apps".into(), timeout: T_SHORT, ..Default::default() }) {
            Ok(_) => Health::Ready,
            Err(PreviewError::Auth) => Health::AuthFailed,
            Err(PreviewError::Offline | PreviewError::Timeout) => Health::Offline,
            Err(PreviewError::Quota(m)) => Health::QuotaExhausted(m),
            Err(e) => Health::Unavailable(e.to_string()),
        }
    }

    /// Upload a checked file (`check_upload`): a new app, or a new version of `existing`.
    pub fn upload(&self, file: &Path, platform: &'static str, existing: Option<&str>) -> Result<BuildRef, PreviewError> {
        let path = match existing {
            Some(k) if public_key_ok(k) => format!("/apps/{k}"),
            Some(_) => return Err(PreviewError::Refused("the stored Appetize app key is malformed".into())),
            None => "/apps".into(),
        };
        let key = self.key()?;
        let req = Request { method: Method::Post, path, form: vec![("platform", platform.into())], file: Some(file.to_path_buf()), timeout: T_UPLOAD, ..Default::default() };
        let r = self.call(&key, req)?;
        let v: serde_json::Value = serde_json::from_str(&r.body).unwrap_or_default();
        let id = v.get("publicKey").and_then(|k| k.as_str()).filter(|k| public_key_ok(k));
        let id = id.ok_or_else(|| PreviewError::Provider { status: r.status, msg: "Appetize's reply had no usable publicKey".into() })?;
        Ok(BuildRef {
            provider: "appetize".into(),
            id: id.into(),
            platform: platform.into(),
            version: v.get("versionCode").and_then(|n| n.as_u64()).unwrap_or(0),
            uploaded_at: crate::store::now() as u64,
        })
    }

    pub fn delete(&self, public_key: &str) -> Result<(), PreviewError> {
        if !public_key_ok(public_key) {
            return Err(PreviewError::Refused("the stored Appetize app key is malformed".into()));
        }
        let key = self.key()?;
        self.call(&key, Request { method: Method::Delete, path: format!("/apps/{public_key}"), timeout: T_SHORT, ..Default::default() }).map(|_| ())
    }
}

/// The embed URL (§1b): `autoplay=false` (a session spends the user's minutes, so it starts
/// only on a click) unless `autoplay`, which only an agent's open with the user's opt-in sets
/// (`super::autoplay`, S6). `device` only from `DEVICES`.
pub fn embed_url(public_key: &str, device: &str, landscape: bool, autoplay: bool) -> Result<String, PreviewError> {
    if !public_key_ok(public_key) {
        return Err(PreviewError::Refused("the stored Appetize app key is malformed".into()));
    }
    let dev = DEVICES.iter().find(|(id, _)| *id == device).map(|(id, _)| format!("device={id}&")).unwrap_or_default();
    let o = if landscape { "landscape" } else { "portrait" };
    Ok(format!("{EMBED_BASE}{public_key}?{dev}scale=auto&orientation={o}&autoplay={autoplay}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::http::tests::{Fake, KEY};

    fn ok(status: u16, body: &str) -> Result<Response, HttpError> {
        Ok(Response { status, body: body.into(), ..Default::default() })
    }

    fn with<'a>(http: &'a Fake, key: &'a dyn Fn() -> Option<String>) -> Appetize<'a> {
        Appetize { http, key }
    }

    #[test]
    fn health_maps_each_answer_and_needs_a_token_first() {
        let none = || None;
        let fake = Fake::default();
        assert!(matches!(with(&fake, &none).health(), Health::NeedsSetup(_)));
        assert!(fake.sent.lock().unwrap().is_empty(), "no request without a token");
        let key = || Some(KEY.to_string());
        for (reply, want) in [
            (ok(200, "[]"), Health::Ready),
            (ok(401, "{\"message\":\"bad key\"}"), Health::AuthFailed),
            (ok(503, "down"), Health::Offline),
            (Err(HttpError::Offline("could not resolve host".into())), Health::Offline),
            (Err(HttpError::Timeout), Health::Offline),
            (ok(429, "{\"message\":\"usage limit reached\"}"), Health::QuotaExhausted("usage limit reached".into())),
        ] {
            let fake = Fake::default().reply(reply);
            assert_eq!(with(&fake, &key).health(), want);
            let sent = fake.sent.lock().unwrap();
            assert_eq!((sent[0].0.as_str(), sent[0].1.method, sent[0].1.path.as_str()), (KEY, Method::Get, "/apps"));
        }
    }

    /// The token, and any stored secret, echoed in an error body never reaches the error text.
    /// Mutation: map_status without `clean` and this fails.
    #[test]
    fn errors_are_redacted_before_any_text() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let key = || Some(KEY.to_string());
        let echo = format!("{{\"message\":\"invalid key {KEY} for app\"}}");
        for status in [400, 404, 402, 418] {
            let fake = Fake::default().reply(ok(status, &echo));
            let e = with(&fake, &key).delete("abc123").unwrap_err().to_string();
            assert!(!e.contains(KEY) && e.contains("[secret:APPETIZE_API_TOKEN]"), "{status}: {e}");
        }
        let fake = Fake::default().reply(Err(HttpError::Refused(format!("curl.exe: start: {KEY}"))));
        let e = with(&fake, &key).delete("abc123").unwrap_err().to_string();
        assert!(!e.contains(KEY), "{e}");
        assert!(clean(&"x".repeat(5000), KEY).chars().count() <= 300, "capped");
        assert!(!clean("a\nb", KEY).contains('\n'), "one line");
    }

    #[test]
    fn upload_creates_then_updates_with_a_fixed_request() {
        let key = || Some(KEY.to_string());
        let fake = Fake::default().reply(ok(200, "{\"publicKey\":\"pk_1\",\"versionCode\":1}")).reply(ok(200, "{\"publicKey\":\"pk_1\",\"versionCode\":2}"));
        let a = with(&fake, &key);
        let b = a.upload(Path::new("C:\\ws\\app.apk"), "android", None).unwrap();
        assert_eq!((b.id.as_str(), b.version, b.platform.as_str()), ("pk_1", 1, "android"));
        let b2 = a.upload(Path::new("C:\\ws\\app.apk"), "android", Some(&b.id)).unwrap();
        assert_eq!(b2.version, 2);
        let sent = fake.sent.lock().unwrap();
        assert_eq!(sent[0].1.path, "/apps");
        assert_eq!(sent[1].1.path, "/apps/pk_1");
        assert_eq!(sent[1].1.form, vec![("platform", "android".to_string())]);
        assert!(a.upload(Path::new("C:\\ws\\app.apk"), "android", Some("../x")).is_err());
        let bad = Fake::default().reply(ok(200, "{\"publicKey\":\"../evil\"}"));
        assert!(with(&bad, &key).upload(Path::new("C:\\ws\\app.apk"), "android", None).is_err(), "a reply's key is checked too");
    }

    #[test]
    fn the_embed_url_autoplays_only_when_asked_and_takes_only_known_devices() {
        let u = embed_url("pk_1", "pixel8", false, false).unwrap();
        assert_eq!(u, "https://appetize.io/embed/pk_1?device=pixel8&scale=auto&orientation=portrait&autoplay=false");
        let u = embed_url("pk_1", "x&autoplay=true", true, false).unwrap();
        assert_eq!(u, "https://appetize.io/embed/pk_1?scale=auto&orientation=landscape&autoplay=false");
        let u = embed_url("pk_1", "", false, true).unwrap();
        assert_eq!(u, "https://appetize.io/embed/pk_1?scale=auto&orientation=portrait&autoplay=true");
        assert!(embed_url("pk/../x", "", false, false).is_err());
    }

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orch-appetize-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.canonicalize().unwrap()
    }

    /// Only a plain file inside the workspace: `..`, an absolute path outside, a junction
    /// pointing outside, a hard link, a wrong extension, the app's own dirs are all refused
    /// before any request. Mutation: skip the inside-the-workspace check and this fails.
    #[test]
    fn an_upload_path_must_be_a_plain_file_inside_the_workspace() {
        let root = scratch("up");
        let (ws, out) = (root.join("ws"), root.join("outside"));
        std::fs::create_dir_all(ws.join("build")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(ws.join("build").join("app.apk"), b"apk").unwrap();
        std::fs::write(ws.join("build").join("Sim.app.zip"), b"zip").unwrap();
        std::fs::write(ws.join("notes.txt"), b"x").unwrap();
        std::fs::write(out.join("secret.apk"), b"x").unwrap();
        let none: Vec<PathBuf> = vec![];
        assert_eq!(check_upload("build/app.apk", &ws, &none).unwrap().1, "android");
        assert_eq!(check_upload(&ws.join("build").join("Sim.app.zip").to_string_lossy(), &ws, &none).unwrap().1, "ios");
        for bad in ["../outside/secret.apk".to_string(), "build/../../outside/secret.apk".into(), out.join("secret.apk").to_string_lossy().into_owned(),
            "notes.txt".into(), "build/missing.apk".into(), String::new()]
        {
            assert!(check_upload(&bad, &ws, &none).is_err(), "{bad:?} is refused");
        }
        // A junction inside the workspace pointing outside.
        let j = ws.join("link");
        use std::os::windows::process::CommandExt;
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&j).arg(&out).creation_flags(0x0800_0000).output().is_ok_and(|o| o.status.success());
        assert!(made, "junction made");
        assert!(check_upload("link/secret.apk", &ws, &none).is_err(), "through a junction");
        // A hard link to an outside file.
        std::fs::hard_link(out.join("secret.apk"), ws.join("hl.apk")).unwrap();
        assert!(check_upload("hl.apk", &ws, &none).is_err(), "a second hard link");
        // The app's own data dir, even inside the workspace.
        assert!(check_upload("build/app.apk", &ws, std::slice::from_ref(&ws.join("build"))).is_err(), "inside the app's dirs");
        let _ = std::fs::remove_dir(&j);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The S5 follow-up (TOCTOU): what's uploaded is a copy, made from the handle that was
    /// checked, in an app-owned folder. Swapping the workspace file afterwards (other bytes,
    /// or a junction to an outside folder) doesn't change what curl sends; the copy goes when
    /// the stage is dropped; a refused path stages nothing. Mutation: return the workspace
    /// path instead of the copy and this fails.
    #[test]
    fn an_upload_is_staged_from_the_checked_handle() {
        let root = scratch("stage");
        let (ws, out, stage) = (root.join("ws"), root.join("outside"), root.join("app-data").join("preview-upload"));
        std::fs::create_dir_all(ws.join("build")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(ws.join("build").join("app.apk"), b"checked bytes").unwrap();
        std::fs::write(out.join("app.apk"), b"outside secret").unwrap();
        let none: Vec<PathBuf> = vec![];
        let s = stage_upload("build/app.apk", &ws, &none, &stage).unwrap();
        assert_eq!(s.platform, "android");
        assert!(s.file.starts_with(&stage) && s.file.file_name().unwrap() == "app.apk", "{}", s.file.display());
        // The workspace copy is swapped: first other bytes, then a junction to outside.
        std::fs::write(ws.join("build").join("app.apk"), b"swapped").unwrap();
        std::fs::remove_dir_all(ws.join("build")).unwrap();
        use std::os::windows::process::CommandExt;
        let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(ws.join("build")).arg(&out).creation_flags(0x0800_0000).output().is_ok_and(|o| o.status.success());
        assert!(made, "junction made");
        assert_eq!(std::fs::read(&s.file).unwrap(), b"checked bytes", "the upload sends what was checked");
        let dir = s.file.parent().unwrap().to_path_buf();
        drop(s);
        assert!(!dir.exists(), "the stage is removed when dropped");
        assert!(stage_upload("build/app.apk", &ws, &none, &stage).is_err(), "through the junction now");
        assert_eq!(std::fs::read_dir(&stage).map(|d| d.count()).unwrap_or(0), 0, "a refused path stages nothing");
        let _ = std::fs::remove_dir(ws.join("build"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
