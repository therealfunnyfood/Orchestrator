//! The revoked-client probe (external red-team review, 0.7.2b; the orchestrator's decision,
//! 2026-11-29): a caller without a client's key can't tell an unknown id, an unverified
//! client, a revoked client or a live one apart. Every such refusal is the one
//! `401 bad_signature` with a fixed message; `revoked_client` and `stale_ts` come only after
//! a valid signature. Live server over real TCP; nothing starts a turn or shows on screen.

use super::clients::tests::{key, sign};
use super::intents::intent_string;
use super::v1_intent_tests::{j, setup};
use super::v1_tests::{nonce, raw, C, T};
use p256::ecdsa::SigningKey;

/// A request signed with `with` (the client's own key or another one) as client `id`.
async fn req_as(t: &T, id: &str, with: &SigningKey, method: &str, target: &str, ts: i64) -> (u16, String, String) {
    let n = nonce();
    let msg = super::clients::req_string(&t.install, id, method, target, &crate::phone::sha256_hex(""), &ts.to_string(), &n);
    let h = format!("Authorization: Orch-Sig v=1,client={id},ts={ts},nonce={n},sig={}\r\n", sign(with, &msg));
    raw(t.port, method, target, &h, "").await
}

/// An intent of `kind` (no ws, no parts) signed with `with` as client `id`.
#[allow(clippy::too_many_arguments)]
async fn intent_as(t: &T, id: &str, with: &SigningKey, method: &str, target: &str, kind: &str, body: &str, ts: i64) -> (u16, String, String) {
    let n = nonce();
    let msg = intent_string(kind, &t.install, id, None, &[], &ts.to_string(), &n);
    let h = format!("Orch-Intent: v=1,kind={kind},client={id},ts={ts},nonce={n},sig={}\r\n", sign(with, &msg));
    raw(t.port, method, target, &h, body).await
}

/// A `revoke` intent (no ws, no body) signed with `with` as client `id`.
async fn revoke_as(t: &T, id: &str, with: &SigningKey, ts: i64) -> (u16, String, String) {
    intent_as(t, id, with, "DELETE", "/api/v1/clients/me", "revoke", "", ts).await
}

/// The body with its `request_id` value taken out: everything else must match byte for byte.
fn sans_rid(b: &str) -> String {
    let rid = j(b)["request_id"].as_str().unwrap_or_else(|| panic!("no request_id: {b}")).to_string();
    assert!(rid.starts_with("r_"));
    b.replacen(&rid, "", 1)
}

fn has_retry_after(head: &str) -> bool {
    head.to_lowercase().contains("\r\nretry-after:")
}

fn set(t: &T, id: &str, f: impl Fn(&mut super::clients::Client)) {
    let mut st = t.app.store.lock().unwrap();
    f(st.clients.iter_mut().find(|c| c.id == id).unwrap());
}

/// The clients of one probe: live, revoked, unverified (each with its own read and sign
/// keys) and an id nobody paired. `stranger` is a key none of them has.
struct Cast {
    live: C,
    revoked: C,
    unverified: C,
    ghost: C,
    stranger: SigningKey,
}

fn cast(t: &T, first: &C) -> Cast {
    let grants: &[(&str, &[&str])] = &[(&t.a.1, &["read", "stop", "decide"])];
    let revoked = t.pair(71, grants, true);
    let unverified = t.pair(72, grants, true);
    set(t, &revoked.id, |c| c.revoked_at = Some(1));
    set(t, &unverified.id, |c| c.unverified = true);
    let ghost = C { id: "c_GHOST7Q2M9K".into(), sk: key(73).0, ssk: Some(key(74).0) };
    Cast { live: C { id: first.id.clone(), sk: first.sk.clone(), ssk: first.ssk.clone() }, revoked, unverified, ghost, stranger: key(75).0 }
}

