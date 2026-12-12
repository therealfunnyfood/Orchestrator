//! Tests of the legacy signed phone routes (/api/business) against a live server: the
//! `v1_refuses_agent_credentials` harness as 0.7.0 runs it (design §8), and strict bodies.
//! They live here, not in web.rs, because mcp.rs tests scan web.rs for protected calls.

use crate::app::App;
use crate::config::Paths;
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn tok() -> String {
    format!("X-Orch-Token: {}\r\n", "t".repeat(40))
}

/// A business workspace on a live server: phone feed and decisions on, paused (so no
/// turn starts), one enrolled phone, one pending item, and a thread with a live MCP secret.
/// Returns (app, port, ws path, feed id, item id, the MCP secret).
async fn serve_business(name: &str) -> (Arc<App>, u16, String, String, String, String) {
    let root = std::env::temp_dir().join(format!("orch-web-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("biz");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws],
        "projects": {ws.clone(): {"kind": "business", "phone_feed": true, "phone_decide": true, "paused": true, "outbound_paused": true}}});
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    app.port.store(port, Ordering::Relaxed);
    let r = crate::web::router(app.clone(), false);
    tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
    let (_, phone) = crate::phone::tests::test_phone("iphone-1", 7);
    app.store.lock().unwrap().phones.push(phone);
    let id = crate::app::orch_key(&ws);
    let out = app.queue_add(&id, &json!({"type": "post_pin", "line": "C", "summary": "pin", "payload": "board: tests", "risk": "low",
        "tldr": "pin", "recommend": "approve", "why": "tests"}), vec![]).unwrap();
    let item = out.split_whitespace().nth(1).unwrap().to_string();
    app.create_thread(&ws, "worker-a", None, None, None, None).unwrap();
    let secret = app.mcp_secret("worker-a");
    (app, port, ws, id, item, secret)
}

/// A raw request: no token unless the caller adds one.
async fn raw(port: u16, target: &str, headers: &str, body: &str) -> (u16, String) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let req = format!(
        "POST {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).await.unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    let code = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, out)
}

fn hmac_sha256(key: &[u8], msg: &[u8]) -> Vec<u8> {
    use sha2::{Digest, Sha256};
    let mut k = if key.len() > 64 { Sha256::digest(key).to_vec() } else { key.to_vec() };
    k.resize(64, 0);
    let inner = Sha256::new().chain_update(k.iter().map(|b| b ^ 0x36).collect::<Vec<u8>>()).chain_update(msg).finalize();
    Sha256::new().chain_update(k.iter().map(|b| b ^ 0x5c).collect::<Vec<u8>>()).chain_update(inner).finalize().to_vec()
}

/// What must not change when a request is refused: the feed's rev, the audit log, the
/// queue, the nonce store and the pauses.
fn fingerprint_state(app: &App, ws: &str) -> String {
    let snap = app.feed_snapshot(ws);
    let audit = std::fs::read_to_string(std::path::Path::new(ws).join("queue/audit.log")).unwrap_or_default();
    let st = app.store.lock().unwrap();
    let n = st.notes(ws).cloned().unwrap_or_default();
    format!("{}|{audit}|{:?}|{:?}|{}{}", snap["rev"], st.queue.iter().map(|i| (&i.id, &i.status)).collect::<Vec<_>>(), st.phone_nonces, n.paused, n.outbound_paused)
}

