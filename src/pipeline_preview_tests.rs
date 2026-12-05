//! P9 preview endpoint: every refusal, the happy paths, the size cap. Nothing here shows on
//! screen; the one child process (`mklink /J`) runs with no window.

use super::*;
use serde_json::{json, Value};

/// Scratch folders are deleted on drop (review-pipe-b LOW-3).
fn tmp(tag: &str) -> crate::pipeline::tests::Tmp {
    crate::pipeline::tests::tmp(&format!("preview-{tag}"))
}

fn put(ws: &Path, rel: &str, bytes: &[u8]) {
    let p = ws.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, bytes).unwrap();
}

/// Pipeline `shorts` in `ws`: item `ep-1`, stage `script` listing `outputs`, optional root.
fn manifest(ws: &Path, root: Option<&str>, outputs: &[&str]) {
    let mut m = json!({
        "schema": crate::pipeline::SCHEMA, "id": "shorts", "title": "Shorts",
        "stages": [{"id": "script", "label": "Script", "kinds": ["text"]}],
        "items": [{"id": "ep-1", "title": "One", "stages": {"script": {"status": "review", "outputs": outputs,
            "choices": [{"id": "a", "label": "A", "path": "choice.mp3"}],
            "check": {"result": "pass", "evidence": "report.txt"}}}}]
    });
    if let Some(r) = root {
        m["root"] = json!(r);
    }
    put(ws, ".orchestrator/pipelines/shorts.json", m.to_string().as_bytes());
}

fn junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target)
        .creation_flags(0x0800_0000).output().unwrap();
    assert!(made.status.success(), "mklink /J: {}", String::from_utf8_lossy(&made.stderr));
}

fn get(ws: &Path, item: &str, stage: &str, path: &str) -> Response {
    serve(&Media::default(), ws, "shorts", item, stage, path, &[], &[], None, false)
}

fn code(ws: &Path, path: &str) -> u16 {
    get(ws, "ep-1", "script", path).status().as_u16()
}

async fn body(r: Response) -> Vec<u8> {
    axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap().to_vec()
}

#[tokio::test]
async fn serves_listed_text_image_and_audio_with_checked_types_and_nosniff() {
    let ws = tmp("ok");
    put(&ws, "items/v1.md", b"# <script>alert(1)</script>");
    put(&ws, "items/cover.png", b"\x89PNG fake");
    put(&ws, "choice.mp3", b"ID3 fake audio");
    put(&ws, "report.txt", b"all good");
    manifest(&ws, None, &["items/v1.md", "items\\cover.png"]);
    let r = code(&ws, "items/v1.md");
    assert_eq!(r, 200);
    let r = get(&ws, "ep-1", "script", "items/v1.md");
    assert_eq!(r.headers()[header::CONTENT_TYPE], "text/plain; charset=utf-8", "markdown is served as text, never HTML");
    assert_eq!(r.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(r.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().starts_with("sandbox"));
    assert_eq!(body(r).await, b"# <script>alert(1)</script>");
    let r = get(&ws, "ep-1", "script", "items\\cover.png");
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_TYPE].to_str().unwrap()), (200, "image/png"));
    let r = get(&ws, "ep-1", "script", "choice.mp3");
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_TYPE].to_str().unwrap()), (206, "audio/mpeg"), "a choice's file, in a range");
    assert_eq!(r.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert_eq!(code(&ws, "report.txt"), 200, "the check's evidence");
}

#[test]
fn serves_under_root() {
    let ws = tmp("root");
    put(&ws, "studio/items/a.png", b"png");
    manifest(&ws, Some("studio"), &["items/a.png"]);
    assert_eq!(code(&ws, "items/a.png"), 200);
}

#[test]
fn refuses_a_path_the_stage_does_not_list() {
    let ws = tmp("unlisted");
    put(&ws, "items/listed.png", b"png");
    put(&ws, "items/secret.png", b"png");
    manifest(&ws, None, &["items/listed.png"]);
    assert_eq!(code(&ws, "items/listed.png"), 200);
    assert_eq!(code(&ws, "items/secret.png"), 404, "on disk, under the workspace, but not listed");
    assert_eq!(code(&ws, "items/LISTED.png"), 404, "listed means byte for byte");
    assert_eq!(get(&ws, "ep-2", "script", "items/listed.png").status(), 404, "another item");
    assert_eq!(get(&ws, "ep-1", "voice", "items/listed.png").status(), 404, "another stage");
    assert_eq!(serve(&Media::default(), &ws, "other", "ep-1", "script", "items/listed.png", &[], &[], None, false).status(), 404, "another pipeline");
}