#[tokio::test]
async fn request_auth_says_the_same_thing_for_every_id_without_its_key() {
    let (t, first) = setup("b2-probe-req").await;
    let k = cast(&t, &first);
    let now = crate::store::now() as i64;
    let stale = now - 300;
    let me = "/api/v1/me";
    // Unknown id, unverified client (even with its own key), revoked and live clients with
    // a bad signature, and each of those with a stale ts as well.
    let mut bodies = vec![];
    for (what, id, with, ts) in [
        ("unknown", &k.ghost.id, &k.ghost.sk, now),
        ("unknown, stale", &k.ghost.id, &k.ghost.sk, stale),
        ("unverified, own key", &k.unverified.id, &k.unverified.sk, now),
        ("revoked, bad signature", &k.revoked.id, &k.stranger, now),
        ("revoked, bad signature, stale", &k.revoked.id, &k.stranger, stale),
        ("live, bad signature", &k.live.id, &k.stranger, now),
        ("live, bad signature, stale", &k.live.id, &k.stranger, stale),
    ] {
        let (code, head, b) = req_as(&t, id, with, "GET", me, ts).await;
        assert_eq!(code, 401, "{what}: {b}");
        assert!(!has_retry_after(&head), "{what}: the shared bucket isn't empty yet: {head}");
        bodies.push((what, sans_rid(&b)));
    }
    for (what, b) in &bodies {
        assert_eq!(b, &bodies[0].1, "{what} answers differently from an unknown id");
    }
    assert_eq!(j(&bodies[0].1)["error"], "bad_signature");
    assert_eq!(j(&bodies[0].1)["message"], super::auth::SIG_REFUSED);
    // Only the key's holder hears revoked or stale.
    let (code, _, b) = req_as(&t, &k.revoked.id, &k.revoked.sk, "GET", me, now).await;
    assert_eq!((code, j(&b)["error"].as_str()), (401, Some("revoked_client")), "{b}");
    let (code, _, b) = req_as(&t, &k.revoked.id, &k.revoked.sk, "GET", me, stale).await;
    assert_eq!((code, j(&b)["error"].as_str()), (401, Some("revoked_client")), "revoked first: {b}");
    let (code, _, b) = req_as(&t, &k.live.id, &k.live.sk, "GET", me, stale).await;
    assert_eq!((code, j(&b)["error"].as_str()), (401, Some("stale_ts")), "{b}");
    let (code, _, b) = req_as(&t, &k.live.id, &k.live.sk, "GET", me, now).await;
    assert_eq!(code, 200, "{b}");
}

#[tokio::test]
async fn intents_say_the_same_thing_for_every_id_without_its_key() {
    let (t, first) = setup("b2-probe-int").await;
    let k = cast(&t, &first);
    // A client paired as a program on this PC has no sign_key at all.
    let pc = t.pair(76, &[(&t.a.1, &["read"])], false);
    let now = crate::store::now() as i64;
    let stale = now - 300;
    let ssk = |c: &C| c.ssk.clone().unwrap();
    let mut bodies = vec![];
    for (what, id, with, ts) in [
        ("unknown", k.ghost.id.clone(), ssk(&k.ghost), now),
        ("unknown, stale", k.ghost.id.clone(), ssk(&k.ghost), stale),
        ("unverified, own key", k.unverified.id.clone(), ssk(&k.unverified), now),
        ("no sign_key", pc.id.clone(), pc.sk.clone(), now),
        ("revoked, bad signature", k.revoked.id.clone(), k.stranger.clone(), now),
        ("revoked, bad signature, stale", k.revoked.id.clone(), k.stranger.clone(), stale),
        ("live, bad signature", k.live.id.clone(), k.stranger.clone(), now),
        ("live, bad signature, stale", k.live.id.clone(), k.stranger.clone(), stale),
        ("live, signed with its read_key", k.live.id.clone(), k.live.sk.clone(), now),
    ] {
        let (code, head, b) = revoke_as(&t, &id, &with, ts).await;
        assert_eq!(code, 401, "{what}: {b}");
        assert!(!has_retry_after(&head), "{what}: {head}");
        bodies.push((what, sans_rid(&b)));
    }
    for (what, b) in &bodies {
        assert_eq!(b, &bodies[0].1, "{what} answers differently from an unknown id");
    }
    assert_eq!(j(&bodies[0].1)["error"], "bad_signature");
    // A two-kind route whose body picks the other kind (`PUT /kill-switch` with `on:false`
    // under a `control` header): the same bytes as for an unknown id, whoever sends it.
    let off = r#"{"on":false,"resumes_hash":"x"}"#;
    let mut picked = vec![];
    for (what, id, with) in [("unknown", k.ghost.id.clone(), ssk(&k.ghost)), ("live, own key", k.live.id.clone(), ssk(&k.live)), ("revoked, own key", k.revoked.id.clone(), ssk(&k.revoked))] {
        let (code, _, b) = intent_as(&t, &id, &with, "PUT", "/api/v1/kill-switch", "control", off, now).await;
        assert_eq!(code, 401, "{what}: {b}");
        picked.push((what, sans_rid(&b)));
    }
    for (what, b) in &picked {
        assert_eq!(b, &bodies[0].1, "kill switch, {what}");
    }
    // Only the key's holder hears revoked or stale.
    let (code, _, b) = revoke_as(&t, &k.revoked.id, &ssk(&k.revoked), now).await;
    assert_eq!((code, j(&b)["error"].as_str()), (401, Some("revoked_client")), "{b}");
    let (code, _, b) = revoke_as(&t, &k.live.id, &ssk(&k.live), stale).await;
    assert_eq!((code, j(&b)["error"].as_str()), (401, Some("stale_ts")), "{b}");
    // Nothing above revoked anyone.
    assert!(t.app.store.lock().unwrap().clients.iter().find(|c| c.id == k.live.id).unwrap().revoked_at.is_none());
}

