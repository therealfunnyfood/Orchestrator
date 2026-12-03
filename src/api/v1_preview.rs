//! The Mac preview's frame route (device preview S8, docs/device-preview-design.md §1d, §9):
//! `GET /api/v1/preview/<ws>/frame`. `/api/v1` is the signed-client API, but this route is the
//! window's: it takes only the running stream's own frame key (`Orch-Preview-Key`), which the
//! app hands to the main window alone. The shared token, a signed client's credentials or any
//! other header get nothing. v1.rs reaches it by an exact path match (`frame_ws`), after the
//! Host and Origin checks; every other path under /api/v1 still needs signed auth.

use super::v1::{err, err_response};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};

/// The header the window sends the frame key in (never a query: URLs land in logs).
pub const KEY_HEADER: &str = "orch-preview-key";

/// `<ws>` when `path` is exactly `/api/v1/preview/<ws>/frame` (`<ws>`: a workspace key, 1-64
/// ASCII letters, digits or '-', starting with a letter or digit); None for anything else,
/// which then goes through v1's signed auth.
pub fn frame_ws(path: &str) -> Option<&str> {
    let ws = path.strip_prefix("/api/v1/preview/")?.strip_suffix("/frame")?;
    let ok = ws.len() <= 64 && ws.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric()) && ws.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    ok.then_some(ws)
}

/// The latest frame (200 `image/jpeg`, its number in `orch-frame-seq`), 204 before the first,
/// 410 when the stream ended (the reason is in the Mac status), 401 without the key.
pub fn frame(rid: &str, ws: &str, headers: &HeaderMap) -> Response {
    use crate::preview::mac_ssh::{streamer, Refused};
    let keys: Vec<&[u8]> = headers.get_all(KEY_HEADER).iter().map(|v| v.as_bytes()).collect();
    let key = match keys[..] {
        [k] => std::str::from_utf8(k).unwrap_or(""),
        _ => "",
    };
    match streamer().frame(ws, key) {
        Err(Refused::Key) => err_response(err(401, "preview_key", "this route takes only the Mac preview's own frame key"), rid),
        Err(Refused::Ended) => err_response(err(410, "preview_ended", "the Mac stream ended; see the Mac status"), rid),
        Ok(None) => (StatusCode::NO_CONTENT, [(header::CACHE_CONTROL, "no-store")]).into_response(),
        Ok(Some((seq, jpeg))) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, "image/jpeg".to_string()), (header::CACHE_CONTROL, "no-store".into()), (header::HeaderName::from_static("orch-frame-seq"), seq.to_string())],
            jpeg.as_ref().clone(),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use crate::api::v1_tests::{raw_bytes, serve};
    use crate::preview::mac_ssh::{streamer, tests as fake, IDLE};
    use serde_json::json;

    /// The frame route takes only the running stream's own key: not the shared token, not a
    /// signed client's credentials, not another workspace's path; only its exact path skips
    /// signed auth; and leaving the Mac source voids the key and ends ssh. Mutations: accept the
    /// shared token, match the path by prefix, or keep the stream on a source change, and this
    /// fails.
    #[tokio::test]
    async fn the_frame_route_takes_only_the_streams_own_key() {
        let t = serve("macframe").await;
        let c = t.pair(81, &[(&t.a.1, &["read"])], false);
        // A fresh folder (never an earlier run's stale ssh.log); it and the test server's folder
        // are removed even on a panic.
        struct Rm(std::path::PathBuf);
        impl Drop for Rm {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let dir = fake::scratch("frame");
        let _rm = Rm(dir.clone());
        let _rm_root = Rm(std::path::Path::new(&t.a.0).parent().unwrap().to_path_buf());
        let log = dir.join("ssh.log");
        let key = streamer().start(&fake::fake("frames", &log), &fake::dest(), None, &t.a.1, IDLE, Box::new(|_| {})).unwrap();
        let (pid, _) = fake::logged(&log);
        let path = format!("/api/v1/preview/{}/frame", t.a.1);
        let with_key = format!("Orch-Preview-Key: {key}\r\n");
        let mut got = None;
        for _ in 0..200 {
            let (code, head, body) = raw_bytes(t.port, "GET", &path, &with_key, "").await;
            if code == 200 {
                got = Some((head, body));
                break;
            }
            assert_eq!(code, 204, "before the first frame");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        let (head, body) = got.expect("a frame with the key");
        assert!(head.to_lowercase().contains("content-type: image/jpeg") && body == [0xFF, 0xD8, 7, 7, 0xFF, 0xD9], "{head}");
        // The shared token, in the header or the query, gets nothing.
        let tok = format!("X-Orch-Token: {}\r\n", t.app.token);
        assert_eq!(raw_bytes(t.port, "GET", &path, &tok, "").await.0, 401, "the shared token");
        assert_eq!(raw_bytes(t.port, "GET", &format!("{path}?t={}", t.app.token), "", "").await.0, 401, "the token in the query");
        assert_eq!(raw_bytes(t.port, "GET", &path, &format!("Orch-Preview-Key: {}\r\n", t.app.token), "").await.0, 401, "the token as the key");
        // A signed client's own credentials, without the key, get nothing.
        let (code, _, body) = t.req_bytes(&c, "GET", &path, "").await;
        assert!(code == 401 && String::from_utf8_lossy(&body).contains("preview_key"), "{code}");
        // The key on another workspace's path, or twice, gets nothing.
        assert_eq!(raw_bytes(t.port, "GET", &format!("/api/v1/preview/{}/frame", t.b.1), &with_key, "").await.0, 401);
        assert_eq!(raw_bytes(t.port, "GET", &path, &format!("{with_key}{with_key}"), "").await.0, 401);
        // Neighbouring paths (and other methods) still need signed auth, key or not.
        let ws = &t.a.1;
        for (m, p) in [
            ("GET", format!("{path}/")),
            ("GET", format!("{path}/x")),
            ("GET", format!("{path}s")),
            ("GET", format!("/api/v1/preview/{ws}/x/frame")),
            ("GET", format!("/api/v1/Preview/{ws}/frame")),
            ("GET", format!("/api/v1/preview/{ws}%2Fx/frame")),
            ("GET", format!("/api/v1/preview/{ws}/FRAME")),
            ("GET", format!("/api/v1/x/preview/{ws}/frame")),
            ("HEAD", path.clone()),
            ("POST", path.clone()),
        ] {
            let (code, _, body) = raw_bytes(t.port, m, &p, &with_key, "").await;
            let body = String::from_utf8_lossy(&body);
            assert!(code == 401 || code == 404 || code == 405, "{m} {p}: {code}");
            assert!(!body.contains("preview_key") && !body.as_bytes().starts_with(&[0xFF, 0xD8]), "{m} {p} reached the frame route");
        }
        // review-device-s8 LOW: another workspace's Stop leaves this stream alone.
        t.app.preview_mac(&crate::test_seal(), &t.b.0, &json!({"action": "stop"})).unwrap();
        assert!(fake::alive(pid), "B's Stop didn't end A's ssh");
        assert_eq!(raw_bytes(t.port, "GET", &path, &with_key, "").await.0, 200, "A's key still works");
        // Leaving the Mac source ends the stream: ssh is gone and the key is void.
        t.app.preview_set_in(&t.a.0, &json!({"source": "web"})).unwrap();
        assert!(!fake::alive(pid), "ssh ended with the source");
        assert_eq!(raw_bytes(t.port, "GET", &path, &with_key, "").await.0, 401, "the key is void");
        streamer().stop_ws(&t.a.1);
    }
}