#[test]
fn refuses_another_workspaces_pipeline() {
    let (a, b) = (tmp("ws-a"), tmp("ws-b"));
    put(&b, "items/x.png", b"png");
    manifest(&b, None, &["items/x.png"]);
    assert_eq!(code(&b, "items/x.png"), 200);
    assert_eq!(code(&a, "items/x.png"), 404, "the window's workspace has no such pipeline");
    put(&a, "items/x.png", b"png");
    assert_eq!(code(&a, "items/x.png"), 404, "a same-named file in the window's workspace isn't listed by any of its pipelines");
}

#[test]
fn refuses_bad_path_forms() {
    for p in ["\\\\?\\C:\\x.png", "//server/share/x.png", "\\\\server\\share\\x.png", "C:\\x.png", "c:x.png", "x.png:secret",
              "../x.png", "a/../../x.png", "a/.. /x.png", "/x.png", "\\x.png", "LONGNA~1/x.png", "LONGNAME/X~1.PNG",
              "a/x.png.", "a/x.png ", "dir./x.png", "dir /x.png", "a\u{7}/x.png", ""] {
        assert!(!plain_path(p), "{p:?} must be refused");
    }
    for p in ["a/x.png", "a\\b\\x.png", "./a/x.png", "a~b/x.png", "x~.png"] {
        assert!(plain_path(p), "{p:?} is plain");
    }
    // Forms check_path lets into a manifest: listed, the real file there, still refused.
    let ws = tmp("forms");
    put(&ws, "items/x.png", b"png");
    std::fs::create_dir_all(ws.join("longdirectoryname")).unwrap();
    put(&ws, "longdirectoryname/y.png", b"png");
    let forms = ["items/x.png.", "items/x.png ", "items./x.png", "LONGDI~1/y.png"];
    manifest(&ws, None, &forms);
    for f in forms {
        assert_eq!(code(&ws, f), 404, "{f:?}");
    }
    // A form check_path refuses makes the manifest invalid: nothing of it is served.
    manifest(&ws, None, &["items/x.png", "x.png:ads"]);
    assert_eq!(code(&ws, "items/x.png"), 404, "a manifest with errors serves nothing");
}

/// review-pipe-a LOW-4: device names open a device, not a file.
#[test]
fn refuses_windows_device_names() {
    for p in ["CON", "con.png", "items/NUL.txt", "aux.md", "Prn.json", "items/COM1.mp3", "lpt9.png", "com¹.png", "CONIN$", "conout$.txt", "nul .png"] {
        assert!(!plain_path(p), "{p:?} must be refused");
    }
    for p in ["console.png", "items/null.txt", "com10.png", "lpt.png", "icon.png", "auxiliary.md"] {
        assert!(plain_path(p), "{p:?} is a plain name");
    }
    let ws = tmp("devices");
    put(&ws, "items/ok.txt", b"ok");
    manifest(&ws, None, &["items/ok.txt", "items/nul.txt", "CON.png", "studio/com1.mp3"]);
    assert_eq!(code(&ws, "items/ok.txt"), 200);
    for p in ["items/nul.txt", "CON.png", "studio/com1.mp3"] {
        assert_eq!(code(&ws, p), 404, "{p}");
    }
    manifest(&ws, Some("aux"), &["items/ok.txt"]);
    assert_eq!(code(&ws, "items/ok.txt"), 404, "a device name as root");
}