/// The unknown-id bucket stays, and a revoked id is no way around it: its requests drain
/// the same bucket, and once it's empty every refusal before the signature carries the same
/// `Retry-After`. A live client's valid requests never wait on it.
#[tokio::test]
async fn a_revoked_id_is_no_way_around_the_unknown_id_bucket() {
    let (t, first) = setup("b2-probe-bucket").await;
    let k = cast(&t, &first);
    let now = crate::store::now() as i64;
    let me = "/api/v1/me";
    // The bucket refills 2/s on the real clock, so a stall in a busy run could hand back a
    // slot between the drain and a check. Top it off to empty right before each check.
    async fn redrain(t: &T, k: &Cast, now: i64) {
        for _ in 0..30 {
            let (_, head, _) = req_as(t, &k.revoked.id, &k.stranger, "GET", "/api/v1/me", now).await;
            if has_retry_after(&head) {
                return;
            }
        }
        panic!("the unknown-id bucket never ran dry");
    }
    // Drain it with a revoked id only (burst 10, 2 a second; 20 is well past it).
    let mut limited = 0;
    for _ in 0..20 {
        let (code, head, _) = req_as(&t, &k.revoked.id, &k.stranger, "GET", me, now).await;
        assert_eq!(code, 401);
        limited += has_retry_after(&head) as u32;
    }
    assert!(limited > 0, "a revoked id never drew from the unknown-id bucket");
    // Now an unknown id, a revoked one and a live one with a bad signature all wait alike.
    let mut bodies = vec![];
    for (what, id, with) in [("unknown", &k.ghost.id, &k.ghost.sk), ("revoked", &k.revoked.id, &k.stranger), ("live, bad signature", &k.live.id, &k.stranger)] {
        redrain(&t, &k, now).await;
        let (code, head, b) = req_as(&t, id, with, "GET", me, now).await;
        assert_eq!(code, 401, "{what}");
        assert!(has_retry_after(&head), "{what}: no Retry-After once the bucket is empty: {head}");
        bodies.push((what, sans_rid(&b)));
    }
    for (what, b) in &bodies {
        assert_eq!(b, &bodies[0].1, "{what}");
    }
    // A revoked client with its own key draws from it too (and hears revoked_client).
    redrain(&t, &k, now).await;
    let (code, head, b) = req_as(&t, &k.revoked.id, &k.revoked.sk, "GET", me, now).await;
    assert_eq!((code, j(&b)["error"].as_str()), (401, Some("revoked_client")));
    assert!(has_retry_after(&head), "a valid revoked request didn't draw from the bucket: {head}");
    let (code, _, b) = req_as(&t, &k.live.id, &k.live.sk, "GET", me, now).await;
    assert_eq!(code, 200, "a valid request never waits on the unknown-id bucket: {b}");
}
