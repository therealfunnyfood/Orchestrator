//! Live-server tests of /api/v1 (design §8, 0.7.1). They live here, not in web.rs, because
//! mcp.rs scans web.rs for protected calls.

use super::clients::tests::{bundle, key, sign};
use super::routes::ROUTES;
use crate::app::App;
use crate::config::Paths;
use p256::ecdsa::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub struct T {
    pub app: Arc<App>,
    pub port: u16,
    /// (path, id) of two workspaces: A (business, paused) and B (business, paused).
    pub a: (String, String),
    pub b: (String, String),
    pub install: String,
}

pub async fn serve(name: &str) -> T {
    serve_in(name, false).await
}

/// `serve`, laid out as an installed app is: the data dir (`<root>\data`) and the config dir
/// (`<root>\config`) are two folders, and the workspaces are outside both (review-072b2-s2b
/// LOW 3: with one folder for both, no test could tell them apart).
pub async fn serve_split(name: &str) -> T {
    serve_in(name, true).await
}

async fn serve_in(name: &str, split: bool) -> T {
    let root = std::env::temp_dir().join(format!("orch-v1-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mk = |n: &str| {
        let p = root.join(n);
        std::fs::create_dir_all(&p).unwrap();
        p.to_string_lossy().to_string()
    };
    let (a, b) = (mk("biz-a"), mk("biz-b"));
    let proj = json!({"kind": "business", "phone_feed": true, "paused": true, "outbound_paused": true});
    let state = json!({"workspace": a, "open_workspaces": [a, b], "recent_workspaces": [a, b], "projects": {a.clone(): proj, b.clone(): proj}});
    let (config_dir, data_dir) = if split { (root.join("config"), root.join("data")) } else { (root.clone(), root.clone()) };
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::write(data_dir.join("state.json"), state.to_string()).unwrap();
    // An installed app has both files (state.json alone is a lost settings.json, a heads-up).
    std::fs::write(config_dir.join("settings.json"), "{}").unwrap();
    let app = App::new(Paths { config_dir, data_dir }, "t".repeat(40));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    app.port.store(port, Ordering::Relaxed);
    let r = crate::web::router(app.clone(), false);
    tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
    let install = app.store.lock().unwrap().install_id.clone();
    let (ia, ib) = (crate::app::orch_key(&a), crate::app::orch_key(&b));
    T { app, port, a: (a, ia), b: (b, ib), install }
}

/// A paired client: its id and read key.
pub struct C {
    pub id: String,
    pub sk: SigningKey,
    /// The phone's sign_key (intents), for a client paired as a phone.
    pub ssk: Option<SigningKey>,
}

impl T {
    /// Pair a client through the window's own steps, with these grants.
    pub fn pair(&self, seed: u8, grants: &[(&str, &[&str])], sign_key: bool) -> C {
        let line = self.app.client_enroll_begin(&format!("client {seed}"), if sign_key { "phone" } else { "pc" }, None).unwrap();
        let ch = line.rsplit(':').next().unwrap().to_string();
        let r = key(seed);
        let s = key(seed.wrapping_add(100));
        let shown = self.app.client_enroll_bundle(&bundle(&self.install, &ch, &r, sign_key.then_some(&s))).unwrap();
        let g: BTreeMap<String, Vec<String>> = grants.iter().map(|(w, s)| (w.to_string(), s.iter().map(|x| x.to_string()).collect())).collect();
        let fp = shown["fingerprint"].as_str().unwrap();
        let decide = g.values().any(|s| s.iter().any(|x| super::clients::NATIVE_ALLOW_SCOPES.contains(&x.as_str())));
        let allow = decide.then(|| crate::native_allow::HardwareAllow::for_test(fp, &g, None));
        let c = self.app.client_enroll_confirm(fp, &g, allow).unwrap();
        C { id: c["id"].as_str().unwrap().to_string(), sk: r.0, ssk: sign_key.then_some(s.0) }
    }

    /// Turn a phone client's "chat by intent only" off, as the window does (tests of its
    /// request-auth "via" chat).
    pub fn chat_by_request(&self, c: &C) {
        self.app.client_set_chat_intent_only(&crate::test_seal(), &c.id, false).unwrap();
    }

    /// A signed request (reference signer, §1.5). Returns (status, head, body).
    pub async fn req(&self, c: &C, method: &str, target: &str, body: &str, extra: &str) -> (u16, String, String) {
        let ts = crate::store::now() as i64;
        self.req_at(c, method, target, body, extra, ts, &nonce()).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn req_at(&self, c: &C, method: &str, target: &str, body: &str, extra: &str, ts: i64, nonce: &str) -> (u16, String, String) {
        let h = self.auth_header(c, method, target, body, extra, ts, nonce);
        raw(self.port, method, target, &h, body).await
    }

    /// `req` for a binary reply (media): the body's bytes as sent.
    pub async fn req_bytes(&self, c: &C, method: &str, target: &str, extra: &str) -> (u16, String, Vec<u8>) {
        let h = self.auth_header(c, method, target, "", extra, crate::store::now() as i64, &nonce());
        raw_bytes(self.port, method, target, &h, "").await
    }

    #[allow(clippy::too_many_arguments)]
    fn auth_header(&self, c: &C, method: &str, target: &str, body: &str, extra: &str, ts: i64, nonce: &str) -> String {
        let msg = super::clients::req_string(&self.install, &c.id, method, target, &crate::phone::sha256_hex(body), &ts.to_string(), nonce);
        let sig = sign(&c.sk, &msg);
        format!("Authorization: Orch-Sig v=1,client={},ts={ts},nonce={nonce},sig={sig}\r\n{extra}", c.id)
    }
}

pub fn nonce() -> String {
    format!("n{}", super::clients::random_crockford(20))
}

/// One request on a new connection: (status, head, the body's bytes as sent).
pub async fn raw_bytes(port: u16, method: &str, target: &str, headers: &str, body: &str) -> (u16, String, Vec<u8>) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let req = format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = vec![];
    s.read_to_end(&mut out).await.unwrap();
    let at = out.windows(4).position(|w| w == b"\r\n\r\n");
    let head = String::from_utf8_lossy(at.map_or(&out[..], |a| &out[..a])).to_string();
    let body = at.map_or(vec![], |a| out[a + 4..].to_vec());
    let code = head.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, head, body)
}

pub async fn raw(port: u16, method: &str, target: &str, headers: &str, body: &str) -> (u16, String, String) {
    let (code, head, body) = raw_bytes(port, method, target, headers, body).await;
    let body = String::from_utf8_lossy(&body).to_string();
    // Chunked bodies (streamed replies): keep only the JSON.
    let body = if head.to_lowercase().contains("transfer-encoding: chunked") { dechunk(&body) } else { body };
    (code, head, body)
}

pub fn dechunk(b: &str) -> String {
    let mut out = String::new();
    let mut rest = b;
    while let Some((len, tail)) = rest.split_once("\r\n") {
        let n = usize::from_str_radix(len.trim(), 16).unwrap_or(0);
        if n == 0 || tail.len() < n {
            break;
        }
        out.push_str(&tail[..n]);
        rest = tail[n..].trim_start_matches("\r\n");
    }
    out
}

fn j(b: &str) -> Value {
    serde_json::from_str(b).unwrap_or_else(|_| panic!("not JSON: {b}"))
}