/// review-pipe-a LOW-4: the app's own folder is never previewed (the manifest itself, the
/// task files), by path or through `root`.
#[test]
fn refuses_the_apps_own_folder() {
    let ws = tmp("appdir");
    put(&ws, ".orchestrator/notes.txt", b"app data");
    manifest(&ws, None, &[".orchestrator/pipelines/shorts.json", ".Orchestrator/notes.txt", "./.orchestrator/notes.txt"]);
    for p in [".orchestrator/pipelines/shorts.json", ".Orchestrator/notes.txt", "./.orchestrator/notes.txt"] {
        assert_eq!(code(&ws, p), 404, "{p}");
    }
    manifest(&ws, Some(".orchestrator"), &["notes.txt"]);
    assert_eq!(code(&ws, "notes.txt"), 404, "root is the app's folder");
}

#[test]
fn refuses_types_outside_the_allowlist() {
    let ws = tmp("types");
    let names = ["a.html", "a.htm", "a.svg", "a.pdf", "a.exe", "a.js", "a", "a.PNG.exe"];
    for n in names {
        put(&ws, n, b"<html><script>alert(1)</script></html>");
    }
    manifest(&ws, None, &names);
    for n in names {
        assert_eq!(code(&ws, n), 404, "{n}");
    }
}

#[test]
fn refuses_junctions_and_symlinks() {
    let ws = tmp("links");
    let outside = tmp("links-outside");
    put(&outside, "x.png", b"png");
    put(&ws, "real/y.png", b"png");
    junction(&ws.join("jout"), &outside);
    junction(&ws.join("jin"), &ws.join("real"));
    manifest(&ws, None, &["jout/x.png", "jin/y.png", "real/y.png", "lnk.png"]);
    assert_eq!(code(&ws, "real/y.png"), 200);
    assert_eq!(code(&ws, "jout/x.png"), 404, "a junction out of the workspace");
    assert_eq!(code(&ws, "jin/y.png"), 404, "a junction inside it, too");
    // A file symlink needs a privilege (developer mode or admin); test it where it exists.
    if std::os::windows::fs::symlink_file(ws.join("real/y.png"), ws.join("lnk.png")).is_ok() {
        assert_eq!(code(&ws, "lnk.png"), 404, "a file symlink");
    }
    // root itself a junction out of the workspace.
    let ws2 = tmp("links-root");
    junction(&ws2.join("studio"), &outside);
    manifest(&ws2, Some("studio"), &["x.png"]);
    assert_eq!(code(&ws2, "x.png"), 404, "root is a junction");
}

#[test]
fn refuses_either_name_of_a_hard_linked_file() {
    let ws = tmp("hardlink");
    put(&ws, "items/a.png", b"png");
    std::fs::hard_link(ws.join("items/a.png"), ws.join("items/b.png")).unwrap();
    put(&ws, "items/c.png", b"png");
    manifest(&ws, None, &["items/a.png", "items/b.png", "items/c.png"]);
    assert_eq!(code(&ws, "items/c.png"), 200);
    assert_eq!(code(&ws, "items/a.png"), 404);
    assert_eq!(code(&ws, "items/b.png"), 404);
}

#[test]
fn caps_the_size_of_text_and_images() {
    let ws = tmp("cap");
    put(&ws, "max.txt", &vec![b'a'; TEXT_MAX as usize]);
    put(&ws, "over.txt", &vec![b'a'; TEXT_MAX as usize + 1]);
    manifest(&ws, None, &["max.txt", "over.txt"]);
    assert_eq!(code(&ws, "max.txt"), 200);
    assert_eq!(code(&ws, "over.txt"), 413);
}