/// Design §6.3, as 0.7.0 runs it: over the legacy signed routes (decide, unpause,
/// manual done), no agent credential counts as a signature. The shared token, a live MCP
/// secret (as its header or a Bearer), an `Orch-Sig` header with an HMAC under either,
/// `?t=<token>`, or any of them in the body's `sig`: each answers 401, and the state, the
/// audit log and the events don't change. A signed pause given an agent credential as its
/// signature is still only the agent's.
#[tokio::test]
async fn v1_refuses_agent_credentials() {
    use base64::Engine;
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, port, ws, id, item, secret) = serve_business("agentcreds").await;
    let token = "t".repeat(40);
    let h = crate::app::MCP_SECRET_HEADER;
    let b64 = |b: &[u8]| base64::engine::general_purpose::STANDARD.encode(b);
    let ts = crate::store::now() as i64;
    let nonce = "agent-nonce-0123456789ab";
    let hash = app.store.lock().unwrap().queue.iter().find(|i| i.id == item).map(crate::queue::content_hash).unwrap();
    let files: Vec<(String, String)> = vec![];
    // (route, the legacy string a phone would sign, a body builder for a given sig)
    let routes: Vec<(String, String, Box<dyn Fn(&str) -> String>)> = vec![
        (format!("/api/business/{id}/decide"), crate::phone::decide_message("iphone-1", &id, &item, "approve", &hash, "", ts, nonce), {
            let item = item.clone();
            Box::new(move |sig: &str| json!({"item_id": item, "decision": "approve", "reason": "", "device": "iphone-1", "ts": ts, "nonce": nonce, "sig": sig}).to_string())
        }),
        (format!("/api/business/{id}/unpause"), crate::phone::unpause_message("iphone-1", &id, "outbound", ts, nonce),
            Box::new(move |sig: &str| json!({"target": "outbound", "device": "iphone-1", "ts": ts, "nonce": nonce, "sig": sig}).to_string())),
        (format!("/api/business/{id}/manual/{item}/done"), crate::phone::done_message("iphone-1", &id, &item, &crate::phone::files_hash(&files), ts, nonce),
            Box::new(move |sig: &str| json!({"device": "iphone-1", "ts": ts, "nonce": nonce, "sig": sig}).to_string())),
    ];
    let mut rx = app.hub.subscribe_all();
    let before = fingerprint_state(&app, &ws);
    let tok = format!("X-Orch-Token: {token}\r\n");
    for (path, msg, body) in &routes {
        let mac_t = b64(&hmac_sha256(token.as_bytes(), msg.as_bytes()));
        let mac_s = b64(&hmac_sha256(secret.as_bytes(), msg.as_bytes()));
        let orch_sig = |sig: &str| format!("Authorization: Orch-Sig v=1,client=c_AGENT1,ts={ts},nonce={nonce},sig={sig}\r\n");
        let cases: Vec<(&str, String, String, String)> = vec![
            ("(a) the token alone", path.clone(), tok.clone(), body("")),
            ("(b) the MCP secret header", path.clone(), format!("{tok}{h}: {secret}\r\n"), body("")),
            ("(c) the MCP secret as Bearer", path.clone(), format!("{tok}Authorization: Bearer {secret}\r\n"), body("")),
            ("(d) Orch-Sig with an HMAC under the token", path.clone(), format!("{tok}{}", orch_sig(&mac_t)), body("")),
            ("(e) Orch-Sig with an HMAC under the MCP secret", path.clone(), format!("{tok}{}", orch_sig(&mac_s)), body("")),
            ("(f) ?t=<token>", format!("{path}?t={token}"), String::new(), body("")),
            ("the token as the body's sig", path.clone(), tok.clone(), body(&token)),
            ("the MCP secret as the body's sig", path.clone(), tok.clone(), body(&secret)),
            ("an HMAC under the token as the body's sig", path.clone(), tok.clone(), body(&mac_t)),
            ("an HMAC under the MCP secret as the body's sig", path.clone(), format!("{tok}{h}: {secret}\r\n"), body(&mac_s)),
        ];
        for (what, target, headers, b) in cases {
            let (code, out) = raw(port, &target, &headers, &b).await;
            assert_eq!(code, 401, "{path} {what}: {out}");
            assert_eq!(fingerprint_state(&app, &ws), before, "{path} {what} changed something");
        }
    }
    while let Ok(l) = rx.try_recv() {
        let v: Value = serde_json::from_str(&l).unwrap();
        assert_ne!(v["kind"], "business", "a refused request sent an event: {l}");
    }
    // A signed pause whose "signature" is an agent credential pauses, as the agent only.
    app.store.lock().unwrap().notes_mut(&ws).outbound_paused = false;
    let msg = crate::phone::pause_message("iphone-1", &id, "outbound", ts, nonce);
    for sig in [token.clone(), secret.clone(), b64(&hmac_sha256(token.as_bytes(), msg.as_bytes())), b64(&hmac_sha256(secret.as_bytes(), msg.as_bytes()))] {
        app.store.lock().unwrap().notes_mut(&ws).outbound_paused = false;
        let b = json!({"target": "outbound", "device": "iphone-1", "ts": ts, "nonce": nonce, "sig": sig}).to_string();
        let (code, out) = raw(port, &format!("/api/business/{id}/pause"), &format!("{tok}{h}: {secret}\r\n"), &b).await;
        assert_eq!(code, 200, "{out}");
        assert!(out.contains("\"by\":\"agent\""), "an agent credential made a pause the user's: {out}");
    }
    assert!(app.store.lock().unwrap().phone_nonces.is_empty(), "no nonce was used by an agent credential");
    // Control: the enrolled phone's real signature on the same server decides.
    let (sk, _) = crate::phone::tests::test_phone("iphone-1", 7);
    let (ts2, n2) = (crate::store::now() as i64, "real-phone-nonce-0123456");
    let sig = crate::phone::tests::sign(&sk, &crate::phone::decide_message("iphone-1", &id, &item, "approve", &hash, "", ts2, n2));
    let b = json!({"item_id": item, "decision": "approve", "reason": "", "device": "iphone-1", "ts": ts2, "nonce": n2, "sig": sig}).to_string();
    let (code, out) = raw(port, &format!("/api/business/{id}/decide"), &tok, &b).await;
    assert_eq!(code, 200, "{out}");
}

