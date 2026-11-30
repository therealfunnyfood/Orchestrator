//! 0.7.2b media (docs/api-design.md "Media: fetch and upload", "Tests (0.7.2b)"): an id
//! resolves only through the transcript, the file is checked on its handle (junction,
//! second hard link, data-dir file, wrong type: 404), `full` comes in ranges of at most
//! 768 KiB (queue attachments too), SVG is never inline, `thumb` on a PDF is 415, and an
//! upload attaches only for its own client and workspace. Live server over real TCP; the
//! one child process (`mklink /J`) runs with no window; nothing shows on screen.

use super::intents::chat_parts;
use super::v1_intent_tests::{intent, j, setup};
use super::v1_media::{RANGE_MAX, UPLOADS_UNATTACHED_MAX, UPLOAD_DAY_MAX, UPLOAD_MAX};
use super::v1_tests::{C, T};
use base64::Engine;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

/// A request-auth request, retried while the write rate limit (not a route's own 429)
/// refuses it.
async fn paced(t: &T, c: &C, m: &str, path: &str, body: &str) -> (u16, Value) {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let (code, _, b) = t.req(c, m, path, body, "").await;
        let v = if b.is_empty() { json!({}) } else { j(&b) };
        if code != 429 || !v["message"].as_str().unwrap_or("").starts_with("too many requests") || std::time::Instant::now() > end {
            return (code, v);
        }
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    }
}

fn png(path: &Path, w: u32, h: u32) {
    image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 7])).save(path).unwrap();
}

/// Bytes that vary (each offset is identifiable), all ASCII.
fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| b'a' + ((i * 7 + i / 977) % 26) as u8).collect()
}

/// Record that an agent showed `path`; its mid.
fn show(t: &T, path: &Path, caption: &str) -> u64 {
    let key = crate::app::orch_key(&t.a.0);
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    t.app.hub.emit(&key, json!({"kind": "media", "path": path.to_string_lossy(), "ext": ext, "size": size, "caption": caption}));
    t.app.hub.page(&key, None, None, 1).latest
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
}

/// A folder for test files outside the app's data dir (the test app keeps its workspaces
/// inside it, which production never does), removed when dropped.
struct Files(PathBuf);