#[test]
fn within_is_strictly_inside_the_base() {
    assert!(within(r"c:\ws", r"c:\ws\a.png"));
    assert!(within(r"c:\ws\studio", r"c:\ws\studio\a\b.png"));
    assert!(!within(r"c:\ws", r"c:\ws"), "the base itself");
    assert!(!within(r"c:\ws", r"c:\ws\"), "the base with a separator");
    assert!(!within(r"c:\ws", r"c:\ws2\a.png"), "a sibling sharing the prefix");
    assert!(!within(r"c:\ws", r"c:\other\a.png"));
    assert!(!within("", r"c:\a.png"), "an unknown base");
}

#[test]
fn listed_covers_outputs_choices_and_evidence() {
    let st: crate::pipeline::StageState = serde_json::from_value::<Value>(json!({"status": "review", "outputs": ["o.md"],
        "choices": [{"id": "a", "path": "c.mp3"}, {"id": "b"}], "check": {"result": "pass", "evidence": "e.txt"}}))
        .and_then(serde_json::from_value).unwrap();
    assert_eq!(listed(&st).collect::<Vec<_>>(), ["o.md", "c.mp3", "e.txt"]);
}

/// review-pipe-b LOW-4: the route itself, over HTTP, passes the app's real data/config and
/// media dirs. Here the app's data folder is inside the workspace: a file in it that a stage
/// lists is refused; a plain workspace file is served.
#[tokio::test]
async fn the_route_refuses_the_apps_data_folder_inside_the_workspace() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let root = tmp("route");
    let ws = root.join("ws");
    let data = ws.join("appdata");
    std::fs::create_dir_all(&data).unwrap();
    let wss = ws.to_string_lossy().to_string();
    let state = json!({"workspace": wss, "open_workspaces": [wss], "projects": {wss.clone(): {"paused": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    put(&ws, "out/ok.txt", b"plain");
    put(&ws, "appdata/secret.txt", b"app data");
    manifest(&ws, None, &["out/ok.txt", "appdata/secret.txt"]);
    let app = crate::app::App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data.clone() }, "t".repeat(40));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    app.port.store(port, std::sync::atomic::Ordering::Relaxed);
    let r = crate::web::router(app.clone(), true);
    tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
    let get_as = |path: &'static str, token: bool| async move {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let target = format!("/api/pipelines/shorts/file?item=ep-1&stage=script&path={path}");
        let tok = if token { format!("X-Orch-Token: {}\r\n", "t".repeat(40)) } else { String::new() };
        let req = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{tok}Connection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        (out.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0), out)
    };
    let get = |path: &'static str| get_as(path, true);
    // No token (no header, no `t=`): refused before any file check.
    let (c, out) = get_as("out/ok.txt", false).await;
    assert!(c == 401 || c == 403, "no token, no file: {out}");
    assert!(!out.ends_with("plain"), "{out}");
    let (c, out) = get("out/ok.txt").await;
    assert_eq!(c, 200, "{out}");
    assert!(out.ends_with("plain"), "{out}");
    let (c, out) = get("appdata/secret.txt").await;
    assert_eq!(c, 404, "the app's data folder is never served: {out}");
}

/// A real PNG (the thumbnailer decodes it).
fn png(ws: &Path, rel: &str) {
    let p = ws.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    image::RgbImage::from_fn(64, 48, |x, y| image::Rgb([x as u8, y as u8, 7])).save(p).unwrap();
}

/// `size=thumb` (wave-3 S0) and full size of the same request: (status, body) each.
async fn both(ws: &Path, path: &str, app_dirs: &[PathBuf]) -> [(u16, Vec<u8>); 2] {
    let mut out = [(0, vec![]), (0, vec![])];
    for (i, thumb) in [true, false].into_iter().enumerate() {
        let r = serve(&Media::default(), ws, "shorts", "ep-1", "script", path, app_dirs, &[], None, thumb);
        out[i] = (r.status().as_u16(), body(r).await);
    }
    out
}

/// Wave-3 S0: a thumbnail of a listed image is a JPEG made from the checked handle; full
/// size and other kinds are unchanged by `size=thumb`.
#[tokio::test]
async fn thumb_of_a_listed_image_is_a_jpeg() {
    let ws = tmp("thumb");
    png(&ws, "items/a.png");
    put(&ws, "items/v1.md", b"plain words");
    manifest(&ws, None, &["items/a.png", "items/v1.md"]);
    let r = serve(&Media::default(), &ws, "shorts", "ep-1", "script", "items/a.png", &[], &[], None, true);
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_TYPE].to_str().unwrap()), (200, "image/jpeg"));
    assert!(body(r).await.starts_with(&[0xFF, 0xD8, 0xFF]), "a JPEG");
    let r = get(&ws, "ep-1", "script", "items/a.png");
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_TYPE].to_str().unwrap()), (200, "image/png"));
    assert!(body(r).await.starts_with(b"\x89PNG"), "full size is the file itself");
    let r = serve(&Media::default(), &ws, "shorts", "ep-1", "script", "items/v1.md", &[], &[], None, true);
    assert_eq!(r.headers()[header::CONTENT_TYPE], "text/plain; charset=utf-8", "other kinds ignore size=thumb");
    assert_eq!(body(r).await, b"plain words");
}

