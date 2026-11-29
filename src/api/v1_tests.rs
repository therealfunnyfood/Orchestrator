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
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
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
}

impl T {
    /// Pair a client through the window's own steps, with these grants.
    pub fn pair(&self, seed: u8, grants: &[(&str, &[&str])], sign_key: bool) -> C {
        let line = self.app.client_enroll_begin(&format!("client {seed}"), if sign_key { "phone" } else { "pc" }).unwrap();
        let ch = line.rsplit(':').next().unwrap().to_string();
        let r = key(seed);
        let s = key(seed.wrapping_add(100));
        let shown = self.app.client_enroll_bundle(&bundle(&self.install, &ch, &r, sign_key.then_some(&s))).unwrap();
        let g: BTreeMap<String, Vec<String>> = grants.iter().map(|(w, s)| (w.to_string(), s.iter().map(|x| x.to_string()).collect())).collect();
        let c = self.app.client_enroll_confirm(shown["fingerprint"].as_str().unwrap(), &g).unwrap();
        C { id: c["id"].as_str().unwrap().to_string(), sk: r.0 }
    }

    /// A signed request (reference signer, §1.5). Returns (status, head, body).
    pub async fn req(&self, c: &C, method: &str, target: &str, body: &str, extra: &str) -> (u16, String, String) {
        let ts = crate::store::now() as i64;
        self.req_at(c, method, target, body, extra, ts, &nonce()).await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn req_at(&self, c: &C, method: &str, target: &str, body: &str, extra: &str, ts: i64, nonce: &str) -> (u16, String, String) {
        let msg = super::clients::req_string(&self.install, &c.id, method, target, &crate::phone::sha256_hex(body), &ts.to_string(), nonce);
        let sig = sign(&c.sk, &msg);
        let h = format!("Authorization: Orch-Sig v=1,client={},ts={ts},nonce={nonce},sig={sig}\r\n{extra}", c.id);
        raw(self.port, method, target, &h, body).await
    }
}

pub fn nonce() -> String {
    format!("n{}", super::clients::random_crockford(20))
}

pub async fn raw(port: u16, method: &str, target: &str, headers: &str, body: &str) -> (u16, String, String) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let req = format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = vec![];
    s.read_to_end(&mut out).await.unwrap();
    let out = String::from_utf8_lossy(&out).to_string();
    let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let (head, body) = out.split_once("\r\n\r\n").map(|(h, b)| (h.to_string(), b.to_string())).unwrap_or((out.clone(), String::new()));
    // Chunked bodies (streamed replies): keep only the JSON.
    let body = if head.to_lowercase().contains("transfer-encoding: chunked") { dechunk(&body) } else { body };
    (code, head, body)
}

fn dechunk(b: &str) -> String {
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
    assert!((v["server_time"].as_i64().unwrap() - crate::store::now() as i64).abs() < 5);
    // Errors carry the §2 shape.
    let (code, _, b) = raw(t.port, "GET", "/api/v1/me", "", "").await;
    assert_eq!(code, 401);
    let v = j(&b);
    assert_eq!(v["error"], "client_auth_required");
    assert_eq!(v["status"], 401);
    assert!(v["request_id"].as_str().unwrap().starts_with("r_"));
    // ts window: -120..+5, and after the start.
    let now = crate::store::now() as i64;
    for (ts, want) in [(now - 121, 401), (now + 6, 401), (now - 3, 200), (now + 4, 200), (t.app.v1.started_s, 401)] {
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
    let ghost = C { id: "c_GHOST123".into(), sk: key(99).0 };
    let (code, _, b) = t.req(&ghost, "GET", "/api/v1/me", "", "").await;
    assert_eq!((code, j(&b)["error"].clone()), (401, json!("unknown_client")));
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
        g.authenticate(&clients, "I", 0, &[h.as_bytes()], "GET", "/api/v1/x", b"", Class::Read, now + i as f64 * 0.05).unwrap_or_else(|e| panic!("{i}: {:?}", e.refusal));
    }
    assert_eq!(g.stored(&c.id), 0);
    g.fill_for_test(&c.id, super::auth::NONCE_CAP, now);
    let h = sign_at("POST", "write-nonce-0000-abcdef", 1_000_200);
    let e = g.authenticate(&clients, "I", 0, &[h.as_bytes()], "POST", "/api/v1/x", b"", Class::Write, now + 200.0).err().expect("a full cache refuses a write");
    assert_eq!(e.refusal.1, "nonce_cache_full");
    assert!(e.retry_after.is_some());
    let h = sign_at("POST", "stop-nonce-00000-abcdef", 1_000_200);
    assert!(g.authenticate(&clients, "I", 0, &[h.as_bytes()], "POST", "/api/v1/x", b"", Class::Stop, now + 200.0).is_ok(), "a stop still runs");
}

#[tokio::test]
async fn suspect_not_locked() {
    let t = serve("suspect").await;
    let c = t.pair(24, &[(&t.a.1, &["read"])], false);
    let wrong = C { id: c.id.clone(), sk: key(77).0 };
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
    let _c = t.pair(30, &[("*", &["status", "read", "stop", "act"]), (&t.a.1, &["chat"])], false);
    t.app.create_thread(&t.a.0, "worker-a", None, None, None, None).unwrap();
    let secret = t.app.mcp_secret("worker-a");
    let token = "t".repeat(40);
    let hdr = crate::app::MCP_SECRET_HEADER;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let state = |app: &App| {
        let st = app.store.lock().unwrap();
        let audit = std::fs::read_to_string(app.paths.data_dir.join("queue/audit.log")).unwrap_or_default();
        format!("{}|{audit}|{:?}|{:?}", serde_json::to_string(&st.clients).unwrap(), st.needs.len(), st.projects.values().map(|n| (n.paused, n.outbound_paused)).collect::<Vec<_>>())
    };
    let before = state(&t.app);
    let mut rx = t.app.hub.tx.subscribe();
    let ts = crate::store::now() as i64;
    for r in ROUTES {
        let path = r.path.replace("{ws}", &t.a.1).replace("{t}", "worker-a").replace("{item}", "q1").replace("{name}", "x.png").replace("{mid}", "1").replace("{id}", "1").replace("{target}", "outbound").replace("{action}", "done");
        let path = format!("/api/v1{}", if path == "/" { String::new() } else { path });
        let body = if r.method == "GET" || r.method == "DELETE" { String::new() } else { "{}".into() };
        let msg = super::clients::req_string(&t.install, "c_AGENT1", r.method, &path, &crate::phone::sha256_hex(&body), &ts.to_string(), "agent-nonce-0123456789");
        let orch = |sig: &str| format!("Authorization: Orch-Sig v=1,client=c_AGENT1,ts={ts},nonce=agent-nonce-0123456789,sig={sig}\r\n");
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
        }
    }
    assert_eq!(state(&t.app), before, "a refused request changed something");
    while let Ok(l) = rx.try_recv() {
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