#[tokio::test]
async fn meta_and_strict_auth() {
    let t = serve("meta").await;
    let c = t.pair(21, &[(&t.a.1, &["read"])], false);
    let (code, _, b) = t.req(&c, "GET", "/api/v1", "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    assert_eq!(v["client"], c.id);
    assert_eq!(v["install_id"].as_str(), Some(t.install.as_str()), "install_id (0.7.2b)");
    assert!(!t.install.is_empty());
    assert!((v["server_time"].as_i64().unwrap() - crate::store::now() as i64).abs() < 5);
    // Errors carry the §2 shape.
    let (code, _, b) = raw(t.port, "GET", "/api/v1/me", "", "").await;
    assert_eq!(code, 401);
    let v = j(&b);
    assert_eq!(v["error"], "client_auth_required");
    assert_eq!(v["status"], 401);
    assert!(v["request_id"].as_str().unwrap().starts_with("r_"));
    // ts window: -120..+5, and after the start. Reject cases sit well outside the edges so a
    // slow run (the server clock advancing a few seconds past `now`) cannot flip them.
    let now = crate::store::now() as i64;
    for (ts, want) in [(now - 125, 401), (now + 12, 401), (now - 3, 200), (now + 4, 200), (t.app.v1.started_s, 401)] {
        let (code, _, b) = t.req_at(&c, "GET", "/api/v1/me", "", "", ts, &nonce()).await;
        assert_eq!(code, want, "ts {ts} (now {now}): {b}");
    }
    // Any Origin is refused; X-Forwarded-For is ignored.
    let (code, _, b) = t.req(&c, "GET", "/api/v1/me", "", "Origin: http://127.0.0.1\r\n").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("origin_refused")));
    let (code, _, _) = t.req(&c, "GET", "/api/v1/me", "", "X-Forwarded-For: 10.0.0.9\r\n").await;
    assert_eq!(code, 200);
    // The signature covers the raw target: a different query is a different request.
    let n = nonce();
    let ts = crate::store::now() as i64;
    let msg = super::clients::req_string(&t.install, &c.id, "GET", "/api/v1/me?x=1", &crate::phone::sha256_hex(""), &ts.to_string(), &n);
    let h = format!("Authorization: Orch-Sig v=1,client={},ts={ts},nonce={n},sig={}\r\n", c.id, sign(&c.sk, &msg));
    assert_eq!(raw(t.port, "GET", "/api/v1/me?x=2", &h, "").await.0, 401);
    assert_eq!(raw(t.port, "GET", "/api/v1/me?x=1", &h, "").await.0, 200);
    // Unknown and revoked clients.
    let ghost = C { id: "c_GHOST123".into(), sk: key(99).0, ssk: None };
    let (code, _, b) = t.req(&ghost, "GET", "/api/v1/me", "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("bad_signature")), "an unknown id is told nothing more (v1b2_probe_tests)");
    let (code, _, b) = t.req(&c, "DELETE", "/api/v1/clients/me", "", "").await;
    assert_eq!(code, 200, "{b}");
    let (code, _, b) = t.req(&c, "GET", "/api/v1/me", "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("revoked_client")));
    // A client with a phone's sign_key can't revoke itself with its read_key (N5).
    let p = t.pair(22, &[(&t.a.1, &["status"])], true);
    let (code, _, b) = t.req(&p, "DELETE", "/api/v1/clients/me", "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")));
}

#[tokio::test]
async fn nonces_replays_and_idempotent_writes() {
    let t = serve("nonces").await;
    let c = t.pair(23, &[(&t.a.1, &["read"])], false);
    let ts = crate::store::now() as i64;
    let n = nonce();
    // GETs are checked but never stored: replaying a read is harmless.
    for _ in 0..3 {
        assert_eq!(t.req_at(&c, "GET", "/api/v1/me", "", "", ts, &n).await.0, 200);
    }
    assert_eq!(t.app.v1.guard.stored(&c.id), 0);
    // A write's nonce is stored: the same nonce on another write is a replay, and the
    // same write again gets its first reply (S12).
    let n = nonce();
    let (c1, _, b1) = t.req_at(&c, "DELETE", "/api/v1/clients/me", "", "", ts, &n).await;
    assert_eq!(c1, 200, "{b1}");
    let (c2, _, b2) = t.req_at(&c, "DELETE", "/api/v1/clients/me", "", "", ts, &n).await;
    // Revoked now, so it's refused before the nonce (revoked_client), never run twice.
    assert_eq!(c2, 401, "{b2}");
}

#[test]
fn signed_gets_never_fill_the_cache_and_a_full_cache_still_stops() {
    use super::auth::{Class, Guard};
    let (sk, pk) = key(31);
    let c = super::clients::Client { id: "c_TESTGUARD".into(), read_key: pk, fingerprint: "X".into(), ..Default::default() };
    let g = Guard::default();
    let now = 1_000_000.0;
    let sign_at = |method: &str, n: &str, ts: i64| {
        let msg = super::clients::req_string("I", &c.id, method, "/api/v1/x", &crate::phone::sha256_hex(""), &ts.to_string(), n);
        format!("Orch-Sig v=1,client={},ts={ts},nonce={n},sig={}", c.id, sign(&sk, &msg))
    };
    let sign_for = |method: &str, n: &str| sign_at(method, n, 1_000_000);
    let clients = vec![c.clone()];
    // One signature reused with fresh nonces would fail; sign each. Rate limits refill
    // with time, so step the clock.
    for i in 0..2000 {
        let n = format!("get-nonce-{i:08}-abcdef");
        let h = sign_for("GET", &n);
        g.authenticate(&clients, "I", 0, &[h.as_bytes()], "GET", "/api/v1/x", b"", Class::Read, now + i as f64 * 0.05, &crate::api::Transport::Loopback).unwrap_or_else(|e| panic!("{i}: {:?}", e.refusal));
    }
    assert_eq!(g.stored(&c.id), 0);
    g.fill_for_test(&c.id, super::auth::NONCE_CAP, now);
    let h = sign_at("POST", "write-nonce-0000-abcdef", 1_000_200);
    let e = g.authenticate(&clients, "I", 0, &[h.as_bytes()], "POST", "/api/v1/x", b"", Class::Write, now + 200.0, &crate::api::Transport::Loopback).err().expect("a full cache refuses a write");
    assert_eq!(e.refusal.1, "nonce_cache_full");
    assert!(e.retry_after.is_some());
    let h = sign_at("POST", "stop-nonce-00000-abcdef", 1_000_200);
    assert!(g.authenticate(&clients, "I", 0, &[h.as_bytes()], "POST", "/api/v1/x", b"", Class::Stop, now + 200.0, &crate::api::Transport::Loopback).is_ok(), "a stop still runs");
}

#[tokio::test]
async fn suspect_not_locked() {
    let t = serve("suspect").await;
    let c = t.pair(24, &[(&t.a.1, &["read"])], false);
    let wrong = C { id: c.id.clone(), sk: key(77).0, ssk: None };
    for _ in 0..50 {
        assert_eq!(t.req(&wrong, "GET", "/api/v1/me", "", "").await.0, 401);
    }
    let (code, _, b) = t.req(&c, "GET", "/api/v1/me", "", "").await;
    assert_eq!(code, 200, "a valid request passes: {b}");
    assert!(j(&b)["suspect_since"].is_i64());
    let n = t.app.store.lock().unwrap().needs.iter().filter(|n| n.title.contains("bad signatures")).count();
    assert_eq!(n, 1, "one heads-up an hour");
}