/// Wave-3 S0: a thumbnail is refused exactly where the full-size file is, with the same 404:
/// unlisted, `..`, through a junction, in the app's dirs or its `.orchestrator` folder.
#[tokio::test]
async fn thumb_refuses_what_full_size_refuses_with_the_same_404() {
    let ws = tmp("thumb-refuse");
    let outside = tmp("thumb-refuse-out");
    png(&ws, "items/a.png");
    png(&ws, "items/secret.png");
    png(&outside, "x.png");
    png(&ws, "appdata/x.png");
    png(&ws, ".orchestrator/x.png");
    junction(&ws.join("jout"), &outside);
    manifest(&ws, None, &["items/a.png", "jout/x.png", "appdata/x.png", ".orchestrator/x.png"]);
    let app_dirs = [ws.join("appdata")];
    assert_eq!(both(&ws, "items/a.png", &app_dirs).await.map(|(c, _)| c), [200, 200], "the listed image is served");
    let out = outside.file_name().unwrap().to_string_lossy().to_string();
    for p in ["items/secret.png".to_string(), format!("../{out}/x.png"), "items/../items/secret.png".into(), "jout/x.png".into(),
              "appdata/x.png".into(), ".orchestrator/x.png".into()] {
        let [t, f] = both(&ws, &p, &app_dirs).await;
        assert_eq!(f.0, 404, "{p}: full size is refused");
        assert_eq!(t.0, f.0, "{p}: the thumbnail is the same 404");
        assert!(t.1 == f.1, "{p}: and the same body");
    }
}

/// Wave-3 S0: an image over `IMAGE_MAX` is refused (413) before any decoding, as at full size.
#[test]
fn thumb_keeps_the_image_size_cap() {
    let ws = tmp("thumb-cap");
    put(&ws, "big.png", &vec![0u8; IMAGE_MAX as usize + 1]);
    manifest(&ws, None, &["big.png"]);
    for thumb in [true, false] {
        let r = serve(&Media::default(), &ws, "shorts", "ep-1", "script", "big.png", &[], &[], None, thumb);
        assert_eq!(r.status().as_u16(), 413, "thumb {thumb}");
    }
}

/// P11: the board fetches a cover through `pipeline_file` with the stage that lists it; the
/// same path asked under another stage of the same item (one that doesn't list it) is the
/// same 404, thumbnail or full size, even though the item names it as its cover.
#[tokio::test]
async fn a_cover_is_served_only_through_the_stage_that_lists_it() {
    let ws = tmp("cover");
    png(&ws, "items/a.png");
    put(&ws, "items/v1.md", b"words");
    put(&ws, ".orchestrator/pipelines/shorts.json", json!({
        "schema": crate::pipeline::SCHEMA, "id": "shorts",
        "stages": [{"id": "script"}, {"id": "art"}],
        "items": [{"id": "ep-1", "cover": "items/a.png", "stages": {
            "script": {"status": "done", "outputs": ["items/v1.md"]},
            "art": {"status": "review", "outputs": ["items/a.png"]}}}]
    }).to_string().as_bytes());
    let p = crate::pipeline::load(&ws, "shorts").unwrap();
    assert_eq!(p.manifest.unwrap().items[0].cover.as_deref(), Some("items/a.png"), "a listed cover is kept");
    let r = serve(&Media::default(), &ws, "shorts", "ep-1", "art", "items/a.png", &[], &[], None, true);
    assert_eq!((r.status().as_u16(), r.headers()[header::CONTENT_TYPE].to_str().unwrap()), (200, "image/jpeg"), "through its stage, as a thumbnail");
    for (stage, thumb) in [("script", true), ("script", false), ("", true), ("nope", true)] {
        let r = serve(&Media::default(), &ws, "shorts", "ep-1", stage, "items/a.png", &[], &[], None, thumb);
        assert_eq!(r.status().as_u16(), 404, "{stage:?} (thumb {thumb}) doesn't list the cover");
    }
}