/// The phone bodies refuse fields they don't know (R8), on every legacy write route.
#[tokio::test]
async fn legacy_phone_bodies_refuse_unknown_fields() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, port, ws, id, item, _) = serve_business("unknownfields").await;
    let before = fingerprint_state(&app, &ws);
    let cases = [
        (format!("/api/business/{id}/decide"), json!({"item_id": item, "decision": "approve", "device": "iphone-1", "ts": 1, "nonce": "n", "sig": "", "force": true})),
        (format!("/api/business/{id}/unpause"), json!({"target": "outbound", "device": "iphone-1", "ts": 1, "nonce": "n", "sig": "", "by": "user"})),
        (format!("/api/business/{id}/revise"), json!({"item_id": item, "payload": "x", "approve": true})),
        (format!("/api/business/{id}/manual/{item}/file"), json!({"name": "a.png", "data": "", "path": "C:/x"})),
        (format!("/api/business/{id}/manual/{item}/done"), json!({"device": "iphone-1", "ts": 1, "nonce": "n", "sig": "", "files": []})),
    ];
    for (path, body) in cases {
        let (code, out) = raw(port, &path, &tok(), &body.to_string()).await;
        assert_eq!(code, 400, "{path}: {out}");
        assert!(out.contains("bad_request"), "{out}");
    }
    assert_eq!(fingerprint_state(&app, &ws), before);
    // The documented bodies still parse (and fail only on what they carry).
    let (code, out) = raw(port, &format!("/api/business/{id}/unpause"), &tok(), &json!({"target": "outbound", "device": "iphone-1", "ts": 1, "nonce": "nonce-0123456789abcdef", "sig": ""}).to_string()).await;
    assert_eq!(code, 401, "{out}");
    assert!(out.contains("signature_required"), "{out}");
    let (code, out) = raw(port, &format!("/api/business/{id}/pause"), &tok(), &json!({"target": "workspace"}).to_string()).await;
    assert_eq!(code, 200, "{out}");
}

/// Pause is never blocked: a body that fails the strict parse (an unknown field, a bad type)
/// but names a valid target still pauses, unsigned, as the agent. A bad target is still 400.
#[tokio::test]
async fn a_malformed_pause_still_pauses_as_the_agent() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, port, ws, id, _, _) = serve_business("malformedpause").await;
    let path = format!("/api/business/{id}/pause");
    app.store.lock().unwrap().notes_mut(&ws).outbound_paused = false;
    let (code, out) = raw(port, &path, &tok(), &json!({"target": "outbound", "extra": 1, "ts": "not a number"}).to_string()).await;
    assert_eq!(code, 200, "{out}");
    assert!(out.contains("\"by\":\"agent\"") && out.contains("\"changed\":true"), "{out}");
    assert!(app.store.lock().unwrap().notes(&ws).unwrap().outbound_paused, "the kill switch is on");
    let audit = std::fs::read_to_string(std::path::Path::new(&ws).join("queue/audit.log")).unwrap();
    assert!(audit.contains("OUTBOUND PAUSED by=agent via=phone (kill switch on)"), "{audit}");
    let (code, out) = raw(port, &path, &tok(), &json!({"target": "everything", "extra": 1}).to_string()).await;
    assert_eq!(code, 400, "{out}");
    let (code, _) = raw(port, &path, &tok(), "not json").await;
    assert_eq!(code, 400);
}

/// Opens the legacy feed's event stream for `id` (with the token): the status, the socket
/// and what was read so far.
async fn feed_open(port: u16, id: &str) -> (u16, tokio::net::TcpStream, String) {
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let req = format!("GET /api/business/{id}/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{}\r\n", tok());
    s.write_all(req.as_bytes()).await.unwrap();
    let mut raw = String::new();
    feed_read(&mut s, &mut raw, |r| r.contains("\r\n\r\n")).await;
    let code = raw.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    (code, s, raw)
}