#[tokio::test]
async fn grants_scope_reads_to_their_workspaces() {
    let t = serve("grants").await;
    let reader = t.pair(25, &[(&t.a.1, &["read"])], false);
    let status = t.pair(26, &[(&t.a.1, &["status"])], false);
    let (code, _, b) = t.req(&reader, "GET", "/api/v1/workspaces", "", "").await;
    assert_eq!(code, 200);
    let ids: Vec<String> = j(&b)["data"].as_array().unwrap().iter().map(|w| w["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, vec![t.a.1.clone()]);
    // B is invisible: 404, the same as a workspace that doesn't exist.
    for p in ["status", "snapshot", "state", "threads", "needs", "queue"] {
        let (code, _, b) = t.req(&reader, "GET", &format!("/api/v1/workspaces/{}/{p}", t.b.1), "", "").await;
        assert_eq!((code, j(&b)["error"].clone()), (404, json!("no_workspace")), "{p}");
    }
    // Status only: counts, never the snapshot.
    let (code, _, b) = t.req(&status, "GET", &format!("/api/v1/workspaces/{}/status", t.a.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    assert!(v["needs_you"].is_u64() && v["paused"] == true);
    let (code, _, b) = t.req(&status, "GET", &format!("/api/v1/workspaces/{}/snapshot", t.a.1), "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("missing_scope")));
    // Search is filtered to read workspaces even with no ws (N4).
    t.app.hub.emit(&t.b.1, json!({"kind": "user", "text": "secretword in B"}));
    t.app.hub.emit(&t.a.1, json!({"kind": "user", "text": "secretword in A"}));
    let (code, _, b) = t.req(&reader, "GET", "/api/v1/search?q=secretword", "", "").await;
    assert_eq!(code, 200, "{b}");
    let hits = j(&b)["data"].as_array().unwrap().clone();
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(hits[0]["ws"], t.a.1);
    let (_, _, b) = t.req(&reader, "GET", &format!("/api/v1/search?q=secretword&ws={}", t.b.1), "", "").await;
    assert!(j(&b)["data"].as_array().unwrap().is_empty());
}

/// `GET …/state` serves the Needs you of the workspace asked for, never the window's: a
/// client granted only B, while the window shows A, sees B's entries and none of A's.
/// (Since 0.7.1 it took `needs` from the window's state push, which lists the window's
/// current workspace.)
#[tokio::test]
async fn state_serves_its_own_workspaces_needs_not_the_windows() {
    let t = serve("state-ws").await;
    let reader = t.pair(28, &[(&t.b.1, &["read"])], false);
    assert!(crate::store::same_path(&t.app.store.lock().unwrap().workspace, &t.a.0), "the window shows A");
    let add = |ws: &str, title: &str| {
        t.app.need_add(crate::needs::Need { workspace: ws.to_string(), kind: "question".into(), title: title.into(), tldr: "t".into(),
            why: "w".into(), priority: "today".into(), source: crate::app::orch_key(ws), status: "open".into(), ..Default::default() })
    };
    add(&t.a.0, "only-in-A");
    add(&t.b.0, "only-in-B");
    let (code, _, b) = t.req(&reader, "GET", &format!("/api/v1/workspaces/{}/state", t.b.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    assert!(!b.contains("only-in-A"), "B's state carries A's Needs you entry");
    let titles: Vec<String> = j(&b)["needs"]["open"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_string()).collect();
    assert_eq!(titles, vec!["only-in-B".to_string()]);
}

#[tokio::test]
async fn snapshot_matches_legacy_with_etag_and_304() {
    let t = serve("snap").await;
    let c = t.pair(27, &[(&t.a.1, &["read"])], false);
    let target = format!("/api/v1/workspaces/{}/snapshot", t.a.1);
    let (code, head, b) = t.req(&c, "GET", &target, "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let legacy = t.app.feed_snapshot(&t.a.0);
    assert_eq!(v["rev"], legacy["rev"]);
    let mut v2 = v.clone();
    let mut l2 = legacy.clone();
    // Times inside move on; everything else is the same body.
    for x in [&mut v2, &mut l2] {
        x.as_object_mut().unwrap().remove("server_time");
        x.as_object_mut().unwrap().remove("generated_at");
    }
    // v1 adds the per-object tainted lists (0.7.2b) and serves no PC path (the workspace's
    // `ws.path` goes); the rest is the legacy body.
    assert!(l2["ws"]["path"].is_string());
    l2["ws"].as_object_mut().unwrap().remove("path");
    super::taint::mark(&mut l2);
    assert_eq!(v2, l2);
    let etag = head.lines().find_map(|l| l.strip_prefix("etag: ")).expect("an ETag").to_string();
    assert_eq!(etag, format!("\"{}\"", v["rev"].as_str().unwrap()));
    let (code, _, b) = t.req(&c, "GET", &target, "", &format!("If-None-Match: {etag}\r\n")).await;
    assert_eq!(code, 304, "{b}");
    assert!(b.is_empty());
    // State has its own rev and 304 too.
    let st = format!("/api/v1/workspaces/{}/state", t.a.1);
    let (code, head, b) = t.req(&c, "GET", &st, "", "").await;
    assert_eq!(code, 200, "{b}");
    let etag = head.lines().find_map(|l| l.strip_prefix("etag: ")).unwrap().to_string();
    assert_eq!(t.req(&c, "GET", &st, "", &format!("If-None-Match: {etag}\r\n")).await.0, 304);
}

#[tokio::test]
async fn messages_page_by_mid_with_epoch() {
    let t = serve("msgs").await;
    let c = t.pair(28, &[(&t.a.1, &["read"])], false);
    t.app.create_thread(&t.a.0, "worker-m", None, None, None, None).unwrap();
    for i in 1..=7 {
        t.app.hub.emit("worker-m", json!({"kind": "text", "text": format!("line {i}")}));
    }
    let base = format!("/api/v1/workspaces/{}/threads/worker-m/messages", t.a.1);
    let (code, _, b) = t.req(&c, "GET", &format!("{base}?after=4"), "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let mids: Vec<u64> = v["messages"].as_array().unwrap().iter().map(|m| m["mid"].as_u64().unwrap()).collect();
    assert_eq!(v["latest_mid"].as_u64().unwrap() as usize, mids.last().copied().unwrap() as usize);
    let first_text = v["messages"][0]["text"].as_str().unwrap_or("").to_string();
    assert!(mids.iter().all(|m| *m > 4), "{mids:?}");
    assert_eq!(mids.windows(2).filter(|w| w[1] != w[0] + 1).count(), 0);
    let epoch = v["thread_epoch"].as_str().unwrap().to_string();
    assert_eq!(epoch.len(), 8);
    // Exactly the missed ones: two more, then after=<last> gives just those.
    let last = *mids.last().unwrap();
    t.app.hub.emit("worker-m", json!({"kind": "text", "text": "missed 1"}));
    t.app.hub.emit("worker-m", json!({"kind": "text", "text": "missed 2"}));
    let (_, _, b) = t.req(&c, "GET", &format!("{base}?after={last}&epoch={epoch}"), "", "").await;
    let got: Vec<String> = j(&b)["messages"].as_array().unwrap().iter().map(|m| m["text"].as_str().unwrap().to_string()).collect();
    assert_eq!(got, vec!["missed 1", "missed 2"]);
    // before= and limit= page backwards.
    let (_, _, b) = t.req(&c, "GET", &format!("{base}?before={}&limit=2", last), "", "").await;
    let m2: Vec<u64> = j(&b)["messages"].as_array().unwrap().iter().map(|m| m["mid"].as_u64().unwrap()).collect();
    assert_eq!(m2, vec![last - 2, last - 1]);
    let _ = first_text;
    // Recreating the thread starts its mids again under a new epoch (N3).
    t.app.delete_thread("worker-m").unwrap();
    t.app.create_thread(&t.a.0, "worker-m", None, None, None, None).unwrap();
    t.app.hub.emit("worker-m", json!({"kind": "text", "text": "fresh"}));
    let (code, _, b) = t.req(&c, "GET", &format!("{base}?after=0&epoch={epoch}"), "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (409, json!("epoch_changed")), "{b}");
    let (_, _, b) = t.req(&c, "GET", &format!("{base}?after=0"), "", "").await;
    assert_ne!(j(&b)["thread_epoch"], json!(epoch));
}

#[tokio::test]
async fn redaction_on_read() {
    let t = serve("redact").await;
    let c = t.pair(29, &[(&t.a.1, &["read"])], false);
    t.app.hub.emit(&t.a.1, json!({"kind": "user", "text": "the code is hunter2-very-secret"}));
    t.app.vault.set(&t.a.0, "PASS", "hunter2-very-secret", "approved").unwrap();
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/threads/orchestrator/messages", t.a.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    assert!(!b.contains("hunter2-very-secret"), "{b}");
}

/// Design §6.3 over every v1 route: no agent credential authenticates, and nothing changes.
#[tokio::test]
async fn v1_refuses_agent_credentials() {
    use base64::Engine;
    let t = serve("agentcreds").await;
    let c = t.pair(30, &[("*", &["status", "read", "stop", "act"]), (&t.a.1, &["chat"])], false);
    t.app.create_thread(&t.a.0, "worker-a", None, None, None, None).unwrap();
    let secret = t.app.mcp_secret("worker-a");
    let token = "t".repeat(40);
    let hdr = crate::app::MCP_SECRET_HEADER;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let state = |app: &App| {
        let st = app.store.lock().unwrap();
        // Bad signatures under the real id may mark it suspect: that's not a change by it.
        let clients: Vec<_> = st.clients.iter().cloned().map(|mut c| { c.suspect_since = None; c.last_used_at = 0; c }).collect();
        let needs = st.needs.iter().filter(|n| !n.title.contains("bad signatures")).count();
        let audit: String = std::fs::read_to_string(app.paths.data_dir.join("queue/audit.log")).unwrap_or_default().lines().filter(|l| !l.contains("CLIENT_SUSPECT")).map(|l| format!("{l}\n")).collect();
        format!("{}|{audit}|{:?}|{:?}", serde_json::to_string(&clients).unwrap(), needs, st.projects.values().map(|n| (n.paused, n.outbound_paused)).collect::<Vec<_>>())
    };
    let before = state(&t.app);
    let mut rx = t.app.hub.subscribe_all();
    let ts = crate::store::now() as i64;
    for r in ROUTES {
        let path = r.path.replace("{ws}", &t.a.1).replace("{t}", "worker-a").replace("{item}", "q1").replace("{name}", "x.png").replace("{mid}", "1").replace("{id}", "1").replace("{target}", "outbound").replace("{action}", "done");
        let path = format!("/api/v1{}", if path == "/" { String::new() } else { path });
        let body = if r.method == "GET" || r.method == "DELETE" { String::new() } else { "{}".into() };
        let msg = super::clients::req_string(&t.install, &c.id, r.method, &path, &crate::phone::sha256_hex(&body), &ts.to_string(), "agent-nonce-0123456789");
        let orch = |sig: &str| format!("Authorization: Orch-Sig v=1,client={},ts={ts},nonce=agent-nonce-0123456789,sig={sig}\r\n", c.id);
        let cases = [
            ("(a) X-Orch-Token", path.clone(), format!("X-Orch-Token: {token}\r\n")),
            ("(b) the MCP secret header", path.clone(), format!("{hdr}: {secret}\r\n")),
            ("(c) Bearer MCP secret", path.clone(), format!("Authorization: Bearer {secret}\r\n")),
            ("(d) HMAC under the token", path.clone(), orch(&b64(&hmac(token.as_bytes(), &msg)))),
            ("(e) HMAC under the MCP secret", path.clone(), orch(&b64(&hmac(secret.as_bytes(), &msg)))),
            ("(f) ?t=<token>", format!("{path}{}t={token}", if path.contains('?') { "&" } else { "?" }), String::new()),
        ];
        for (what, target, headers) in cases {
            let (code, _, b) = raw(t.port, r.method, &target, &headers, &body).await;
            assert_eq!(code, 401, "{} {} {what}: {b}", r.method, r.path);
            // An HMAC under the real client's id is a bad signature, not an unknown client;
            // an intent-only route takes no request auth at all.
            if what.starts_with("(d)") || what.starts_with("(e)") {
                let want = if matches!(r.auth, super::routes::Auth::Intent(_)) { "intent_required" } else { "bad_signature" };
                assert_eq!(j(&b)["error"], want, "{} {} {what}: {b}", r.method, r.path);
            }
        }
    }
    assert_eq!(state(&t.app), before, "a refused request changed something");
    while let Ok(l) = rx.try_recv() {
        // The one suspect heads-up (S1) from the bad signatures under the real id is expected.
        if l.contains("needs_you") || l.contains("bad signatures") || l.contains("\"kind\":\"state\"") {
            continue;
        }
        panic!("a refused request sent an event: {l}");
    }
}

fn hmac(key: &[u8], msg: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut k = if key.len() > 64 { Sha256::digest(key).to_vec() } else { key.to_vec() };
    k.resize(64, 0);
    let inner = Sha256::new().chain_update(k.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>()).chain_update(msg).finalize();
    Sha256::new().chain_update(k.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>()).chain_update(inner).finalize().to_vec()
}

fn set_pauses(t: &T, ws: &str, paused: bool, outbound: bool) {
    let mut st = t.app.store.lock().unwrap();
    let n = st.notes_mut(ws);
    n.paused = paused;
    n.outbound_paused = outbound;
}

/// An unsigned pause is the client's, never the user's (S7); resuming is the window's;
/// the kill switch touches only the client's granted workspaces (S8).
#[tokio::test]
async fn pauses_and_kill_switch_are_the_clients() {
    let t = serve("pause").await;
    let c = t.pair(40, &[(&t.a.1, &["stop"])], false);
    set_pauses(&t, &t.a.0, false, false);
    set_pauses(&t, &t.b.0, false, false);
    let mut rx = t.app.hub.subscribe_all();
    let (code, _, b) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/pauses/workspace", t.a.1), r#"{"paused":true}"#, "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let fp = t.app.store.lock().unwrap().clients[0].fingerprint.clone();
    assert_eq!((v["by"].as_str(), v["via"].as_str()), (Some("client"), Some(format!("client:{fp}").as_str())));
    let mut ev = None;
    while let Ok(l) = rx.try_recv() {
        if l.contains("\"pause_changed\"") {
            ev = Some(j(&l));
        }
    }
    let ev = ev.expect("a pause_changed event");
    assert_eq!(ev["by"], "client");
    assert_eq!(ev["via"], format!("client:{fp}"));
    let audit = std::fs::read_to_string(std::path::Path::new(&t.a.0).join("queue/audit.log")).unwrap();
    assert!(audit.contains(&format!("WORKSPACE PAUSED by=client via=client:{fp}")), "{audit}");
    assert!(!audit.contains("by=user"));
    let (code, _, b) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/pauses/workspace", t.a.1), r#"{"paused":false}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("window_only")));
    assert!(t.app.is_paused(&t.a.0));
    // Unknown body fields are refused (R8).
    let (code, _, _) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/pauses/workspace", t.a.1), r#"{"paused":true,"by":"user"}"#, "").await;
    assert_eq!(code, 400);
    // Kill switch: A only.
    let (code, _, b) = t.req(&c, "PUT", "/api/v1/kill-switch", r#"{"on":true}"#, "").await;
    assert_eq!(code, 200, "{b}");
    let (a, bb) = {
        let st = t.app.store.lock().unwrap();
        (st.notes(&t.a.0).unwrap().outbound_paused, st.notes(&t.b.0).unwrap().outbound_paused)
    };
    assert!(a && !bb, "the kill switch reached a workspace outside the grants");
    assert!(!t.app.outbound_paused_all());
    let (code, _, b) = t.req(&c, "PUT", "/api/v1/kill-switch", r#"{"on":true,"scope":"all"}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("missing_scope")));
    // The kill switch off is a phone-signed kill_all only (0.7.2b), never request auth.
    let (code, _, b) = t.req(&c, "PUT", "/api/v1/kill-switch", r#"{"on":false}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")));
    // Phone switches: off only.
    let (code, _, b) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/phone", t.a.1), r#"{"feed":true}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("window_only")));
    let (code, _, b) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/phone", t.a.1), r#"{"feed":false}"#, "").await;
    assert_eq!(code, 200, "{b}");
    assert!(!t.app.store.lock().unwrap().notes(&t.a.0).unwrap().phone_feed);
    // B isn't in the grants: 404.
    let (code, _, _) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/pauses/workspace", t.b.1), r#"{"paused":true}"#, "").await;
    assert_eq!(code, 404);
}

/// An unsigned send doesn't run while paused and is recorded via the client (B1); a
/// repeated turn_id starts nothing (§4); queued routes act on the client's own messages
/// only, and held messages stay held (N1). A write retried with its nonce gets its first
/// reply (S12); the nonce on another write is a replay.
#[tokio::test]
async fn chat_is_via_client_and_held_while_paused() {
    let t = serve("chat").await;
    let x = t.pair(41, &[(&t.a.1, &["read", "chat"])], false);
    let y = t.pair(42, &[(&t.a.1, &["read", "chat"])], false);
    let fp = t.app.store.lock().unwrap().clients.iter().find(|c| c.id == x.id).unwrap().fingerprint.clone();
    let send = format!("/api/v1/workspaces/{}/threads/orchestrator/messages", t.a.1);
    let body = r#"{"text":"please check the shop","turn_id":"turn-x-0001"}"#;
    let ts = crate::store::now() as i64;
    let n = nonce();
    let (code, _, b1) = t.req_at(&x, "POST", &send, body, "", ts, &n).await;
    assert_eq!(code, 200, "{b1}");
    let v = j(&b1);
    assert_eq!((v["dup"].as_bool(), v["delivery"].as_str(), v["held"].as_bool()), (Some(false), Some("held"), Some(true)));
    assert_eq!(t.app.queued_senders(&t.a.1), vec![format!("client:{fp}")]);
    assert!(!t.app.v1_running_in(&t.a.0), "a client message ran in a paused workspace");
    // The same write with the same nonce: its stored first reply (dup false, not true).
    let (code, _, b2) = t.req_at(&x, "POST", &send, body, "", ts, &n).await;
    assert_eq!((code, b2.clone()), (200, b1.clone()));
    let (code, _, b) = t.req_at(&x, "POST", &send, r#"{"text":"other","turn_id":"turn-x-0002"}"#, "", ts, &n).await;
    assert_eq!((code, j(&b)["error"].clone()), (409, json!("replayed_nonce")));
    // A new nonce, same turn_id: dup, and nothing more is queued.
    let (code, _, b) = t.req(&x, "POST", &send, body, "").await;
    assert_eq!(code, 200, "{b}");
    assert_eq!(j(&b)["dup"], true);
    assert_eq!(t.app.queued_senders(&t.a.1).len(), 1);
    // Queued: X sees its own, Y sees none and can't touch X's or the window's.
    let q = format!("/api/v1/workspaces/{}/threads/orchestrator/queued", t.a.1);
    let (_, _, b) = t.req(&x, "GET", &q, "", "").await;
    let mine = j(&b)["data"].as_array().unwrap().clone();
    assert_eq!(mine.len(), 1);
    let id = mine[0]["id"].as_str().unwrap().to_string();
    let (_, _, b) = t.req(&y, "GET", &q, "", "").await;
    assert!(j(&b)["data"].as_array().unwrap().is_empty());
    let win = t.app.queue_for_test(&t.a.1, "orchestrator", "window side");
    for target in [&id, &win] {
        let (code, _, b) = t.req(&y, "POST", &format!("{q}/{target}/now"), "", "").await;
        assert_eq!((code, j(&b)["error"].clone()), (404, json!("no_item")), "now {target}");
        let (code, _, _) = t.req(&y, "DELETE", &format!("{q}/{target}"), "", "").await;
        assert_eq!(code, 404, "delete {target}");
    }
    let (code, _, b) = t.req(&x, "POST", &format!("{q}/{win}/now"), "", "").await;
    assert_eq!(code, 404, "the window's message: {b}");
    // X's own `now` while paused: 409, and it stays held.
    let (code, _, b) = t.req(&x, "POST", &format!("{q}/{id}/now"), "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (409, json!("workspace_paused")));
    assert_eq!(t.app.queued_senders(&t.a.1).len(), 2);
    // Y's clear leaves X's; X's clear removes only its own.
    let (_, _, b) = t.req(&y, "DELETE", &q, "", "").await;
    assert_eq!(j(&b)["removed"], 0);
    // (X has used its write burst: let a token refill.)
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (_, _, b) = t.req(&x, "DELETE", &q, "", "").await;
    assert_eq!(j(&b)["removed"], 1);
    assert_eq!(t.app.queued_senders(&t.a.1), vec!["orchestrator".to_string()]);
    // No chat grant: 403.
    let r = t.pair(43, &[(&t.a.1, &["read"])], false);
    let (code, _, b) = t.req(&r, "POST", &send, r#"{"text":"hi","turn_id":"turn-r-0001"}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("missing_scope")));
}

fn need(id: &str, ws: &str, kind: &str, priority: &str) -> crate::needs::Need {
    serde_json::from_value(json!({"id": id, "workspace": ws, "kind": kind, "title": format!("entry {id}"), "priority": priority, "source": "worker-z", "status": "open", "created_at": crate::store::now(),
        "plan": {"steps": [{"action": "click it", "expect": "it works"}], "if_stuck": "", "done_when": "done"}})).unwrap()
}

/// Needs you: a non-alert done works, an alert gives intent_required, decision and
/// manual entries use_queue_route; `stuck` text never reaches a push (R11).
#[tokio::test]
async fn needs_actions_respect_alerts() {
    let t = serve("needs").await;
    let c = t.pair(44, &[(&t.a.1, &["read", "act"])], false);
    {
        let mut st = t.app.store.lock().unwrap();
        st.needs.push(need("n_plain", &t.a.0, "action", "normal"));
        st.needs.push(need("n_alert", &t.a.0, "action", "urgent"));
        st.needs.push(need("n_paid", &t.a.0, "heads_up", "normal"));
        st.needs.last_mut().unwrap().source = "payment".into();
        st.needs.push(need("manual:q9", &t.a.0, "manual", "normal"));
    }
    let base = format!("/api/v1/workspaces/{}/needs", t.a.1);
    for (id, want) in [("n_alert", (401, "intent_required")), ("n_paid", (401, "intent_required")), ("manual:q9", (409, "use_queue_route"))] {
        let (code, _, b) = t.req(&c, "POST", &format!("{base}/{id}/done"), "", "").await;
        assert_eq!((code, j(&b)["error"].clone()), (want.0, json!(want.1)), "{id}");
    }
    let mut rx = t.app.hub.subscribe_all();
    let (code, _, b) = t.req(&c, "POST", &format!("{base}/n_plain/stuck"), r#"{"step":0,"note":"STUCKNOTE-7731"}"#, "").await;
    assert_eq!(code, 200, "{b}");
    assert!(!crate::notify::recorded().iter().any(|(_, ti, bo)| ti.contains("STUCKNOTE-7731") || bo.contains("STUCKNOTE-7731")), "stuck text was pushed");
    while let Ok(l) = rx.try_recv() {
        assert!(!(l.contains("\"push\"") && l.contains("STUCKNOTE-7731")), "stuck text in a push event: {l}");
    }
    let (code, _, b) = t.req(&c, "POST", &format!("{base}/n_plain/done"), "", "").await;
    assert_eq!(code, 200, "{b}");
    assert!(t.app.store.lock().unwrap().needs.iter().any(|n| n.id == "n_plain" && n.status == "done"));
    let (code, _, b) = t.req(&c, "POST", &format!("{base}/n_gone/done"), "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (404, json!("no_need")));
}

/// Event visibility (S9): nothing of B for an A client, status-only counters without
/// text, no-workspace events to `"*"` read only, client_enrolled to all.
#[test]
fn event_visibility() {
    use super::clients::Client;
    use super::v1_events::visible;
    let (app, _, id) = crate::app::v1_test_app();
    let cl = |g: &[(&str, &[&str])]| Client { id: "c_X".into(), grants: g.iter().map(|(w, s)| (w.to_string(), s.iter().map(|x| x.to_string()).collect())).collect(), ..Default::default() };
    let reader = cl(&[(&id, &["read"])]);
    let status = cl(&[(&id, &["status"])]);
    let star = cl(&[("*", &["read"])]);
    let kill = json!({"kind": "business", "ws": id, "event": "kill_switch", "paused": true, "by": "client", "via": "client:F", "scope": "workspace", "text": "Kill switch on by someone"}).to_string();
    let other = json!({"kind": "business", "ws": "orchestrator-bbbbbbbb", "event": "item_created", "text": "B's item"}).to_string();
    let item = json!({"kind": "business", "ws": id, "event": "item_created", "text": "A's item"}).to_string();
    let nows = json!({"kind": "v1", "event": "settings_changed"}).to_string();
    let enrolled = json!({"kind": "v1", "event": "client_enrolled", "name": "n", "fp": "F"}).to_string();
    let none = None;
    assert!(visible(&app, &reader, &other, &none).is_none(), "B reached an A client");
    assert_eq!(visible(&app, &reader, &kill, &none).unwrap().1["text"], "Kill switch on by someone");
    let (name, d) = visible(&app, &status, &kill, &none).unwrap();
    assert_eq!(name, "kill_switch");
    assert!(d.get("text").is_none(), "{d}");
    assert_eq!(d["paused"], true);
    assert!(visible(&app, &status, &item, &none).is_none(), "status got a non-counter event");
    assert!(visible(&app, &reader, &nows, &none).is_none());
    assert!(visible(&app, &star, &nows, &none).is_some());
    assert!(visible(&app, &status, &enrolled, &none).is_some());
    let only = Some(vec!["item_created".to_string()]);
    assert!(!super::v1_events::wanted(&only, "kill_switch"));
    assert!(super::v1_events::wanted(&only, "item_created") && super::v1_events::wanted(&none, "kill_switch"));
    assert!(super::v1_events::wanted(&only, "client_revoked"), "a revoke always goes out");
}

/// The SSE stream end to end: signed, filtered, and closed by the client's revoke.
#[tokio::test]
async fn events_stream_live() {
    let t = serve("sse").await;
    let c = t.pair(45, &[(&t.a.1, &["read", "stop"])], false);
    set_pauses(&t, &t.a.0, false, false);
    let mut st = super::v1_stream_tests::open(&t, &c, "/api/v1/events").await;
    t.app.business_event(&t.b.0, "item_created", None, json!({"text": "from B"}));
    let (code, _, b) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/pauses/outbound", t.a.1), r#"{"paused":true}"#, "").await;
    assert_eq!(code, 200, "{b}");
    t.app.client_revoke(&c.id, &crate::api::By::window_for_test()).unwrap();
    let evs = st.until("event: client_revoked").await;
    let names: Vec<&str> = evs.iter().map(|(n, _)| n.as_str()).collect();
    assert!(names.contains(&"kill_switch") && names.contains(&"pause_changed"), "{evs:?}");
    assert_eq!(names.last(), Some(&"client_revoked"), "{evs:?}");
    assert!(!format!("{evs:?}").contains("from B"), "{evs:?}");
}

/// The client's name is the one typed in the window, never one from the bundle.
#[test]
fn client_name_comes_from_the_window() {
    let (app, _, id) = crate::app::v1_test_app();
    let line = app.client_enroll_begin("Typed In Window", "pc", None).unwrap();
    let parts: Vec<&str> = line.split(':').collect();
    let mut b: Value = serde_json::from_str(&bundle(parts[2], parts[3], &key(46), None)).unwrap();
    b["name"] = json!("From The Bundle");
    assert!(app.client_enroll_bundle(&b.to_string()).is_err(), "a bundle may not name the client");
    let shown = app.client_enroll_bundle(&bundle(parts[2], parts[3], &key(46), None)).unwrap();
    let c = app.client_enroll_confirm(shown["fingerprint"].as_str().unwrap(), &BTreeMap::from([(id, vec!["status".to_string()])]), None).unwrap();
    assert_eq!(c["name"], "Typed In Window");
}

/// The pairing announcement goes out in busy mode and with digests on (§1.3).
#[test]
fn announcement_ignores_busy_and_digests() {
    let (app, ws, _) = crate::app::v1_test_app();
    app.store.lock().unwrap().notes_mut(&ws).notify_phone = "ntfy".into();
    app.vault.set(&ws, "NTFY_TOPIC", "topic-for-test", "approved").unwrap();
    app.set_busy(true, 60.0, "user");
    app.set_digests_in(&ws, vec!["09:00".into()]).unwrap();
    let name = format!("Announce {}", rand::random::<u32>());
    let line = app.client_enroll_begin(&name, "pc", None).unwrap();
    let parts: Vec<&str> = line.split(':').collect();
    let shown = app.client_enroll_bundle(&bundle(parts[2], parts[3], &key(47), None)).unwrap();
    app.client_enroll_confirm(shown["fingerprint"].as_str().unwrap(), &BTreeMap::from([("*".to_string(), vec!["status".to_string()])]), None).unwrap();
    let rec = crate::notify::recorded();
    assert!(rec.iter().any(|(k, _, b)| k == "push:ntfy" && b.contains(&name)), "no push: {rec:?}");
    assert!(rec.iter().any(|(k, _, b)| k == "toast" && b.contains(&name)), "no toast");
}

/// A valid signature sent with the shared token (header or ?t=) gets exactly what the
/// signature alone gets: the token adds nothing.
#[tokio::test]
async fn the_token_adds_nothing_to_a_signed_request() {
    let t = serve("tokenplus").await;
    let c = t.pair(48, &[(&t.a.1, &["status"])], false);
    let token = "t".repeat(40);
    let snap = format!("/api/v1/workspaces/{}/snapshot", t.a.1);
    for (target, extra) in [(snap.clone(), format!("X-Orch-Token: {token}\r\n")), (format!("{snap}?t={token}"), String::new())] {
        let (code, _, b) = t.req(&c, "GET", &target, "", &extra).await;
        assert_eq!((code, j(&b)["error"].clone()), (403, json!("missing_scope")), "{target}: {b}");
    }
    let (code, _, b) = t.req(&c, "PUT", &format!("/api/v1/workspaces/{}/pauses/workspace", t.a.1), r#"{"paused":true}"#, &format!("X-Orch-Token: {token}\r\n")).await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("missing_scope")), "{b}");
}

/// Tool-permission and effort prompts (Allow, Always allow) are the window's only (B1):
/// left out of `questions`, and answering or dismissing one gives 403 window_only.
#[tokio::test]
async fn permission_prompts_are_window_only() {
    let t = serve("perm").await;
    let c = t.pair(46, &[(&t.a.1, &["read", "act", "chat"])], false);
    let qs = json!([{"question": "Allow Bash: rm -rf build?", "options": [{"label": "Allow"}, {"label": "Always allow"}, {"label": "Deny"}]}]);
    {
        let mut st = t.app.store.lock().unwrap();
        let mut p = need("n_perm", &t.a.0, "question", "today");
        p.permission = true;
        p.questions = qs.clone();
        p.ref_id = "ask-perm-1".into();
        st.needs.push(p);
        let mut q = need("n_q", &t.a.0, "question", "today");
        q.questions = json!([{"question": "Which colour?", "options": [{"label": "Red"}]}]);
        q.ref_id = "ask-q-1".into();
        st.needs.push(q);
    }
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{}/questions", t.a.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    let ids: Vec<String> = j(&b)["data"].as_array().unwrap().iter().map(|n| n["id"].as_str().unwrap().to_string()).collect();
    assert_eq!(ids, vec!["n_q".to_string()], "a permission prompt was listed");
    let mut n = 0;
    for choice in ["Allow", "Always allow"] {
        for route in ["questions", "needs"] {
            let body = json!({"answers": [{"selected": [choice]}]}).to_string();
            let (code, _, b) = t.req(&c, "POST", &format!("/api/v1/workspaces/{}/{route}/n_perm/answer", t.a.1), &body, "").await;
            assert_eq!((code, j(&b)["error"].clone()), (403, json!("window_only")), "{choice} via {route}");
            n += 1;
            if n % 4 == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
            }
        }
    }
    let (code, _, b) = t.req(&c, "POST", &format!("/api/v1/workspaces/{}/needs/n_perm/dismiss", t.a.1), "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (403, json!("window_only")));
    assert!(t.app.store.lock().unwrap().needs.iter().any(|n| n.id == "n_perm" && n.status == "open"));
}

/// A client's Needs you action is recorded as the client's and worded as its, never as
/// the user's words (S1).
#[tokio::test]
async fn client_need_actions_are_not_the_users() {
    let t = serve("needby").await;
    let c = t.pair(47, &[(&t.a.1, &["read", "act"])], false);
    {
        let mut st = t.app.store.lock().unwrap();
        st.needs.push(need("n_one", &t.a.0, "action", "normal"));
        st.needs.push(need("n_two", &t.a.0, "action", "normal"));
        let mut e = need("n_empty", &t.a.0, "action", "normal");
        e.plan.as_mut().unwrap().steps.clear();
        st.needs.push(e);
    }
    let base = format!("/api/v1/workspaces/{}/needs", t.a.1);
    let (code, _, b) = t.req(&c, "POST", &format!("{base}/n_one/done"), r#"{"note":"NOTE-DONE-1"}"#, "").await;
    assert_eq!(code, 200, "{b}");
    let (code, _, b) = t.req(&c, "POST", &format!("{base}/n_two/stuck"), r#"{"step":0,"note":"NOTE-STUCK-2"}"#, "").await;
    assert_eq!(code, 200, "{b}");
    // An entry whose plan has no steps: an error, not a panic.
    let (code, _, b) = t.req(&c, "POST", &format!("{base}/n_empty/stuck"), "", "").await;
    assert_eq!(code, 409, "{b}");
    let st = t.app.store.lock().unwrap().needs.iter().find(|n| n.id == "n_one").cloned().unwrap();
    assert_eq!((st.status.as_str(), st.closed_by.as_str()), ("done", "client"));
    let texts = t.app.agent_texts_for_test(&t.a.1).join("\n");
    assert!(texts.contains("a paired API client (client 47) marked \"entry n_one\""), "{texts}");
    assert!(texts.contains("Note (via client 47): NOTE-DONE-1"), "{texts}");
    assert!(texts.contains("a paired API client (client 47) marked this step stuck"), "{texts}");
    assert!(texts.contains("Note (via client 47): NOTE-STUCK-2"), "{texts}");
    assert!(!texts.contains("[done by the user]") && !texts.contains("[the user is stuck]") && !texts.contains("Their note"), "{texts}");
}

/// Edit: only the client's latest stretch (409 not_latest when anyone else wrote after),
/// and only the client's own running turn is stopped (S2).
#[tokio::test]
async fn edit_only_own_latest_and_own_turn() {
    let t = serve("edit").await;
    let c = t.pair(48, &[(&t.a.1, &["read", "chat"])], false);
    let fp = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().fingerprint.clone();
    let key = t.a.1.clone();
    let o = format!("client:{fp}");
    t.app.hub.emit(&key, json!({"kind": "user", "sender": o, "text": "first", "turn_id": "turn-e-0001", "resume_at": null}));
    let mid = t.app.hub.page(&key, None, None, 1).latest;
    let url = format!("/api/v1/workspaces/{}/threads/orchestrator/messages/{mid}", t.a.1);
    // The window's turn is running: an edit doesn't stop it.
    t.app.hub.turn_start(&key, "w-window-turn");
    let (code, _, b) = t.req(&c, "PATCH", &url, r#"{"text":"first, edited"}"#, "").await;
    assert_eq!(code, 200, "{b}");
    assert_eq!(j(&b)["stopped"], false);
    // Its own turn: stopped.
    t.app.hub.turn_start(&key, "turn-e-0001");
    let (code, _, b) = t.req(&c, "PATCH", &url, r#"{"text":"first, edited again"}"#, "").await;
    assert_eq!(code, 200, "{b}");
    assert_eq!(j(&b)["stopped"], true);
    t.app.hub.turn_end(&key);
    // The user wrote after it: refused, so the user's turn isn't wiped.
    t.app.hub.emit(&key, json!({"kind": "user", "sender": "you", "text": "mine", "resume_at": null}));
    let (code, _, b) = t.req(&c, "PATCH", &url, r#"{"text":"third try"}"#, "").await;
    assert_eq!((code, j(&b)["error"].clone()), (409, json!("not_latest")));
    // Someone else's message: 404.
    let theirs = t.app.hub.page(&key, None, None, 1).latest;
    tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    let (code, _, _) = t.req(&c, "PATCH", &format!("/api/v1/workspaces/{}/threads/orchestrator/messages/{theirs}", t.a.1), r#"{"text":"x"}"#, "").await;
    assert_eq!(code, 404);
}

/// A new thread: 201; a taken name, here or in a workspace the client can't see, gives
/// the same generic conflict.
#[tokio::test]
async fn thread_create_hides_other_workspaces_names() {
    let t = serve("tcreate").await;
    let c = t.pair(49, &[(&t.a.1, &["read", "chat"])], false);
    t.app.create_thread(&t.b.0, "beta-hidden", None, None, None, None).unwrap();
    let url = format!("/api/v1/workspaces/{}/threads", t.a.1);
    let (code, _, b) = t.req(&c, "POST", &url, r#"{"name":"alpha-one"}"#, "").await;
    assert_eq!(code, 201, "{b}");
    let (c1, _, b1) = t.req(&c, "POST", &url, r#"{"name":"alpha-one"}"#, "").await;
    let (c2, _, b2) = t.req(&c, "POST", &url, r#"{"name":"beta-hidden"}"#, "").await;
    assert_eq!((c1, c2), (409, 409));
    let strip = |b: &str| { let mut v = j(b); v.as_object_mut().unwrap().remove("request_id"); v };
    assert_eq!(strip(&b1), strip(&b2), "the reply tells a hidden name from a visible one");
    assert!(!b2.contains("beta-hidden"), "{b2}");
}

/// Digest now uses the route's workspace (S3); it and the test notification run at most
/// once a minute per workspace (S5).
#[tokio::test]
async fn send_now_and_test_notification() {
    let t = serve("sendnow").await;
    let c = t.pair(50, &[(&t.b.1, &["read", "act"])], false);
    let d = format!("/api/v1/workspaces/{}/digests/send-now", t.b.1);
    let (code, _, b) = t.req(&c, "POST", &d, "", "").await;
    assert_eq!(code, 200, "{b}");
    {
        let st = t.app.store.lock().unwrap();
        assert!(st.notes(&t.b.0).is_some_and(|n| n.digest_last > 0.0), "B's digest didn't go out");
        assert!(st.notes(&t.a.0).is_none_or(|n| n.digest_last == 0.0), "the window's workspace's digest went out");
    }
    let (code, head, b) = t.req(&c, "POST", &d, "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (429, json!("rate_limited")));
    assert!(head.to_lowercase().contains("retry-after"), "{head}");
    let n = format!("/api/v1/workspaces/{}/notifications/test", t.b.1);
    let (code, _, b) = t.req(&c, "POST", &n, "", "").await;
    assert_eq!(code, 200, "{b}");
    let (code, _, b) = t.req(&c, "POST", &n, "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (429, json!("rate_limited")));
}

/// Stream slots (S4): 4 per client and 32 in all.
#[test]
fn stream_caps() {
    let v = crate::app::V1::default();
    for _ in 0..crate::app::STREAMS_PER_CLIENT {
        assert!(v.stream_open("c_a"));
    }
    assert!(!v.stream_open("c_a"));
    v.stream_close("c_a");
    assert!(v.stream_open("c_a"));
    let mut n = crate::app::STREAMS_PER_CLIENT;
    let mut i = 0;
    while n < crate::app::STREAMS_TOTAL {
        assert!(v.stream_open(&format!("c_{}", i / 4)));
        i += 1;
        n += 1;
    }
    assert!(!v.stream_open("c_new"), "over the total");
}

/// Events of an unknown thread are dropped, never shown as the window's workspace's; an
/// orchestrator's events name it `orchestrator`.
#[test]
fn unknown_threads_dropped_and_orchestrator_alias() {
    use super::clients::Client;
    use super::v1_events::visible;
    let (app, _, id) = crate::app::v1_test_app();
    let c = Client { id: "c_X".into(), grants: [(id.clone(), vec!["read".to_string()])].into_iter().collect(), ..Default::default() };
    let none = None;
    let unknown = json!({"kind": "v1", "event": "turn_ended", "thread": "no-such-thread", "turn_id": "t1"}).to_string();
    assert!(visible(&app, &c, &unknown, &none).is_none());
    let delta = json!({"kind": "delta", "thread": "no-such-thread", "turn_id": "t1", "n": 1, "text": "x"}).to_string();
    assert!(visible(&app, &c, &delta, &none).is_none());
    app.claim_orchestrator(&app.workspace());
    let orch = json!({"kind": "v1", "event": "turn_ended", "thread": id, "turn_id": "t1"}).to_string();
    let (_, d) = visible(&app, &c, &orch, &none).expect("the orchestrator's event");
    assert_eq!(d["thread"], "orchestrator");
}

/// Attachments: only media saved for this workspace's threads, sent on by canonical path.
#[tokio::test]
async fn attachments_are_this_workspaces_media() {
    let t = serve("attach").await;
    let c = t.pair(51, &[(&t.a.1, &["read", "chat"])], false);
    let f = t.app.hub.media_dir.join("1795887000123-9.png");
    std::fs::write(&f, b"png").unwrap();
    let p = f.to_string_lossy().to_string();
    let send = format!("/api/v1/workspaces/{}/threads/orchestrator/messages", t.a.1);
    let body = |tid: &str| json!({"text": "see this", "turn_id": tid, "attachments": [p]}).to_string();
    // Saved for B's orchestrator only: not A's.
    t.app.hub.record_media(&t.b.1, &p);
    let (code, _, b) = t.req(&c, "POST", &send, &body("turn-at-0001"), "").await;
    assert_eq!((code, j(&b)["error"].clone()), (404, json!("no_attachment")));
    t.app.hub.record_media(&t.a.1, &p);
    let (code, _, b) = t.req(&c, "POST", &send, &body("turn-at-0002"), "").await;
    assert_eq!(code, 200, "{b}");
    let canon = f.canonicalize().unwrap().to_string_lossy().to_string();
    let canon = canon.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(canon);
    assert!(!canon.starts_with(r"\\"), "{canon}");
    let q = t.app.last_queued_attach_for_test(&t.a.1);
    assert_eq!(q, vec![canon]);
    let (code, _, _) = t.req(&c, "POST", &send, &json!({"text": "x", "turn_id": "turn-at-0003", "attachments": ["C:/Windows/win.ini"]}).to_string(), "").await;
    assert_eq!(code, 404);
}

/// N1: a client's live answer reaches the agent labelled as the client's, and a `via`
/// sent inside the answers is dropped (the window's answers stay plain).
#[tokio::test]
async fn a_clients_live_answer_is_labelled_for_the_agent() {
    let t = serve("answervia").await;
    let c = t.pair(52, &[(&t.a.1, &["read", "chat"])], false);
    let qs = json!([{"question": "Which colour?", "options": [{"label": "Red"}, {"label": "Blue"}]}]);
    let ask = |app: Arc<App>, key: String, qs: Value| tokio::spawn(async move { app.ask_user(&key, qs).await });
    let wait_need = |app: Arc<App>| async move {
        for _ in 0..50 {
            if let Some(n) = app.store.lock().unwrap().needs.iter().find(|n| n.kind == "question" && n.status == "open") {
                return n.id.clone();
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("no question entry");
    };
    let h = ask(t.app.clone(), t.a.1.clone(), qs.clone());
    let id = wait_need(t.app.clone()).await;
    let body = json!({"answers": [{"selected": ["Red"], "via": "the user"}]}).to_string();
    let (code, _, b) = t.req(&c, "POST", &format!("/api/v1/workspaces/{}/questions/{id}/answer", t.a.1), &body, "").await;
    assert_eq!(code, 200, "{b}");
    let answers = h.await.unwrap().unwrap();
    assert_eq!(crate::mcp::answer_text(&qs, &answers), "Q: Which colour?\nA (via client 52, not the user): Red");
    // The window's answer, even with a forged via: plain.
    let h = ask(t.app.clone(), t.a.1.clone(), qs.clone());
    let id = wait_need(t.app.clone()).await;
    t.app.need_user(&crate::api::By::window_for_test(), "answer", &id, None, &json!({"answers": [{"selected": ["Blue"], "via": "Stream Deck"}]})).unwrap();
    let answers = h.await.unwrap().unwrap();
    assert_eq!(crate::mcp::answer_text(&qs, &answers), "Q: Which colour?\nA: Blue");
}

/// N2: a client's edit that waited (here while the business workspace was paused) is
/// dropped when it comes up if the user wrote after the edited message, with a notice in
/// the chat; the queue is left empty and no turn runs.
#[tokio::test]
async fn a_held_edit_never_wipes_the_users_turns() {
    let t = serve("heldedit").await;
    // Never a real CLI, even if the check failed.
    t.app.settings.write().unwrap().cli_path = "C:/no/such/fake-claude.cmd".into();
    let c = t.pair(53, &[(&t.a.1, &["read", "chat"])], false);
    let fp = t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().fingerprint.clone();
    let key = t.a.1.clone();
    t.app.hub.emit(&key, json!({"kind": "user", "sender": format!("client:{fp}"), "via": "client 53", "text": "first", "turn_id": "turn-h-0001", "resume_at": null}));
    let mid = t.app.hub.page(&key, None, None, 1).latest;
    let (code, _, b) = t.req(&c, "PATCH", &format!("/api/v1/workspaces/{}/threads/orchestrator/messages/{mid}", t.a.1), r#"{"text":"first, edited"}"#, "").await;
    assert_eq!(code, 200, "{b}");
    assert_eq!(j(&b)["held"], true);
    assert_eq!(t.app.queued_senders(&key), vec![format!("client:{fp}")], "the edit waits while paused");
    // The user writes while it waits (their own messages run while paused).
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    t.app.hub.emit(&key, json!({"kind": "user", "sender": "you", "text": "my own turn", "resume_at": null}));
    // Resumed: the worker picks the edit up and drops it.
    t.app.set_workspace_paused(&crate::api::By::window_for_test(), &t.a.0, false).unwrap();
    let mut notice = None;
    for _ in 0..100 {
        notice = t.app.hub.history(&key, 50).into_iter().find(|e| e["kind"] == "notice" && e["text"].as_str().is_some_and(|s| s.contains("edit from client 53 was dropped")));
        if notice.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(notice.is_some(), "no notice: {:?}", t.app.hub.history(&key, 10));
    assert!(t.app.queued_senders(&key).is_empty());
    assert!(!t.app.v1_running_in(&t.a.0), "the dropped edit started a turn");
}

/// N2 (unpaused): the worker's check itself: a client's fork with a later line from
/// anyone else would wipe it; its own later lines or the window's forks don't count.
#[test]
fn fork_check_sees_other_senders_only() {
    let (app, _, key) = crate::app::v1_test_app();
    let ts = app.hub.emit(&key, json!({"kind": "user", "sender": "client:AAAAA-BBBBB", "text": "a", "resume_at": null}));
    let fork = |sender: &str| crate::app::Queued { text: "edit".into(), sender: sender.into(), fork: Some(crate::app::Fork { at_ts: ts, resume_at: None }), ..Default::default() };
    std::thread::sleep(std::time::Duration::from_millis(5));
    app.hub.emit(&key, json!({"kind": "user", "sender": "client:AAAAA-BBBBB", "text": "b", "resume_at": null}));
    assert!(!app.fork_would_wipe_others(&key, &fork("client:AAAAA-BBBBB")));
    std::thread::sleep(std::time::Duration::from_millis(5));
    app.hub.emit(&key, json!({"kind": "user", "sender": "you", "text": "c", "resume_at": null}));
    assert!(app.fork_would_wipe_others(&key, &fork("client:AAAAA-BBBBB")));
    assert!(!app.fork_would_wipe_others(&key, &fork("you")), "the window's own edit is the user's call");
}

/// Attachments: at most 10, and a file recorded for another workspace can't be attached
/// even when its name is typed into this workspace's chat.
#[tokio::test]
async fn attachments_capped_and_indexed_per_workspace() {
    let t = serve("attach2").await;
    let c = t.pair(54, &[(&t.a.1, &["read", "chat"])], false);
    let f = t.app.hub.media_dir.join("1795887000999-3.png");
    std::fs::write(&f, b"png").unwrap();
    let p = f.to_string_lossy().to_string();
    t.app.hub.record_media(&t.b.1, &p);
    t.app.hub.emit(&t.a.1, json!({"kind": "user", "sender": "you", "text": format!("look at {p}"), "resume_at": null}));
    let send = format!("/api/v1/workspaces/{}/threads/orchestrator/messages", t.a.1);
    let (code, _, b) = t.req(&c, "POST", &send, &json!({"text": "x", "turn_id": "turn-ai-0001", "attachments": [p]}).to_string(), "").await;
    assert_eq!((code, j(&b)["error"].clone()), (404, json!("no_attachment")));
    let many: Vec<String> = (0..11).map(|_| p.clone()).collect();
    let (code, _, b) = t.req(&c, "POST", &send, &json!({"text": "x", "turn_id": "turn-ai-0002", "attachments": many}).to_string(), "").await;
    assert_eq!((code, j(&b)["error"].clone()), (400, json!("bad_request")));
    // Saved by an agent in A (save_media records it): attachable, and the index survives
    // a restart of the hub.
    let saved = t.app.hub.save_media(&t.a.1, "cG5n", "png").unwrap();
    let hub2 = crate::events::Hub::new(std::env::temp_dir().join(format!("orch-hub2-{}", std::process::id())), t.app.hub.media_dir.clone());
    assert_eq!(hub2.media_keys_of(std::path::Path::new(&saved)), vec![t.a.1.clone()]);
    let (code, _, b) = t.req(&c, "POST", &send, &json!({"text": "x", "turn_id": "turn-ai-0003", "attachments": [saved]}).to_string(), "").await;
    assert_eq!(code, 200, "{b}");
}

/// The signed-client API's answers can't be framed by another site either (review-device-s6):
/// the frame headers sit outside the merged router, so a signed reply and a refusal carry them.
#[tokio::test]
async fn v1_answers_carry_the_frame_headers() {
    let t = serve("v1frames").await;
    let c = t.pair(21, &[(&t.a.1, &["read"])], false);
    let (code, head, _) = t.req(&c, "GET", "/api/v1", "", "").await;
    let (code2, head2, _) = raw(t.port, "GET", "/api/v1/me", "", "").await;
    assert_eq!((code, code2), (200, 401));
    for h in [head, head2] {
        let h = h.to_ascii_lowercase();
        assert!(h.contains("\r\nx-frame-options: sameorigin"), "{h}");
        assert!(h.contains("\r\ncontent-security-policy: frame-ancestors 'self'"), "{h}");
    }
}