impl Files {
    fn new(name: &str) -> Files {
        let d = std::env::temp_dir().join(format!("orch-media-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Files(d)
    }
}

impl Drop for Files {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn media_url(t: &T, id: &str, q: &str) -> String {
    format!("/api/v1/workspaces/{}/threads/orchestrator/media/{id}{q}", t.a.1)
}

/// The ids resolve only through the stored transcript, and every file is checked on its
/// handle. Mutation-checked: dropping the link-count check, the final-path check or the
/// data-dir check fails this.
#[tokio::test]
async fn media_ids_resolve_only_through_the_transcript_and_files_are_checked_on_the_handle() {
    let (t, c) = setup("b2-media-ids").await;
    let files = Files::new("ids");
    let dir = files.0.clone();
    std::fs::create_dir_all(dir.join("real")).unwrap();
    let ok_png = dir.join("chart.png");
    png(&ok_png, 900, 300);
    let ok = show(&t, &ok_png, "a chart");
    // A file reached through a junction.
    png(&dir.join("real").join("inner.png"), 20, 20);
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"]).arg(dir.join("jx")).arg(dir.join("real"))
        .creation_flags_no_window().output().unwrap();
    assert!(made.status.success(), "mklink /J: {}", String::from_utf8_lossy(&made.stderr));
    let junction = show(&t, &dir.join("jx").join("inner.png"), "");
    // A file with a second hard link (either name).
    png(&dir.join("hl_a.png"), 20, 20);
    std::fs::hard_link(dir.join("hl_a.png"), dir.join("hl_b.png")).unwrap();
    let (hl_a, hl_b) = (show(&t, &dir.join("hl_a.png"), ""), show(&t, &dir.join("hl_b.png"), ""));
    // The app's data dir: its root is refused, its media folder isn't.
    let data = t.app.paths.data_dir.clone();
    png(&data.join("x.png"), 20, 20);
    let data_root = show(&t, &data.join("x.png"), "");
    png(&t.app.hub.media_dir.join("pasted.png"), 20, 20);
    let own = show(&t, &t.app.hub.media_dir.join("pasted.png"), "");
    // Not a media type, a relative path, a file that's gone.
    std::fs::write(dir.join("notes.txt"), "hello").unwrap();
    let txt = show(&t, &dir.join("notes.txt"), "");
    let key = crate::app::orch_key(&t.a.0);
    t.app.hub.emit(&key, json!({"kind": "media", "path": "pics/chart.png", "ext": "png", "size": 1, "caption": ""}));
    let rel = t.app.hub.page(&key, None, None, 1).latest;
    let gone = show(&t, &dir.join("gone.png"), "");
    t.app.hub.emit(&key, json!({"kind": "text", "text": "a reply with no media"}));
    let text = t.app.hub.page(&key, None, None, 1).latest;
    // A symlink, where this account may make one (Developer Mode or admin).
    let symlink = std::os::windows::fs::symlink_file(&ok_png, dir.join("link.png")).ok().map(|_| show(&t, &dir.join("link.png"), ""));

    // The listed message says its media; the caption is tainted.
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/threads/orchestrator/messages?after={}", t.a.1, ok - 1), "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let m = v["messages"].as_array().unwrap().iter().find(|m| m["mid"] == ok).unwrap().clone();
    let media = &m["media"][0];
    assert_eq!((media["id"].as_str(), media["ext"].as_str(), media["caption"].as_str()), (Some(ok.to_string().as_str()), Some("png"), Some("a chart")), "{m}");
    assert_eq!(media["size"].as_u64(), Some(std::fs::metadata(&ok_png).unwrap().len()));
    assert!(media["tainted"].as_array().unwrap().contains(&json!("caption")), "{media}");
    let t_msg = v["messages"].as_array().unwrap().iter().find(|m| m["mid"] == text).unwrap();
    assert!(t_msg.get("media").is_none(), "a message with no media lists none");

    // Served: the thumbnail is a JPEG of at most 512 px; the app's own media folder is fine.
    let (code, head, body) = t.req_bytes(&c, "GET", &media_url(&t, &ok.to_string(), "?size=thumb"), "").await;
    assert_eq!((code, header(&head, "content-type")), (200, Some("image/jpeg")), "{head}");
    let img = image::load_from_memory(&body).unwrap();
    assert!(img.width() <= 512 && img.height() <= 512 && img.width() == 512, "{}x{}", img.width(), img.height());
    let (code, _, body) = t.req_bytes(&c, "GET", &media_url(&t, &own.to_string(), ""), "").await;
    assert_eq!((code, body), (206, std::fs::read(t.app.hub.media_dir.join("pasted.png")).unwrap()));

    // Refused, each with the same 404.
    let mut cases: Vec<(String, &str)> = vec![
        (junction.to_string(), "a file through a junction"),
        (hl_a.to_string(), "a file with a second hard link"),
        (hl_b.to_string(), "the other name of it"),
        (data_root.to_string(), "a file in the data dir"),
        (txt.to_string(), "not a media type"),
        (rel.to_string(), "a relative path"),
        (gone.to_string(), "a file that's gone"),
        (text.to_string(), "a message with no media"),
        (format!("{ok}.1"), "an attachment of a message with none"),
        ("abc".into(), "a crafted id"),
        ("0".into(), "mid 0"),
        (format!("{ok}.0"), "attachment 0"),
        (format!("{ok}.1.1"), "two dots"),
        (format!("{ok}%2E%2E"), "dots"),
        ("C%3A%5Cx.png".into(), "an absolute path"),
        (format!("{}", ok + 1000), "a mid past the end"),
    ];
    if let Some(s) = symlink {
        cases.push((s.to_string(), "a symlink"));
    }
    for (id, what) in &cases {
        let (code, _, b) = t.req(&c, "GET", &media_url(&t, id, ""), "", "").await;
        assert_eq!((code, j(&b)["error"].as_str()), (404, Some("no_media")), "{what} ({id}): {b}");
    }
    for p in ["../../x.png", "..%2F..%2Fx.png"] {
        let (code, _, b) = t.req(&c, "GET", &media_url(&t, p, ""), "", "").await;
        assert_eq!(code, 404, "{p}: {b}");
    }
    eprintln!("symlink case {}", if symlink.is_some() { "ran" } else { "skipped: this account can't make symlinks" });
    // A stale epoch.
    let (code, _, b) = t.req(&c, "GET", &media_url(&t, &ok.to_string(), "?epoch=00000000"), "", "").await;
    assert_eq!((code, j(&b)["error"].as_str()), (409, Some("epoch_changed")), "{b}");
    let (code, _, _) = t.req(&c, "GET", &media_url(&t, &ok.to_string(), "?size=big"), "", "").await;
    assert_eq!(code, 400);
}

/// `full` is served in one range of at most 768 KiB (no `Range`: the first 768 KiB, as a
/// 206), with the file's SHA-256 as its ETag; a bad range is 416; SVG is an attachment;
/// `thumb` on a PDF is 415; over 200 MB is 413. A queue item's attachment uses the same
/// ranges.
#[tokio::test]
async fn media_full_comes_in_ranges_of_at_most_768_kib() {
    let (t, c) = setup("b2-media-ranges").await;
    let files = Files::new("ranges");
    let dir = files.0.clone();
    let data = pattern(2 * 1024 * 1024 + 333);
    let n = data.len() as u64;
    std::fs::write(dir.join("clip.mp4"), &data).unwrap();
    let clip = show(&t, &dir.join("clip.mp4"), "");
    let url = media_url(&t, &clip.to_string(), "?size=full");
    let sha = crate::phone::sha256_hex_bytes(&data);
    let cap = RANGE_MAX as usize;
    let (code, head, body) = t.req_bytes(&c, "GET", &url, "").await;
    assert_eq!(code, 206, "{head}");
    assert_eq!(body, data[..cap].to_vec(), "no Range: the first 768 KiB");
    assert_eq!(header(&head, "content-range"), Some(format!("bytes 0-{}/{n}", cap - 1).as_str()));
    assert_eq!(header(&head, "etag"), Some(format!("\"{sha}\"").as_str()));
    assert_eq!(header(&head, "content-type"), Some("video/mp4"));
    for (range, from, len) in [
        ("bytes=100-1999999", 100usize, cap),
        ("bytes=100-199", 100, 100),
        (&*format!("bytes={}-", n - 152), (n - 152) as usize, 152),
        ("bytes=-10", (n - 10) as usize, 10),
        (&*format!("bytes=0-{}", n * 2), 0, cap),
    ] {
        let (code, head, body) = t.req_bytes(&c, "GET", &url, &format!("Range: {range}\r\n")).await;
        assert_eq!((code, body.len()), (206, len), "{range}: {head}");
        assert_eq!(body, data[from..from + len].to_vec(), "{range}");
        assert_eq!(header(&head, "content-range"), Some(format!("bytes {from}-{}/{n}", from + len - 1).as_str()), "{range}");
    }
    for range in [format!("bytes={}-", n), "bytes=0-1,5-6".into(), "bytes=9-3".into(), "items=0-1".into(), "bytes=-0".into(), "bytes=-".into()] {
        let (code, head, _) = t.req_bytes(&c, "GET", &url, &format!("Range: {range}\r\n")).await;
        assert_eq!((code, header(&head, "content-range")), (416, Some(format!("bytes */{n}").as_str())), "{range}");
    }
    // SVG: never inline.
    std::fs::write(dir.join("logo.svg"), "<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>").unwrap();
    let svg = show(&t, &dir.join("logo.svg"), "");
    let (code, head, _) = t.req_bytes(&c, "GET", &media_url(&t, &svg.to_string(), ""), "").await;
    assert_eq!((code, header(&head, "content-type"), header(&head, "content-disposition")), (206, Some("application/octet-stream"), Some("attachment")), "{head}");
    // No thumbnail of a PDF; over 200 MB isn't served.
    std::fs::write(dir.join("doc.pdf"), "%PDF-1.4\n%%EOF\n").unwrap();
    let pdf = show(&t, &dir.join("doc.pdf"), "");
    let (code, _, b) = t.req(&c, "GET", &media_url(&t, &pdf.to_string(), "?size=thumb"), "", "").await;
    assert_eq!((code, j(&b)["error"].as_str()), (415, Some("no_thumbnail")), "{b}");
    let huge = std::fs::File::create(dir.join("huge.mp4")).unwrap();
    huge.set_len(super::v1_media::MEDIA_FILE_MAX + 1).unwrap();
    drop(huge);
    let big = show(&t, &dir.join("huge.mp4"), "");
    let (code, _, b) = t.req(&c, "GET", &media_url(&t, &big.to_string(), ""), "", "").await;
    assert_eq!((code, j(&b)["error"].as_str()), (413, Some("too_large")), "{b}");
    // A queue item's attachment, `full`: the same ranges.
    let att = dir.join("scan.pdf");
    std::fs::write(&att, &data).unwrap();
    let out = t.app.queue_add(&crate::app::orch_key(&t.a.0), &json!({"type": "post_pin", "line": "C", "summary": "s", "payload": "p", "risk": "low",
        "tldr": "s", "recommend": "approve", "why": "w"}), vec![att.to_string_lossy().to_string()]).unwrap();
    let item = out.split_whitespace().nth(1).unwrap().to_string();
    let aurl = format!("/api/v1/workspaces/{}/queue/{item}/attachments/scan.pdf?size=full", t.a.1);
    let (code, head, body) = t.req_bytes(&c, "GET", &aurl, "").await;
    assert_eq!((code, body.len()), (206, cap), "{head}");
    let (code, _, body) = t.req_bytes(&c, "GET", &aurl, "Range: bytes=-5\r\n").await;
    assert_eq!((code, body), (206, data[data.len() - 5..].to_vec()));
}

/// review-072b2-s2b LOW 2: the handle shares write, so a file can shrink between the open
/// and the read. It is measured again on the handle: a range that now starts past the end
/// is 416 with the size now (the old code underflowed `end`: a debug panic, or a bogus
/// `bytes 10-9/100` on a 206), and one that runs past the end is cut there. Twin: a file
/// that didn't change is served as asked.
#[tokio::test]
async fn a_range_of_a_file_that_shrank_after_the_open_is_416_or_cut() {
    use super::v1_media::{open_checked, serve_range, Media};
    let files = Files::new("shrank");
    let p = files.0.join("clip.mp4");
    let data = pattern(100);
    let m = Media::default();
    // (size after the open, Range) -> (status, Content-Range, body).
    let cases: [(u64, Option<&str>, u16, &str, &[u8]); 5] = [
        (100, Some("bytes=10-20"), 206, "bytes 10-20/100", &data[10..21]),
        (0, None, 416, "bytes */0", b""),
        (10, Some("bytes=10-20"), 416, "bytes */10", b""),
        (4, Some("bytes=10-20"), 416, "bytes */4", b""),
        (15, Some("bytes=10-20"), 206, "bytes 10-14/15", &data[10..15]),
    ];
    for (now, range, code, cr, body) in cases {
        std::fs::write(&p, &data).unwrap();
        let c = open_checked(&p.to_string_lossy(), &[], &[]).unwrap_or_else(|e| panic!("open: {}", e.message));
        assert_eq!(c.size, 100);
        std::fs::OpenOptions::new().write(true).open(&p).unwrap().set_len(now).unwrap();
        let r = serve_range(&m, &c, range).unwrap_or_else(|e| panic!("{now} {range:?}: {}", e.message));
        let head = r.headers().get("content-range").and_then(|v| v.to_str().ok()).map(str::to_string);
        let status = r.status().as_u16();
        let got = axum::body::to_bytes(r.into_body(), usize::MAX).await.unwrap();
        assert_eq!((status, head.as_deref()), (code, Some(cr)), "shrank to {now}, {range:?}");
        if code == 206 {
            assert_eq!(&got[..], body, "shrank to {now}, {range:?}");
        } else {
            assert_eq!(j(&String::from_utf8_lossy(&got))["error"], "bad_range", "shrank to {now}, {range:?}");
        }
    }
}

/// review-072b2-s2b LOW 3: with the data and config dirs as two folders (as installed), a
/// picture an agent shows from the config dir is 404 `no_media`, and so is one in the data
/// dir; the twins, a picture outside the app's dirs and one in its media folder, are 206.
/// (Every other test app has one folder for both, so the config-dir refusal went untested.)
#[tokio::test]
async fn media_in_the_config_dir_is_refused_when_it_is_its_own_folder() {
    let t = super::v1_tests::serve_split("b2-media-config").await;
    let c = t.pair(45, &[(&t.a.1, &["read"])], false);
    let files = Files::new("config");
    let (data, config) = (t.app.paths.data_dir.clone(), t.app.paths.config_dir.clone());
    assert_ne!(data, config);
    assert!(!config.starts_with(&data) && !data.starts_with(&config), "neither dir is inside the other");
    std::fs::create_dir_all(&t.app.hub.media_dir).unwrap();
    let (in_config, in_data, outside, own) = (config.join("cfg.png"), data.join("dat.png"), files.0.join("ok.png"), t.app.hub.media_dir.join("pasted.png"));
    for p in [&in_config, &in_data, &outside, &own] {
        png(p, 8, 8);
    }
    let ids: Vec<u64> = [&in_config, &in_data, &outside, &own].iter().map(|p| show(&t, p, "")).collect();
    for (id, p) in [(ids[2], &outside), (ids[3], &own)] {
        let (code, _, body) = t.req_bytes(&c, "GET", &media_url(&t, &id.to_string(), ""), "").await;
        assert_eq!((code, body), (206, std::fs::read(p).unwrap()), "{}", p.display());
    }
    for (id, what) in [(ids[0], "a picture in the config dir"), (ids[1], "a picture in the data dir")] {
        for q in ["", "?size=thumb"] {
            let (code, _, b) = t.req(&c, "GET", &media_url(&t, &id.to_string(), q), "", "").await;
            assert_eq!((code, j(&b)["error"].as_str()), (404, Some("no_media")), "{what} {q}: {b}");
        }
    }
    let _ = std::fs::remove_dir_all(data.parent().unwrap());
}

/// review-072b2-s2b LOW 4 (the reviewer's probe RP6): thread names are global, so a thread
/// must be resolved inside the workspace of the path. A client with read on A and on B
/// can't fetch B's thread's media or message text through A's path (404 `no_thread`, full
/// and thumb); through B's own path both are served (the twins).
#[tokio::test]
async fn another_workspaces_thread_media_and_text_are_404_through_this_workspace() {
    let t = super::v1_tests::serve_split("b2-media-xws").await;
    let c = t.pair(46, &[(&t.a.1, &["read"]), (&t.b.1, &["read"])], false);
    let files = Files::new("xws");
    t.app.create_thread(&t.b.0, "worker", None, None, None, None).unwrap();
    let pic = files.0.join("b-only.png");
    png(&pic, 8, 8);
    t.app.hub.emit("worker", json!({"kind": "media", "path": pic.to_string_lossy(), "ext": "png", "size": std::fs::metadata(&pic).unwrap().len(), "caption": ""}));
    let media = t.app.hub.page("worker", None, None, 1).latest;
    let long = "workspace b's text. ".repeat(20_000);
    t.app.hub.emit("worker", json!({"kind": "text", "text": long}));
    let text = t.app.hub.page("worker", None, None, 1).latest;
    let base = |ws: &str| format!("/api/v1/workspaces/{ws}/threads/worker");
    // Through B's own path: served.
    let (code, _, body) = t.req_bytes(&c, "GET", &format!("{}/media/{media}", base(&t.b.1)), "").await;
    assert_eq!((code, body), (206, std::fs::read(&pic).unwrap()), "B's picture through B");
    let (code, _, b) = t.req(&c, "GET", &format!("{}/media/{media}?size=thumb", base(&t.b.1)), "", "").await;
    assert_eq!(code, 200, "B's thumbnail through B: {}", &b[..200.min(b.len())]);
    let (code, _, b) = t.req(&c, "GET", &format!("{}/messages/{text}/text", base(&t.b.1)), "", "").await;
    assert_eq!(code, 200, "B's text through B: {}", &b[..200.min(b.len())]);
    assert_eq!(j(&b)["total"].as_u64(), Some(long.len() as u64));
    // Through A's path: no such thread there.
    for u in [format!("{}/media/{media}", base(&t.a.1)), format!("{}/media/{media}?size=thumb", base(&t.a.1)), format!("{}/messages/{text}/text", base(&t.a.1))] {
        let (code, _, b) = t.req(&c, "GET", &u, "", "").await;
        assert_eq!((code, j(&b)["error"].as_str()), (404, Some("no_thread")), "{u}: {}", &b[..200.min(b.len())]);
    }
    let _ = std::fs::remove_dir_all(t.app.paths.data_dir.parent().unwrap());
}

/// Uploads: stored under their id; a bad name or type is 400, over 25 MB 413, the daily
/// and unattached caps 429; another client's or another workspace's upload, an upload by
/// its path, or an expired one can't be attached (404). A send attaches its own by id (via
/// and "you"), and the attachment is then served as `<mid>.<i>`.
#[tokio::test]
async fn uploads_attach_only_for_their_client_and_workspace() {
    let (t, phone) = setup("b2-media-up").await;
    t.app.store.lock().unwrap().notes_mut(&t.b.0).phone_decide = true;
    // A request-auth send in a paused business workspace is held, not stored: unpause A.
    t.app.store.lock().unwrap().notes_mut(&t.a.0).paused = false;
    let p = t.pair(43, &[(&t.a.1, &["read", "chat"]), (&t.b.1, &["read", "chat"])], false);
    let q = t.pair(44, &[(&t.a.1, &["read", "chat"])], false);
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let up = |ws: &str| format!("/api/v1/workspaces/{ws}/threads/orchestrator/media");
    let send = |ws: &str| format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages");
    let files = Files::new("up");
    let tmp = files.0.join("u.png");
    png(&tmp, 40, 30);
    let bytes = std::fs::read(&tmp).unwrap();
    let (code, v) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": "My photo 1.png", "data": b64(&bytes)}).to_string()).await;
    assert_eq!(code, 200, "{v}");
    let id = v["id"].as_str().unwrap().to_string();
    assert!(super::v1_media::is_upload_id(&id), "{id}");
    assert_eq!((v["sha256"].as_str(), v["size"].as_u64()), (Some(crate::phone::sha256_hex_bytes(&bytes).as_str()), Some(bytes.len() as u64)));
    let stored = t.app.paths.data_dir.join("uploads").join(format!("{id}.png"));
    assert_eq!(std::fs::read(&stored).unwrap(), bytes, "stored under its id");
    // Names and types.
    for name in ["", ".x.png", "../x.png", "a/b.png", "a\\\\b.png", "a..b.png", "x.exe", "x.svg", "x", "é.png", &"n".repeat(97)] {
        let (code, v) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": name, "data": b64(b"x")}).to_string()).await;
        assert_eq!((code, v["error"].as_str()), (400, Some("bad_request")), "{name:?}: {v}");
    }
    let (code, _) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": "a.txt", "data": "not base64!"}).to_string()).await;
    assert_eq!(code, 400);
    for name in ["notes.md", "rows.csv", "data.json", "clip.mp4", "doc.pdf"] {
        let (code, v) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": name, "data": b64(b"1")}).to_string()).await;
        assert_eq!(code, 200, "{name}: {v}");
    }
    // Attaching: only P's own, only in A, only by id.
    let body = |a: &str| json!({"text": "see this", "turn_id": format!("t-{}", super::clients::random_crockford(8)), "attachments": [a]}).to_string();
    let (code, v) = paced(&t, &q, "POST", &send(&t.a.1), &body(&id)).await;
    assert_eq!((code, v["error"].as_str()), (404, Some("no_attachment")), "another client's upload: {v}");
    let (code, v) = paced(&t, &p, "POST", &send(&t.b.1), &body(&id)).await;
    assert_eq!((code, v["error"].as_str()), (404, Some("no_attachment")), "another workspace: {v}");
    let (code, v) = paced(&t, &p, "POST", &send(&t.a.1), &body(&stored.to_string_lossy())).await;
    assert_eq!((code, v["error"].as_str()), (404, Some("no_attachment")), "an unattached upload by its path: {v}");
    let (code, v) = paced(&t, &p, "POST", &send(&t.a.1), &body(&id)).await;
    assert_eq!(code, 200, "{v}");
    let key = crate::app::orch_key(&t.a.0);
    let page = t.app.hub.page(&key, None, None, 50);
    let m = page.messages.iter().rev().find(|m| m["kind"] == "user" && m["attachments"].is_array()).unwrap();
    let mid = m["mid"].as_u64().unwrap();
    let (code, _, served) = t.req_bytes(&p, "GET", &media_url(&t, &format!("{mid}.1"), ""), "").await;
    assert_eq!((code, served), (206, bytes.clone()), "the attachment is served as <mid>.1");
    // "You": the phone uploads (request auth is still allowed) and attaches by a chat intent
    // signed over the upload's SHA-256.
    let (code, v) = paced(&t, &phone, "POST", &up(&t.a.1), &json!({"name": "from phone.jpg", "data": b64(&bytes)}).to_string()).await;
    assert_eq!(code, 200, "{v}");
    let (pid, psha) = (v["id"].as_str().unwrap().to_string(), v["sha256"].as_str().unwrap().to_string());
    let turn = format!("t-{}", super::clients::random_crockford(8));
    let (code, v) = intent(&t, &phone, "POST", &send(&t.a.1), "chat", Some(&t.a.1), &chat_parts("orchestrator", &turn, "look", &[psha], false),
        &json!({"text": "look", "turn_id": turn, "attachments": [pid]}).to_string()).await;
    assert_eq!(code, 200, "{v}");
    // Over 25 MB.
    let (code, v) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": "big.mp4", "data": b64(&vec![7u8; UPLOAD_MAX + 1])}).to_string()).await;
    assert_eq!((code, v["error"].as_str()), (413, Some("too_large")), "{v}");
    // The daily cap.
    let today = (crate::store::now() / 86_400.0) as i64;
    t.app.v1.media.day.lock().unwrap().insert(p.id.clone(), (today, UPLOAD_DAY_MAX - 10));
    let (code, v) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": "a.txt", "data": b64(&[1u8; 100])}).to_string()).await;
    assert_eq!((code, v["error"].as_str()), (429, Some("rate_limited")), "{v}");
    assert!(v["message"].as_str().unwrap().contains("a day"), "{v}");
    // The unattached cap: Q has 50 waiting.
    {
        let mut u = t.app.v1.media.uploads.lock().unwrap();
        for i in 0..UPLOADS_UNATTACHED_MAX {
            u.push(super::v1_media::Upload { id: format!("u_FAKE{i:06}"), client: q.id.clone(), ws: t.a.0.clone(), path: PathBuf::from(&t.a.0).join(format!("none-{i}.txt")), created: crate::store::now() });
        }
    }
    let (code, v) = paced(&t, &q, "POST", &up(&t.a.1), &json!({"name": "a.txt", "data": b64(b"x")}).to_string()).await;
    assert_eq!((code, v["error"].as_str()), (429, Some("rate_limited")), "{v}");
    assert!(v["message"].as_str().unwrap().contains("attached"), "{v}");
    // Expiry: an upload over 24 h old is deleted unattached at the next upload, and can't
    // be attached.
    t.app.v1.media.day.lock().unwrap().clear();
    let (code, v) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": "old.txt", "data": b64(b"old")}).to_string()).await;
    assert_eq!(code, 200, "{v}");
    let old = v["id"].as_str().unwrap().to_string();
    let old_path = t.app.paths.data_dir.join("uploads").join(format!("{old}.txt"));
    t.app.v1.media.uploads.lock().unwrap().iter_mut().find(|x| x.id == old).unwrap().created -= super::v1_media::UPLOAD_TTL_S + 1.0;
    // Expired, not swept yet (no upload since): it can't be attached.
    let (code, v) = paced(&t, &p, "POST", &send(&t.a.1), &body(&old)).await;
    assert_eq!((code, v["error"].as_str()), (404, Some("no_attachment")), "an expired upload: {v}");
    // One from before a restart (not in the in-memory list), a day old, and a window upload
    // as old: the first goes, the window's stays.
    let uploads = t.app.paths.data_dir.join("uploads");
    let day_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 3600);
    let (orphan, window) = (uploads.join("u_0RPHAN0001.txt"), uploads.join("1700000000000-pasted.png"));
    for f in [&orphan, &window] {
        std::fs::write(f, "x").unwrap();
        std::fs::File::options().write(true).open(f).unwrap().set_modified(day_ago).unwrap();
    }
    let (code, _) = paced(&t, &p, "POST", &up(&t.a.1), &json!({"name": "new.txt", "data": b64(b"new")}).to_string()).await;
    assert_eq!(code, 200);
    assert!(!old_path.exists(), "the expired upload's file is deleted");
    assert!(!orphan.exists(), "an old upload from before a restart is deleted");
    assert!(window.exists(), "the window's own upload is never touched");
    assert!(stored.exists(), "an attached upload is kept");
    let (code, v) = paced(&t, &p, "POST", &send(&t.a.1), &body(&old)).await;
    assert_eq!((code, v["error"].as_str()), (404, Some("no_attachment")), "{v}");
}

trait NoWindow {
    fn creation_flags_no_window(&mut self) -> &mut Self;
}

impl NoWindow for std::process::Command {
    /// `CREATE_NO_WINDOW`: the child gets no console window (nothing on screen).
    fn creation_flags_no_window(&mut self) -> &mut Self {
        use std::os::windows::process::CommandExt;
        self.creation_flags(0x0800_0000)
    }
}

/// review-072b2-s2b LOW 1: a queue item's attachment is opened with media's handle checks.
/// An agent names any file in `queue_item`, and puts any entry in a manual task's drop
/// folder: a file through a junction, either name of a hard-linked file, a file in the
/// data dir or the config dir, and a junction in the drop folder are 404 `no_attachment`;
/// an ordinary file of any type (outside the app's dirs, or in the drop folder) and a
/// picture in the app's media folder are served (the twins). The app is laid out as
/// installed (`serve_split`), so the drop folder is outside the app's dirs as in production.
#[tokio::test]
async fn queue_attachments_get_the_media_handle_checks() {
    let t = super::v1_tests::serve_split("b2-attach-checks").await;
    let c = t.pair(44, &[(&t.a.1, &["read"])], false);
    let files = Files::new("attach");
    let dir = files.0.clone();
    std::fs::create_dir_all(dir.join("real")).unwrap();
    std::fs::write(dir.join("plain.txt"), "an ordinary file").unwrap();
    std::fs::write(dir.join("real").join("inner.txt"), "behind a junction").unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"]).arg(dir.join("jx")).arg(dir.join("real"))
        .creation_flags_no_window().output().unwrap();
    assert!(made.status.success(), "mklink /J: {}", String::from_utf8_lossy(&made.stderr));
    std::fs::write(dir.join("hl_a.txt"), "two names").unwrap();
    std::fs::hard_link(dir.join("hl_a.txt"), dir.join("hl_b.txt")).unwrap();
    let (data, config) = (t.app.paths.data_dir.clone(), t.app.paths.config_dir.clone());
    assert_ne!(data, config);
    std::fs::write(data.join("in-data.txt"), "app data").unwrap();
    std::fs::write(config.join("in-config.txt"), "app config").unwrap();
    std::fs::create_dir_all(&t.app.hub.media_dir).unwrap();
    png(&t.app.hub.media_dir.join("pasted.png"), 8, 8);
    // A symlink, where this account may make one (Developer Mode or admin).
    let symlink = std::os::windows::fs::symlink_file(dir.join("plain.txt"), dir.join("link.txt")).is_ok();
    let s = |p: PathBuf| p.to_string_lossy().to_string();
    let key = crate::app::orch_key(&t.a.0);
    let args = json!({"type": "post_pin", "line": "C", "summary": "s", "payload": "p", "risk": "low", "tldr": "s", "recommend": "approve", "why": "w"});
    let attached = vec![s(dir.join("plain.txt")), s(dir.join("jx").join("inner.txt")), s(dir.join("hl_a.txt")), s(dir.join("hl_b.txt")),
        s(data.join("in-data.txt")), s(config.join("in-config.txt")), s(t.app.hub.media_dir.join("pasted.png")), s(dir.join("link.txt"))];
    let out = t.app.queue_add(&key, &args, attached).unwrap();
    let item = out.split_whitespace().nth(1).unwrap().to_string();
    // A manual task's drop folder: a file, a hard link to the config dir's file, a junction.
    let out = t.app.queue_add(&key, &args, vec![]).unwrap();
    let manual = out.split_whitespace().nth(1).unwrap().to_string();
    let drop = {
        let mut st = t.app.store.lock().unwrap();
        let i = st.queue.iter_mut().find(|i| i.id == manual).unwrap();
        i.who_executes = "user".into();
        crate::queue::drop_dir(i)
    };
    std::fs::create_dir_all(&drop).unwrap();
    std::fs::write(drop.join("dropped.csv"), "a,b").unwrap();
    std::fs::write(config.join("secret.txt"), "app config").unwrap();
    std::fs::hard_link(config.join("secret.txt"), drop.join("linked.txt")).unwrap();
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"]).arg(drop.join("djx")).arg(&config)
        .creation_flags_no_window().output().unwrap();
    assert!(made.status.success(), "mklink /J: {}", String::from_utf8_lossy(&made.stderr));
    let url = |it: &str, name: &str| format!("/api/v1/workspaces/{}/queue/{it}/attachments/{name}?size=full", t.a.1);
    for (it, name, body) in [(&item, "plain.txt", &b"an ordinary file"[..]), (&manual, "dropped.csv", b"a,b")] {
        let (code, _, got) = t.req_bytes(&c, "GET", &url(it, name), "").await;
        assert_eq!((code, got.as_slice()), (206, body), "{name}");
    }
    let (code, _, got) = t.req_bytes(&c, "GET", &url(&item, "pasted.png"), "").await;
    assert_eq!((code, got), (206, std::fs::read(t.app.hub.media_dir.join("pasted.png")).unwrap()), "the media folder's picture");
    let mut refused = vec![
        (&item, "inner.txt", "a file through a junction"),
        (&item, "hl_a.txt", "a file with a second hard link"),
        (&item, "hl_b.txt", "the other name of it"),
        (&item, "in-data.txt", "a file in the data dir"),
        (&item, "in-config.txt", "a file in the config dir"),
        (&manual, "linked.txt", "a hard link in the drop folder"),
        (&manual, "djx", "a junction in the drop folder"),
    ];
    if symlink {
        refused.push((&item, "link.txt", "a symlink"));
    }
    eprintln!("symlink case {}", if symlink { "ran" } else { "skipped: this account can't make symlinks" });
    for (it, name, what) in refused {
        for q in ["?size=full", "?size=thumb"] {
            let u = url(it, name).replace("?size=full", q);
            let (code, _, b) = t.req(&c, "GET", &u, "", "").await;
            assert_eq!((code, j(&b)["error"].as_str()), (404, Some("no_attachment")), "{what} ({q}): {b}");
        }
    }
    let _ = std::fs::remove_dir(drop.join("djx"));
    let _ = std::fs::remove_dir_all(t.app.paths.data_dir.parent().unwrap());
}