/// Reads until `done(raw)`, the stream ends (its last chunk) or the socket closes; 10 s at most.
async fn feed_read(s: &mut tokio::net::TcpStream, raw: &mut String, done: impl Fn(&str) -> bool) {
    let mut buf = vec![0u8; 65536];
    let end = tokio::time::Instant::now() + std::time::Duration::from_secs(10);
    while !done(raw) && !raw.ends_with("\r\n0\r\n\r\n") {
        assert!(tokio::time::Instant::now() < end, "timed out; got: {raw}");
        if let Ok(Ok(k)) = tokio::time::timeout(std::time::Duration::from_millis(500), s.read(&mut buf)).await {
            if k == 0 {
                break;
            }
            raw.push_str(&String::from_utf8_lossy(&buf[..k]));
        }
    }
}

fn heads_up(app: &App, ws: &str, text: &str) -> String {
    app.need_add(crate::needs::Need { workspace: ws.into(), kind: "heads_up".into(), title: text.into(), tldr: text.into(), priority: "urgent".into(),
        source: crate::app::orch_key(ws), ..Default::default() })
}

/// The legacy feed stays business-only now that needs events come from every workspace
/// kind: a development workspace has no feed, and a business feed never carries another
/// workspace's events.
#[tokio::test]
async fn the_legacy_feed_never_carries_a_development_workspaces_events() {
    let t = super::v1_tests::serve("legacy-feed-dev").await;
    t.app.store.lock().unwrap().notes_mut(&t.b.0).kind = "development".into();
    let (code, _, _) = feed_open(t.port, &t.b.1).await;
    assert_eq!(code, 404);
    let (code, mut sa, mut raw) = feed_open(t.port, &t.a.1).await;
    assert_eq!(code, 200, "{raw}");
    heads_up(&t.app, &t.b.0, "LEGACY-DEV-B");
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.a.1, "event": "item_created", "text": "END-legacy-a"}));
    feed_read(&mut sa, &mut raw, |r| r.contains("END-legacy-a")).await;
    assert!(raw.contains("END-legacy-a") && !raw.contains("LEGACY-DEV-B") && !raw.contains(&t.b.1), "{raw}");
}

/// A feed opened while its workspace was business ends at its next event once the
/// workspace has left business mode, and that event is not sent. Mutation killed: the
/// per-line `feed_ws` recheck in `feed_events` dropped.
#[tokio::test]
async fn a_feed_stops_when_its_workspace_leaves_business_mode() {
    let t = super::v1_tests::serve("legacy-feed-left").await;
    let (code, mut sb, mut raw) = feed_open(t.port, &t.b.1).await;
    assert_eq!(code, 200, "{raw}");
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.b.1, "event": "item_created", "text": "BEFORE-legacy-b"}));
    feed_read(&mut sb, &mut raw, |r| r.contains("BEFORE-legacy-b")).await;
    assert!(raw.contains("BEFORE-legacy-b"), "{raw}");
    t.app.store.lock().unwrap().notes_mut(&t.b.0).kind = "development".into();
    heads_up(&t.app, &t.b.0, "AFTER-legacy-b");
    feed_read(&mut sb, &mut raw, |r| r.contains("needs_you")).await;
    assert!(!raw.contains("needs_you") && !raw.contains("AFTER-legacy-b"), "{raw}");
    assert!(raw.ends_with("\r\n0\r\n\r\n"), "the stream ended: {raw}");
}

/// 0.7.3 (the orchestrator's item, handoff-0.7.2b "Legacy business feed: same size bound as
/// v1"): the legacy feed sent whole hub lines, so a huge `item_created` was unbounded.
/// Now it gets v1's bound: an item too large for the phone is marked `too_large` with its
/// strings clipped, any string over 8,000 bytes is clipped with `fields_clipped: true`, and
/// an event still over `EVENT_MAX` becomes `resync`; a small event goes out as it was (the
/// twin).
#[tokio::test]
async fn the_legacy_feed_has_v1s_event_size_bound() {
    use crate::events::MAX_FIELD;
    let t = super::v1_tests::serve("legacy-feed-size").await;
    let (code, mut sa, mut raw) = feed_open(t.port, &t.a.1).await;
    assert_eq!(code, 200, "{raw}");
    let ws = t.a.1.clone();
    t.app.hub.broadcast(json!({"kind": "business", "ws": ws, "event": "item_created", "item": {"id": "q-huge", "payload": "g".repeat(900 * 1024)}}));
    t.app.hub.broadcast(json!({"kind": "business", "ws": ws, "event": "needs_you", "tldr": "n".repeat(3 * MAX_FIELD)}));
    let many: Vec<String> = (0..120).map(|i| format!("{i:03}{}", "m".repeat(MAX_FIELD - 8))).collect();
    t.app.hub.broadcast(json!({"kind": "business", "ws": ws, "event": "digest", "lines": many}));
    t.app.hub.broadcast(json!({"kind": "business", "ws": ws, "event": "payment", "text": "END-legacy-size"}));
    feed_read(&mut sa, &mut raw, |r| r.contains("END-legacy-size")).await;
    let body = super::v1_tests::dechunk(raw.split_once("\r\n\r\n").map_or("", |(_, b)| b));
    let events: Vec<(String, Value)> = body.split("\n\n").filter_map(|e| {
        let name = e.lines().find_map(|l| l.strip_prefix("event:"))?.trim().to_string();
        let data = e.lines().find_map(|l| l.strip_prefix("data:"))?.trim();
        Some((name, serde_json::from_str(data).unwrap()))
    }).collect();
    let longest = body.lines().filter_map(|l| l.strip_prefix("data:")).map(str::len).max().unwrap_or(0);
    assert!(longest <= super::v1_events::EVENT_MAX, "a legacy event of {longest} bytes");
    let get = |n: &str| events.iter().find(|(e, _)| e == n).map(|(_, d)| d.clone()).unwrap_or_else(|| panic!("no {n}: {events:?}"));
    let item = get("item_created");
    assert_eq!((&item["item"]["too_large"], &item["fields_clipped"]), (&json!(true), &json!(true)), "{}", item.to_string().len());
    let needs = get("needs_you");
    assert!(needs["tldr"].as_str().unwrap().len() <= MAX_FIELD + 64 && needs["fields_clipped"] == json!(true));
    assert!(events.iter().all(|(e, _)| e != "digest"), "an event over EVENT_MAX went out");
    get("resync");
    let pay = get("payment");
    assert!(pay.get("fields_clipped").is_none() && pay["text"] == "END-legacy-size", "{pay}");
}

/// The legacy `/api` guard (scrub plan §3, K3 audit step 1): a Host other than this port on
/// loopback is refused, and so is a missing, wrong or wrong-length token (header or `?t=`).
/// Only both together get through. Legacy replies aren't run through the union scrubber, so
/// this guard is what keeps them to the window and local agents.
#[tokio::test]
async fn legacy_guard_loopback_and_token() {
    let (app, port, ..) = serve_business("legacy-guard").await;
    let token = app.token.clone();
    let get = |host: String, target: String, headers: String| async move {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!("GET {target} HTTP/1.1\r\nHost: {host}\r\n{headers}Connection: close\r\n\r\n");
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        (out.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0), out)
    };
    let ok_host = format!("127.0.0.1:{port}");
    let tok = format!("X-Orch-Token: {token}\r\n");
    let wrong_same_len = format!("X-Orch-Token: {}\r\n", "u".repeat(token.len()));
    let cases = [
        ("a remote Host", format!("evil.example:{port}"), "/api/state".to_string(), tok.clone(), "bad host"),
        ("a LAN Host", format!("192.168.1.5:{port}"), "/api/state".to_string(), tok.clone(), "bad host"),
        ("loopback on another port", format!("127.0.0.1:{}", port.wrapping_add(1)), "/api/state".to_string(), tok.clone(), "bad host"),
        ("no Host port", "127.0.0.1".to_string(), "/api/state".to_string(), tok.clone(), "bad host"),
        ("no token", ok_host.clone(), "/api/state".to_string(), String::new(), "bad token"),
        ("a wrong token", ok_host.clone(), "/api/state".to_string(), wrong_same_len, "bad token"),
        ("a token prefix", ok_host.clone(), "/api/state".to_string(), format!("X-Orch-Token: {}\r\n", &token[..token.len() - 1]), "bad token"),
        ("a wrong ?t=", ok_host.clone(), format!("/api/state?t={}", "u".repeat(token.len())), String::new(), "bad token"),
    ];
    for (what, host, target, headers, why) in cases {
        let (code, out) = get(host, target, headers).await;
        assert_eq!(code, 403, "{what}: {out}");
        assert!(out.ends_with(why) && !out.contains("\"workspace\""), "{what}: {out}");
    }
    for (host, target, headers) in [(ok_host.clone(), "/api/state".to_string(), tok.clone()), (format!("localhost:{port}"), format!("/api/state?t={token}"), String::new())] {
        let (code, out) = get(host.clone(), target, headers).await;
        assert_eq!(code, 200, "{host}: {out}");
    }
}
