//! 0.7.3 pairing: Replace (§1.3 step 7) and QR pairing's route (§1.3.1).

use super::clients::tests::{bundle, key};
use super::v1_tests::{serve, C, T};
use crate::native_allow::HardwareAllow;
use std::collections::BTreeMap;

type Grants = BTreeMap<String, Vec<String>>;

fn grants(ws: &str, s: &[&str]) -> Grants {
    BTreeMap::from([(ws.to_string(), s.iter().map(|x| x.to_string()).collect())])
}

/// Pair a phone by paste, replacing `replaces` (or not), with `read` in workspace A. Its
/// handle for signed requests.
fn pair_phone(t: &T, seed: u8, replaces: Option<&str>) -> C {
    let line = t.app.client_enroll_begin(&format!("phone {seed}"), "phone", replaces).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let (r, s) = (key(seed), key(seed.wrapping_add(100)));
    let fp = t.app.client_enroll_bundle(&bundle(&t.install, &ch, &r, Some(&s))).unwrap()["fingerprint"].as_str().unwrap().to_string();
    let g = grants(&t.a.1, &["read"]);
    let c = t.app.client_enroll_confirm(&fp, &g, None).unwrap();
    C { id: c["id"].as_str().unwrap().to_string(), sk: r.0, ssk: Some(s.0) }
}

fn client(t: &T, id: &str) -> super::clients::Client {
    t.app.store.lock().unwrap().clients.iter().find(|c| c.id == id).unwrap().clone()
}

fn audit(t: &T) -> String {
    std::fs::read_to_string(t.app.paths.data_dir.join("queue").join("audit.log")).unwrap_or_default()
}

/// The old phone stays live until the new one's first authenticated request; then it and
/// every stale try with the same target go in one write, with `client_revoked` and the
/// audit lines, and the revoke survives a restart's check.
#[tokio::test]
async fn replace_swaps_at_the_new_clients_first_authenticated_request() {
    let t = serve("replace-swap").await;
    let old = pair_phone(&t, 61, None);
    let stale = pair_phone(&t, 62, Some(&old.id));
    let new = pair_phone(&t, 63, Some(&old.id));
    assert_eq!(client(&t, &new.id).replaces.as_deref(), Some(old.id.as_str()));
    // Before the new one connects, the old one works.
    let (st, _, _) = t.req(&old, "GET", "/api/v1/me", "", "").await;
    assert_eq!(st, 200);
    let state = std::fs::read_to_string(t.app.paths.data_dir.join("state.json")).unwrap();
    assert!(state.contains("\"replaces\""), "replaces is in state.json while set");
    let mut rx = t.app.hub.tx.subscribe();
    let (st, _, _) = t.req(&new, "GET", "/api/v1/me", "", "").await;
    assert_eq!(st, 200);
    assert!(client(&t, &old.id).revoked_at.is_some(), "the old phone wasn't revoked");
    assert!(client(&t, &stale.id).revoked_at.is_some(), "a stale try wasn't revoked");
    assert!(client(&t, &new.id).revoked_at.is_none());
    assert_eq!(client(&t, &new.id).replaces, None);
    let state = std::fs::read_to_string(t.app.paths.data_dir.join("state.json")).unwrap();
    assert!(!state.contains("\"replaces\""), "replaces stays in state.json once cleared");
    let (st, _, _) = t.req(&old, "GET", "/api/v1/me", "", "").await;
    assert_eq!(st, 401);
    let mut revoked = vec![];
    while let Ok(l) = rx.try_recv() {
        if l.contains("client_revoked") {
            revoked.push(l);
        }
    }
    assert!(revoked.iter().any(|l| l.contains(&old.id)) && revoked.iter().any(|l| l.contains(&stale.id)));
    let log = audit(&t);
    assert!(log.contains(&format!("CLIENT_REPLACED old={} new={}", old.id, new.id)));
    // The revokes survive a restart whatever state.json says.
    for c in t.app.store.lock().unwrap().clients.iter_mut() {
        c.revoked_at = None;
    }
    t.app.clients_verify();
    assert!(client(&t, &old.id).revoked_at.is_some() && client(&t, &stale.id).revoked_at.is_some());
}

/// A new client that never connects leaves the old one working, and a later Replace of the
/// same old client still works.
#[tokio::test]
async fn a_never_connecting_replacement_leaves_the_old_phone_working() {
    let t = serve("replace-never").await;
    let old = pair_phone(&t, 64, None);
    let _never = pair_phone(&t, 65, Some(&old.id));
    let (st, _, _) = t.req(&old, "GET", "/api/v1/me", "", "").await;
    assert_eq!(st, 200);
    assert!(client(&t, &old.id).revoked_at.is_none());
    let again = pair_phone(&t, 66, Some(&old.id));
    let (st, _, _) = t.req(&again, "GET", "/api/v1/me", "", "").await;
    assert_eq!(st, 200);
    assert!(client(&t, &old.id).revoked_at.is_some());
}

/// review-merge-073b LOW: the dialog names only the powers granted, per workspace (grouped
/// by the same set of powers): a decide-only workspace never reads as settings or spend.
#[tokio::test]
async fn the_dialog_names_only_the_powers_granted_per_workspace() {
    let t = serve("ask-powers").await;
    let line = t.app.client_enroll_begin("p", "phone", None).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let fp = t.app.client_enroll_bundle(&bundle(&t.install, &ch, &key(73), Some(&key(173)))).unwrap()["fingerprint"].as_str().unwrap().to_string();
    let text = |g: &Grants| crate::native_allow::ask_text(&t.app.client_enroll_ask(&fp, g).unwrap().expect("a dialog"));
    let decide_only = text(&grants(&t.a.1, &["read", "decide"]));
    assert!(decide_only.contains("It can approve, reject and resume things in: biz-a."), "{decide_only}");
    assert!(!decide_only.contains("settings") && !decide_only.contains("spend"), "decide only, yet: {decide_only}");
    let settings_only = text(&grants(&t.a.1, &["settings"]));
    assert!(settings_only.contains("It can change settings in: biz-a."), "{settings_only}");
    assert!(!settings_only.contains("approve") && !settings_only.contains("spend"), "{settings_only}");
    // Two workspaces with different powers, and two with the same, grouped.
    let mut g = grants(&t.a.1, &["decide"]);
    g.insert(t.b.1.clone(), vec!["spend".to_string(), "settings".to_string()]);
    let mixed = text(&g);
    assert!(mixed.contains("It can approve, reject and resume things in: biz-a."), "{mixed}");
    assert!(mixed.contains("It can change settings and spend in: biz-b."), "{mixed}");
    g.insert(t.b.1.clone(), vec!["decide".to_string()]);
    let same = text(&g);
    assert!(same.contains("It can approve, reject and resume things in: biz-a, biz-b."), "{same}");
}

/// The target must be a live, not revoked phone client: refused at the start, and again at
/// Allow if it was revoked meanwhile. Replace is only for a phone pairing.
#[tokio::test]
async fn a_revoked_or_non_phone_replace_target_is_refused() {
    let t = serve("replace-target").await;
    let pc = t.pair(67, &[(t.a.1.as_str(), &["read"])], false);
    assert!(t.app.client_enroll_begin("p", "phone", Some(&pc.id)).is_err(), "a program on this PC as the target");
    assert!(t.app.client_enroll_begin("p", "phone", Some("c_NOSUCH00")).is_err());
    let old = pair_phone(&t, 68, None);
    assert!(t.app.client_enroll_begin("p", "pc", Some(&old.id)).is_err(), "Replace for a program on this PC");
    // Revoked between the start and Allow: refused at Allow.
    let line = t.app.client_enroll_begin("p", "phone", Some(&old.id)).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let fp = t.app.client_enroll_bundle(&bundle(&t.install, &ch, &key(69), Some(&key(169)))).unwrap()["fingerprint"].as_str().unwrap().to_string();
    t.app.client_revoke(&old.id, &super::By::window_for_test()).unwrap();
    let g = grants(&t.a.1, &["read"]);
    assert!(t.app.client_enroll_confirm(&fp, &g, None).unwrap_err().contains("Replace"));
    assert!(t.app.client_enroll_begin("p", "phone", Some(&old.id)).is_err(), "a revoked target at the start");
}

/// The Replace target and the grants are bound into the `HardwareAllow`: switching either
/// after the dialog opened is refused at confirm (§1.3.1, review-qr LOW 5).
#[tokio::test]
async fn a_replace_target_switched_after_the_dialog_opened_is_refused() {
    let t = serve("replace-switch").await;
    let a = pair_phone(&t, 70, None);
    let b = pair_phone(&t, 71, None);
    let line = t.app.client_enroll_begin("new", "phone", Some(&a.id)).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let fp = t.app.client_enroll_bundle(&bundle(&t.install, &ch, &key(72), Some(&key(172)))).unwrap()["fingerprint"].as_str().unwrap().to_string();
    let g = grants(&t.a.1, &["read", "decide"]);
    let ask = t.app.client_enroll_ask(&fp, &g).unwrap().expect("decide opens the dialog");
    assert_eq!(ask.replaces.as_ref().map(|r| r.0.as_str()), Some(a.id.as_str()));
    assert!(crate::native_allow::ask_text(&ask).contains("Replaces \"phone 70\""));
    // The workspaces it may act for the user in (decide, settings, spend) are named.
    assert!(crate::native_allow::ask_text(&ask).contains("It can approve, reject and resume things in: biz-a."), "{}", crate::native_allow::ask_text(&ask));
    assert!(ask.scopes.contains("read, decide"), "the dialog names the scopes: {}", ask.scopes);
    // What the dialog returns (the user typed the fingerprint), for target A.
    let allow = || HardwareAllow::from_ask_for_test(&ask);
    // A script switches the pending target to B after the dialog opened.
    t.app.v1.pairing.lock().unwrap().as_mut().unwrap().replaces = Some(b.id.clone());
    assert!(t.app.client_enroll_confirm(&fp, &g, Some(allow())).unwrap_err().contains("replace"));
    // ... or the grants.
    t.app.v1.pairing.lock().unwrap().as_mut().unwrap().replaces = Some(a.id.clone());
    let more = grants(&t.a.1, &["read", "decide", "chat"]);
    assert!(t.app.client_enroll_confirm(&fp, &more, Some(allow())).unwrap_err().contains("permissions"));
    // Unchanged, it enrols, replacing A.
    let c = t.app.client_enroll_confirm(&fp, &g, Some(allow())).unwrap();
    assert_eq!(client(&t, c["id"].as_str().unwrap()).replaces.as_deref(), Some(a.id.as_str()));
}

// ---------------------------------------------------------------------------------------
// QR pairing: the route (§1.3.1)
// ---------------------------------------------------------------------------------------

use super::v1_tests::raw;
use base64::Engine;
use p256::ecdsa::{Signature, SigningKey};
use serde_json::{json, Value};

type Key = (SigningKey, String);

/// A QR pairing started in `t`: its id and challenge (read from memory, as only tests can).
fn qr_start(t: &T, replaces: Option<&str>) -> (u64, String) {
    t.app.client_enroll_begin_qr("my phone", "phone", replaces).unwrap();
    let p = t.app.v1.pairing.lock().unwrap();
    let p = p.as_ref().unwrap();
    (p.id, p.challenge.clone())
}

/// A phone's bundle (keys `r`, `s`, `dev`) over `install` and `challenge`, as a JSON value.
fn qr_bundle(install: &str, challenge: &str, dev: &str, r: &Key, s: Option<&Key>) -> Value {
    let msg = super::clients::enroll_pop_string(install, challenge, dev, &r.1, s.map(|s| s.1.as_str()));
    let mut v = json!({"v": 1, "dev": dev, "read_key": r.1, "pop_r": super::clients::tests::sign(&r.0, &msg)});
    if let Some(s) = s {
        v["sign_key"] = json!(s.1);
        v["pop_s"] = json!(super::clients::tests::sign(&s.0, &msg));
    }
    v
}

async fn post(t: &T, bundle: &Value) -> (u16, Value, String) {
    post_raw(t, &json!({"bundle": bundle}).to_string(), "").await
}

async fn post_raw(t: &T, body: &str, headers: &str) -> (u16, Value, String) {
    let (code, head, b) = raw(t.port, "POST", "/api/v1/pairing", headers, body).await;
    (code, serde_json::from_str(&b).unwrap_or(Value::Null), head)
}

/// `s` → `n − s` on a DER signature (standard base64): still valid, other bytes.
fn flip_s(sig_b64: &str) -> String {
    let b = base64::engine::general_purpose::STANDARD.decode(sig_b64).unwrap();
    let sig = Signature::from_der(&b).unwrap();
    let (r, s) = sig.split_scalars();
    let flipped = Signature::from_scalars(r, -*s).unwrap();
    base64::engine::general_purpose::STANDARD.encode(flipped.to_der().as_bytes())
}

/// A randomized signature (RFC 6979 plus added entropy): the same key, other bytes.
fn sign_again(sk: &SigningKey, msg: &[u8], seed: u8) -> String {
    use p256::ecdsa::signature::RandomizedSigner;
    use p256::elliptic_curve::rand_core::{CryptoRng, RngCore};
    struct R(u8);
    impl RngCore for R {
        fn next_u32(&mut self) -> u32 {
            self.0 = self.0.wrapping_add(1);
            u32::from(self.0).wrapping_mul(2654435761)
        }
        fn next_u64(&mut self) -> u64 {
            u64::from(self.next_u32()) << 32 | u64::from(self.next_u32())
        }
        fn fill_bytes(&mut self, d: &mut [u8]) {
            for x in d {
                *x = self.next_u32() as u8;
            }
        }
        fn try_fill_bytes(&mut self, d: &mut [u8]) -> Result<(), p256::elliptic_curve::rand_core::Error> {
            self.fill_bytes(d);
            Ok(())
        }
    }
    impl CryptoRng for R {}
    let s: Signature = sk.sign_with_rng(&mut R(seed), msg);
    base64::engine::general_purpose::STANDARD.encode(s.to_der().as_bytes())
}

fn phone_keys(seed: u8) -> (Key, Key) {
    (key(seed), key(seed.wrapping_add(100)))
}

/// The ask and its `HardwareAllow` for the held bundle, then confirm: the new client's id.
fn allow_and_confirm(t: &T, g: &Grants) -> String {
    let fp = t.app.v1.pairing.lock().unwrap().as_ref().unwrap().checked.as_ref().unwrap().fingerprint.clone();
    let ask = t.app.client_enroll_ask(&fp, g).unwrap().expect("a QR pairing always opens the dialog");
    // Read-only grants: the dialog claims no powers it isn't giving.
    if !crate::api::clients::needs_native_allow(g) {
        assert!(!crate::native_allow::ask_text(&ask).contains("spend in"), "{}", crate::native_allow::ask_text(&ask));
    }
    let c = t.app.client_enroll_confirm(&fp, g, Some(HardwareAllow::from_ask_for_test(&ask))).unwrap();
    c["id"].as_str().unwrap().to_string()
}

/// First valid bundle holds; a resend (the same bytes, an altered-but-valid signature, a
/// fresh signature by the same keys) answers the state; after Allow a resend's `enrolled`
/// carries the new client's id, and nothing else carries `client`.
#[tokio::test]
async fn qr_route_holds_then_resends_answer_the_state_and_enrolled_carries_the_id() {
    let t = serve("qr-hold").await;
    let (id, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(80);
    let b = qr_bundle(&t.install, &ch, "phone-1", &r, Some(&s));
    let (code, v, _) = post(&t, &b).await;
    assert_eq!((code, &v), (202, &json!({"state": "waiting"})));
    assert!(crate::native_qr::test_seam::calls(id).contains(&"answered"), "the QR window wasn't told");
    let view = t.app.v1.view_log.lock().unwrap().clone();
    assert!(view.iter().any(|v| v["step"] == "fingerprint" && v["pending"]["dev"] == "phone-1"), "{view:?}");
    assert!(audit(&t).contains("PAIR_QR_ANSWERED dev=phone-1"));
    // Resends.
    let (code, v, _) = post(&t, &b).await;
    assert_eq!((code, &v), (200, &json!({"state": "waiting"})));
    let mut altered = b.clone();
    altered["pop_r"] = json!(flip_s(b["pop_r"].as_str().unwrap()));
    altered["pop_s"] = json!(flip_s(b["pop_s"].as_str().unwrap()));
    assert_ne!(altered, b);
    let (code, v, _) = post(&t, &altered).await;
    assert_eq!((code, &v), (200, &json!({"state": "waiting"})), "an altered-signature resend");
    let msg = super::clients::enroll_pop_string(&t.install, &ch, "phone-1", &r.1, Some(&s.1));
    let mut again = b.clone();
    again["pop_r"] = json!(sign_again(&r.0, &msg, 1));
    again["pop_s"] = json!(sign_again(&s.0, &msg, 2));
    assert_ne!(again["pop_r"], b["pop_r"]);
    let (code, v, _) = post(&t, &again).await;
    assert_eq!((code, &v), (200, &json!({"state": "waiting"})), "a signed-again resend");
    // Allow: the resend hears enrolled, with the id.
    let cid = allow_and_confirm(&t, &grants(&t.a.1, &["read"]));
    let (code, v, _) = post(&t, &b).await;
    assert_eq!((code, &v), (200, &json!({"state": "enrolled", "client": cid})));
    assert!(crate::native_qr::test_seam::calls(id).contains(&"close"), "the QR window wasn't closed");
    // After 60 s: 410, without client.
    t.app.qr_ended_age_for_test(crate::app::QR_ENDED_KEEP_S);
    let (code, v, _) = post(&t, &b).await;
    assert_eq!(code, 410);
    assert!(v.get("client").is_none());
}

/// A second device's valid bundle (another sign_key, read_key or dev) burns the offer:
/// `409` to it, `contested` to the first, the window closed, the audit and an urgent toast
/// with no code. The challenge is kept after the first answer, so a second bundle still
/// verifies and burns (it doesn't get `410`).
#[tokio::test]
async fn qr_route_a_second_device_burns_the_offer() {
    let t = serve("qr-burn").await;
    for (n, variant) in ["sign_key", "read_key", "dev"].iter().enumerate() {
        let (id, ch) = qr_start(&t, None);
        let seed = 90 + 3 * n as u8;
        let (r, s) = phone_keys(seed);
        let first = qr_bundle(&t.install, &ch, "phone-1", &r, Some(&s));
        assert_eq!(post(&t, &first).await.0, 202);
        let (r2, s2) = phone_keys(seed + 1);
        let second = match *variant {
            "sign_key" => qr_bundle(&t.install, &ch, "phone-1", &r, Some(&s2)),
            "read_key" => qr_bundle(&t.install, &ch, "phone-1", &r2, Some(&s)),
            _ => qr_bundle(&t.install, &ch, "phone-2", &r, Some(&s)),
        };
        let mut rx = t.app.hub.tx.subscribe();
        let (code, v, _) = post(&t, &second).await;
        assert_eq!((code, v["error"].as_str()), (409, Some("offer_contested")), "{variant}: {v}");
        let (code, v, _) = post(&t, &first).await;
        assert_eq!((code, &v), (200, &json!({"state": "contested"})), "{variant}");
        assert!(t.app.v1.pairing.lock().unwrap().is_none(), "{variant}: the offer is still live");
        assert!(crate::native_qr::test_seam::calls(id).contains(&"close"));
        let mut toast = false;
        while let Ok(l) = rx.try_recv() {
            assert!(!l.contains(&ch), "the challenge reached the hub");
            toast |= l.contains("a second device used this code") && l.contains("urgent");
        }
        assert!(toast, "{variant}: no urgent toast");
        // The second device's resend learns nothing more.
        assert_eq!(post(&t, &second).await.0, 410);
    }
    assert!(audit(&t).contains("PAIR_QR_CONTESTED"));
}

/// Every `410` case gives the same answer (apart from the random request id), so a caller
/// without the code learns nothing; none of them touches the offer.
#[tokio::test]
async fn qr_route_every_410_is_the_same_answer() {
    let t = serve("qr-410").await;
    let (r, s) = phone_keys(110);
    let norm = |v: &Value, head: &str| {
        let mut v = v.clone();
        v.as_object_mut().unwrap().remove("request_id");
        let head: Vec<&str> = head.lines().filter(|l| !l.to_ascii_lowercase().starts_with("date:")).collect();
        (v.to_string(), head.join("\n"))
    };
    let mut answers = vec![];
    // No pairing live.
    let b = qr_bundle(&t.install, "0123456789", "d", &r, Some(&s));
    let (code, v, head) = post(&t, &b).await;
    answers.push(("none live", code, norm(&v, &head)));
    // A paste pairing live (its own challenge, even).
    let line = t.app.client_enroll_begin("p", "phone", None).unwrap();
    let pch = line.rsplit(':').next().unwrap().to_string();
    let (code, v, head) = post(&t, &qr_bundle(&t.install, &pch, "d", &r, Some(&s))).await;
    answers.push(("paste live", code, norm(&v, &head)));
    assert!(t.app.v1.pairing.lock().unwrap().as_ref().unwrap().checked.is_none(), "the route touched a paste pairing");
    // QR live: wrong challenge, wrong install, pops that don't verify, no sign_key, keys
    // already paired.
    let paired = pair_phone(&t, 160, None);
    let (pr, ps) = phone_keys(160);
    assert!(client(&t, &paired.id).revoked_at.is_none());
    let (_, ch) = qr_start(&t, None);
    for (what, b) in [
        ("wrong challenge", qr_bundle(&t.install, "0123456789", "d", &r, Some(&s))),
        ("wrong install", qr_bundle("00000000000000000000000000", &ch, "d", &r, Some(&s))),
        ("bad pop_s", { let mut b = qr_bundle(&t.install, &ch, "d", &r, Some(&s)); b["pop_s"] = b["pop_r"].clone(); b }),
        ("bad pop_r", { let mut b = qr_bundle(&t.install, &ch, "d", &r, Some(&s)); b["pop_r"] = b["pop_s"].clone(); b }),
        ("no sign_key", qr_bundle(&t.install, &ch, "d", &r, None)),
        ("keys in use", qr_bundle(&t.install, &ch, "d", &pr, Some(&ps))),
    ] {
        let (code, v, head) = post(&t, &b).await;
        answers.push((what, code, norm(&v, &head)));
    }
    assert!(t.app.v1.pairing.lock().unwrap().as_ref().unwrap().checked.is_none(), "a 410 touched the offer");
    // Expired.
    t.app.v1.pairing.lock().unwrap().as_mut().unwrap().expires = crate::store::now() as i64 - 1;
    let (code, v, head) = post(&t, &qr_bundle(&t.install, &ch, "d", &r, Some(&s))).await;
    answers.push(("expired", code, norm(&v, &head)));
    let first = answers[0].clone();
    assert_eq!(first.1, 410);
    assert_eq!(first.2 .0, json!({"error": "offer_gone", "message": "no pairing is waiting for this code", "status": 410}).to_string());
    for a in &answers {
        assert_eq!((a.1, &a.2), (first.1, &first.2), "{} answers differently", a.0);
    }
}

/// The line the app really builds passes the `qr_line` rule (the phone's parser), for paste
/// (what the view shows) and for QR (what the window receives).
#[tokio::test]
async fn the_pairing_lines_the_app_builds_pass_the_qr_line_rule() {
    use super::vectors::qr_line_ok;
    let t = serve("qr-line-real").await;
    for _ in 0..20 {
        let line = t.app.client_enroll_begin("p", "phone", None).unwrap();
        assert!(qr_line_ok(&line), "paste line refused: {line}");
        let (id, ch) = qr_start(&t, None);
        let lines = crate::native_qr::test_seam::LINES.lock().unwrap().clone();
        let qr = &lines.iter().find(|(i, _)| *i == id).expect("the window got no line").1;
        assert!(qr_line_ok(qr), "QR line refused: {qr}");
        assert!(qr.ends_with(&format!(":{ch}")) && qr.contains(&t.install));
        assert_eq!(qr.len(), 50);
        // Stay under the 5-offers cap.
        t.app.v1.qr.lock().unwrap().offers_clear_for_test();
    }
}

/// review-073b-q LOW 1: at the 10 minutes the window's timer ends the pairing; the
/// companion's resend then hears `expired`, not `cancelled` (§1.3.1).
#[tokio::test]
async fn the_window_ending_at_the_ten_minutes_is_expired_not_cancelled() {
    let t = serve("qr-expire-timer").await;
    let (id, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(170);
    let b = qr_bundle(&t.install, &ch, "d", &r, Some(&s));
    assert_eq!(post(&t, &b).await.0, 202);
    t.app.v1.pairing.lock().unwrap().as_mut().unwrap().expires = crate::store::now() as i64 - 1;
    // What the window's expiry timer does.
    t.app.qr_window_ended(id);
    let (code, v, _) = post(&t, &b).await;
    assert_eq!((code, &v), (200, &json!({"state": "expired"})));
    // Before the 10 minutes, the window ending (Cancel, close) is `cancelled`.
    let (id, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(171);
    let b = qr_bundle(&t.install, &ch, "d", &r, Some(&s));
    assert_eq!(post(&t, &b).await.0, 202);
    t.app.qr_window_ended(id);
    let (code, v, _) = post(&t, &b).await;
    assert_eq!((code, &v), (200, &json!({"state": "cancelled"})));
}

/// review-073b-q LOW 2: a pairing that ends while its window is still opening must not
/// leave a window showing a dead code (one window at a time).
#[tokio::test]
async fn a_pairing_ended_while_its_window_opens_leaves_no_window() {
    let t = serve("qr-open-race").await;
    let app = t.app.clone();
    // The pairing is cancelled from the view while the window is being made.
    *crate::native_qr::test_seam::DURING_OPEN.lock().unwrap() = Some((t.install.clone(), Box::new(move || app.client_enroll_cancel())));
    let r = t.app.client_enroll_begin_qr("p", "phone", None);
    let calls = crate::native_qr::test_seam::CALLS.lock().unwrap().clone();
    let id = calls.iter().rev().find(|(w, _)| *w == "open").unwrap().1;
    assert!(t.app.v1.pairing.lock().unwrap().is_none());
    assert!(!crate::native_qr::test_seam::is_open(id), "a window for a dead pairing is still open ({r:?})");
}

/// rereview-073b-q LOW 1: two QR starts at once (a double click: each start is its own task)
/// never have two windows opening together, so the live window can't drop out of reach.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_one_qr_start_runs_at_a_time() {
    let t = std::sync::Arc::new(serve("qr-two-starts").await);
    *crate::native_qr::test_seam::DURING_OPEN.lock().unwrap() = Some((t.install.clone(), Box::new(|| std::thread::sleep(std::time::Duration::from_millis(400)))));
    let (a, b) = (t.app.clone(), t.app.clone());
    let first = std::thread::spawn(move || a.client_enroll_begin_qr("p", "phone", None));
    std::thread::sleep(std::time::Duration::from_millis(100));
    let second = std::thread::spawn(move || b.client_enroll_begin_qr("p", "phone", None));
    let (r1, r2) = (first.join().unwrap(), second.join().unwrap());
    assert!(!crate::native_qr::test_seam::OVERLAPPED.lock().unwrap().contains(&t.install), "two QR windows were opening at once ({r1:?}, {r2:?})");
    // The second start wins; exactly its window is open.
    assert!(r2.is_ok(), "{r2:?}");
    let live = t.app.v1.pairing.lock().unwrap().as_ref().unwrap().id;
    assert!(crate::native_qr::test_seam::is_open(live));
}

/// review-073b-q LOW 4: whether a QR pairing (or an end record) is live doesn't change the
/// work a request that doesn't verify costs: always the same two pop checks.
#[tokio::test]
async fn a_failed_bundle_costs_the_same_whether_or_not_a_pairing_is_live() {
    let t = serve("qr-shape").await;
    let (r, s) = phone_keys(175);
    let wrong = qr_bundle(&t.install, "0123456789", "d", &r, Some(&s));
    let checks = |t: &T| t.app.v1.qr_checks.load(std::sync::atomic::Ordering::SeqCst);
    let mut costs = vec![];
    let before = checks(&t);
    assert_eq!(post(&t, &wrong).await.0, 410);
    costs.push(("nothing live", checks(&t) - before));
    let (_, ch) = qr_start(&t, None);
    let before = checks(&t);
    assert_eq!(post(&t, &wrong).await.0, 410);
    costs.push(("a pairing live", checks(&t) - before));
    let (r2, s2) = phone_keys(176);
    assert_eq!(post(&t, &qr_bundle(&t.install, &ch, "d", &r2, Some(&s2))).await.0, 202);
    t.app.client_enroll_cancel();
    let before = checks(&t);
    assert_eq!(post(&t, &wrong).await.0, 410);
    costs.push(("an end record", checks(&t) - before));
    qr_start(&t, None);
    let before = checks(&t);
    assert_eq!(post(&t, &wrong).await.0, 410);
    costs.push(("live and an end record", checks(&t) - before));
    assert!(costs.iter().all(|c| c.1 == 2), "{costs:?}");
}

/// redteam-073b LOW 1: the route's body is `{"bundle": {…}}` only. JSON arrays (serde reads a
/// struct from a sequence) are refused with the same 400 as other malformed bodies, and
/// touch nothing; the object form still works.
#[tokio::test]
async fn qr_route_refuses_array_shaped_bodies() {
    let t = serve("qr-arrays").await;
    let (_, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(180);
    let b = qr_bundle(&t.install, &ch, "d", &r, Some(&s));
    let seq = json!([1, b["dev"], b["read_key"], b["sign_key"], b["pop_r"], b["pop_s"]]);
    for (what, body) in [
        ("an array body with an array bundle", json!([seq])),
        ("an array body with an object bundle", json!([b])),
        ("an object body with an array bundle", json!({"bundle": seq})),
    ] {
        let (code, v, _) = post_raw(&t, &body.to_string(), "").await;
        assert_eq!((code, v["error"].as_str()), (400, Some("bad_request")), "{what}: {v}");
        assert!(t.app.v1.pairing.lock().unwrap().as_ref().unwrap().checked.is_none(), "{what}: the bundle was held");
    }
    assert_eq!(post(&t, &b).await.0, 202);
}

/// redteam-073b LOW 2: bundles that parse but don't verify are counted whatever is live, so
/// the "bundles that don't match a code" heads-up says nothing about whether a pairing is
/// live: the same 50 failures raise it once, idle or live, and the answers stay 410.
#[tokio::test]
async fn the_failure_heads_up_is_the_same_idle_or_live() {
    let headsups = |t: &T| t.app.store.lock().unwrap().needs.iter().filter(|n| n.title == "Pairing bundles that don't match a code").count();
    for live in [false, true] {
        let t = serve(if live { "qr-headsup-live" } else { "qr-headsup-idle" }).await;
        if live {
            qr_start(&t, None);
        }
        let (r, s) = phone_keys(185);
        let wrong: super::clients::Bundle = serde_json::from_value(qr_bundle(&t.install, "0123456789", "d", &r, Some(&s))).unwrap();
        for _ in 0..crate::app::QR_FAIL_HEADSUP {
            assert_eq!(t.app.pairing_answer(&wrong), crate::app::PairAnswer::Gone);
        }
        assert_eq!(headsups(&t), 1, "live={live}");
        // Once an hour: more failures raise no second one.
        for _ in 0..crate::app::QR_FAIL_HEADSUP {
            t.app.pairing_answer(&wrong);
        }
        assert_eq!(headsups(&t), 1, "live={live}: a second heads-up within the hour");
    }
}

/// Paste and QR don't mix; `qr: true` is refused for a program on this PC; a failed
/// capture exclusion drops the offer; at most 5 QR offers in 10 minutes.
#[tokio::test]
async fn qr_and_paste_refuse_each_other_and_qr_is_for_phones_only() {
    let t = serve("qr-mix").await;
    assert!(t.app.client_enroll_begin_qr("p", "pc", None).unwrap_err().contains("phones"));
    let (_, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(120);
    let pasted = bundle(&t.install, &ch, &r, Some(&s));
    assert!(t.app.client_enroll_bundle(&pasted).unwrap_err().contains("scan"), "paste took a QR pairing's bundle");
    // QR: only read ticked, and still no enrolment without the HardwareAllow.
    assert_eq!(post(&t, &qr_bundle(&t.install, &ch, "d", &r, Some(&s))).await.0, 202);
    let fp = t.app.v1.pairing.lock().unwrap().as_ref().unwrap().checked.as_ref().unwrap().fingerprint.clone();
    let g = grants(&t.a.1, &["read"]);
    assert!(t.app.client_enroll_confirm(&fp, &g, None).unwrap_err().contains("native Allow"), "a QR pairing enrolled from a webview click");
    // A failed capture exclusion: no offer.
    crate::native_qr::test_seam::FAIL.lock().unwrap().push(t.install.clone());
    assert!(t.app.client_enroll_begin_qr("p", "phone", None).unwrap_err().contains("screen capture"));
    assert!(t.app.v1.pairing.lock().unwrap().is_none(), "the offer survived a failed capture exclusion");
    crate::native_qr::test_seam::FAIL.lock().unwrap().retain(|i| *i != t.install);
    // 5 offers in 10 minutes (two used above).
    for _ in 0..3 {
        t.app.client_enroll_begin_qr("p", "phone", None).unwrap();
    }
    assert!(t.app.client_enroll_begin_qr("p", "phone", None).unwrap_err().contains("Too many"));
    assert!(t.app.client_enroll_begin("p", "phone", None).is_ok(), "paste isn't capped");
}

/// QR Replace: the target goes through the dialog, and the swap happens at the new
/// client's first authenticated request, as for paste.
#[tokio::test]
async fn qr_pairing_replaces_through_the_dialog() {
    let t = serve("qr-replace").await;
    let old = pair_phone(&t, 125, None);
    let (_, ch) = qr_start(&t, Some(&old.id));
    let (r, s) = phone_keys(126);
    assert_eq!(post(&t, &qr_bundle(&t.install, &ch, "d", &r, Some(&s))).await.0, 202);
    let cid = allow_and_confirm(&t, &grants(&t.a.1, &["read"]));
    assert_eq!(client(&t, &cid).replaces.as_deref(), Some(old.id.as_str()));
    let new = C { id: cid, sk: r.0, ssk: Some(s.0) };
    assert_eq!(t.req(&new, "GET", "/api/v1/me", "", "").await.0, 200);
    assert!(client(&t, &old.id).revoked_at.is_some());
}

/// Credentials are refused on both routes (never read), unknown fields and over 4 KiB are
/// refused, and `GET` answers the install id only.
#[tokio::test]
async fn qr_route_refuses_credentials_unknown_fields_and_big_bodies() {
    let t = serve("qr-creds").await;
    let (_, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(130);
    let body = json!({"bundle": qr_bundle(&t.install, &ch, "d", &r, Some(&s))}).to_string();
    let secret = "x".repeat(32);
    let token = "t".repeat(40);
    let hdr = crate::app::MCP_SECRET_HEADER;
    let creds = [
        "Authorization: Orch-Sig v=1,client=c_X,ts=1,nonce=n,sig=AA==\r\n".to_string(),
        format!("Authorization: Bearer {secret}\r\n"),
        "Orch-Intent: v=1,client=c_X\r\n".to_string(),
        format!("X-Orch-Token: {token}\r\n"),
        format!("{hdr}: {secret}\r\n"),
    ];
    for method in ["GET", "POST"] {
        for h in &creds {
            let (code, _, b) = raw(t.port, method, "/api/v1/pairing", h, &body).await;
            assert_eq!(code, 401, "{method} {h}: {b}");
        }
        let (code, _, b) = raw(t.port, method, &format!("/api/v1/pairing?t={token}"), "", &body).await;
        assert_eq!(code, 401, "{method} ?t=: {b}");
    }
    assert!(t.app.v1.pairing.lock().unwrap().as_ref().unwrap().checked.is_none(), "a refused request was held");
    let mut extra: Value = serde_json::from_str(&body).unwrap();
    extra["challenge"] = json!(ch);
    assert_eq!(post_raw(&t, &extra.to_string(), "").await.0, 400, "an unknown top-level field");
    let mut extra: Value = serde_json::from_str(&body).unwrap();
    extra["bundle"]["name"] = json!("x");
    assert_eq!(post_raw(&t, &extra.to_string(), "").await.0, 400, "an unknown bundle field");
    let mut big: Value = serde_json::from_str(&body).unwrap();
    big["bundle"]["dev"] = json!("d".repeat(5000));
    assert_eq!(post_raw(&t, &big.to_string(), "").await.0, 400, "over 4 KiB");
    let (code, _, b) = raw(t.port, "GET", "/api/v1/pairing", "", "").await;
    assert_eq!(code, 200);
    assert_eq!(serde_json::from_str::<Value>(&b).unwrap(), json!({"install_id": t.install}));
    // And it all still works.
    assert_eq!(post_raw(&t, &body, "").await.0, 202);
}

/// Only the exact method and path skip auth: near misses get the ordinary auth answer,
/// and a bad Host or any Origin is refused on both routes.
#[tokio::test]
async fn qr_route_no_auth_is_an_exact_match_after_host_and_origin() {
    let t = serve("qr-exact").await;
    qr_start(&t, None);
    let body = json!({"bundle": {}}).to_string();
    for (m, path) in [
        ("POST", "/api/v1/pairing/"), ("POST", "/api/v1/Pairing"), ("POST", "/api/v1/pairing/x"), ("PUT", "/api/v1/pairing"),
        ("DELETE", "/api/v1/pairing"), ("POST", "/api/v1//pairing"), ("POST", "/api/v1/p%61iring"), ("GET", "/api/v1/PAIRING"),
        ("GET", "/api/v1/pairing/"), ("PATCH", "/api/v1/pairing"), ("HEAD", "/api/v1/pairing"),
    ] {
        let (code, _, b) = raw(t.port, m, path, "", &body).await;
        assert_eq!(code, 401, "{m} {path}: {b}");
        if m != "HEAD" {
            assert_eq!(serde_json::from_str::<Value>(&b).unwrap()["error"], "client_auth_required", "{m} {path}: {b}");
        }
    }
    for m in ["GET", "POST"] {
        let (code, _, b) = raw(t.port, m, "/api/v1/pairing", "Origin: http://localhost\r\n", &body).await;
        assert_eq!(code, 403, "{m} with Origin: {b}");
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", t.port)).await.unwrap();
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let req = format!("{m} /api/v1/pairing HTTP/1.1\r\nHost: evil.example:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", t.port, body.len());
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = vec![];
        s.read_to_end(&mut out).await.unwrap();
        assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 403"), "{m} with a bad Host");
    }
}

/// Load: while other tasks flood the route with bundles that don't verify, the real bundle
/// is still held within a few `503` retries, nothing is ever `429`, and the failures raise
/// the heads-up once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn qr_route_a_flood_never_locks_the_real_phone_out() {
    let t = std::sync::Arc::new(serve("qr-flood").await);
    let (_, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(140);
    let bad = json!({"bundle": qr_bundle(&t.install, "0123456789", "d", &r, Some(&s))}).to_string();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    // Flood answers that recorded a failure (`410`): the flood runs until there are enough of
    // these for the heads-up, however slow a loaded machine makes each request.
    let failed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut flood = vec![];
    for _ in 0..12 {
        let (t, bad, stop, failed) = (t.clone(), bad.clone(), stop.clone(), failed.clone());
        flood.push(tokio::spawn(async move {
            let mut codes = vec![];
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                let code = raw(t.port, "POST", "/api/v1/pairing", "", &bad).await.0;
                match code {
                    410 => _ = failed.fetch_add(1, std::sync::atomic::Ordering::SeqCst),
                    // Busy: back off a little, so a route that is always busy doesn't spin.
                    503 => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
                    // A wrong answer ends the flood now; the assertions below name it.
                    _ => stop.store(true, std::sync::atomic::Ordering::Relaxed),
                }
                codes.push(code);
            }
            codes
        }));
    }
    let wait_for = |n: usize, what: &'static str| {
        let (failed, stop) = (failed.clone(), stop.clone());
        async move {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(120);
            while failed.load(std::sync::atomic::Ordering::SeqCst) < n && !stop.load(std::sync::atomic::Ordering::Relaxed) {
                assert!(std::time::Instant::now() < deadline, "{what}: only {} flood failures in 120 s", failed.load(std::sync::atomic::Ordering::SeqCst));
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
        }
    };
    // The real phone only starts once the flood is being answered, so it gets in during it.
    wait_for(1, "the flood never got under way").await;
    let good = json!({"bundle": qr_bundle(&t.install, &ch, "d", &r, Some(&s))}).to_string();
    let mut tries = 0;
    let held = loop {
        tries += 1;
        let (code, _, _) = raw(t.port, "POST", "/api/v1/pairing", "", &good).await;
        assert_ne!(code, 429);
        if code != 503 || tries > 10 {
            break code;
        }
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    };
    wait_for(crate::app::QR_FAIL_HEADSUP, "the flood didn't reach the heads-up size").await;
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let mut all = vec![];
    for f in flood {
        all.extend(f.await.unwrap());
    }
    assert_eq!(held, 202, "the real bundle wasn't held within {tries} tries");
    assert!(all.iter().all(|&c| c == 410 || c == 503), "flood answers: {:?}", all.iter().filter(|&&c| c != 410 && c != 503).collect::<Vec<_>>());
    // Only answers that recorded a failure count towards the heads-up, not the `503`s.
    let gone = all.iter().filter(|&&c| c == 410).count();
    assert!(gone >= crate::app::QR_FAIL_HEADSUP, "only {gone} flood answers were 410 (of {})", all.len());
    let headsups = t.app.store.lock().unwrap().needs.iter().filter(|n| n.title == "Pairing bundles that don't match a code").count();
    assert_eq!(headsups, 1);
}

/// Busy: while every pop-check slot is taken, a valid bundle waits the slot wait out, then gets
/// `503 busy` with `Retry-After: 1` (never `429`), and nothing is held or spent: once a slot
/// is free the same bundle is held.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn qr_route_answers_503_with_retry_after_while_every_slot_is_taken() {
    let t = serve("qr-busy").await;
    let (_, ch) = qr_start(&t, None);
    let (r, s) = phone_keys(160);
    let good = qr_bundle(&t.install, &ch, "d", &r, Some(&s));
    let free = t.app.v1.qr_slots.available_permits();
    assert!(free > 0, "no pop-check slots at all");
    let slots = t.app.v1.qr_slots.try_acquire_many(free as u32).expect("the slots were free");
    let start = std::time::Instant::now();
    // Bounded: a slot wait that never ran out would hang here, not pass.
    let (code, v, head) = tokio::time::timeout(std::time::Duration::from_secs(30), post(&t, &good)).await.expect("no answer in 30 s while busy");
    let waited = start.elapsed();
    assert_eq!(code, 503, "{v}");
    assert_eq!(v["error"], "busy", "{v}");
    assert!(head.to_lowercase().contains("\r\nretry-after: 1\r\n"), "no `Retry-After: 1`: {head}");
    assert!(waited >= std::time::Duration::from_millis(crate::app::QR_SLOT_WAIT_MS), "answered busy after {waited:?}, before the slot wait ran out");
    assert!(t.app.v1.pairing.lock().unwrap().as_ref().unwrap().checked.is_none(), "a busy request was held");
    drop(slots);
    assert_eq!(post(&t, &good).await.0, 202, "the bundle wasn't held once a slot was free");
}

/// No leaks: a canary challenge never appears in the webview's IPC results, the audit, the
/// app log, state.json, events or toasts, through hold, burn and enrolment.
#[tokio::test]
async fn qr_challenge_never_leaks() {
    let t = serve("qr-leak").await;
    let mut rx = t.app.hub.tx.subscribe();
    let mut challenges = vec![];
    // Enrolled.
    let (_, ch) = qr_start(&t, None);
    challenges.push(ch.clone());
    let (r, s) = phone_keys(150);
    post(&t, &qr_bundle(&t.install, &ch, "d", &r, Some(&s))).await;
    allow_and_confirm(&t, &grants(&t.a.1, &["read"]));
    // Burned.
    let (_, ch) = qr_start(&t, None);
    challenges.push(ch.clone());
    let (r, s) = phone_keys(151);
    post(&t, &qr_bundle(&t.install, &ch, "d", &r, Some(&s))).await;
    post(&t, &qr_bundle(&t.install, &ch, "e", &r, Some(&s))).await;
    // Cancelled, and the begin result.
    let expires = t.app.client_enroll_begin_qr("p", "phone", None).unwrap();
    challenges.push(t.app.v1.pairing.lock().unwrap().as_ref().unwrap().challenge.clone());
    t.app.client_enroll_cancel();
    let dir = &t.app.paths.data_dir;
    let mut places = vec![
        ("the begin result", expires.to_string()),
        ("the audit", audit(&t)),
        ("state.json", std::fs::read_to_string(dir.join("state.json")).unwrap_or_default()),
        ("the app log", std::fs::read_to_string(dir.join("orchestrator.log")).unwrap_or_default()),
        ("the pairing view", serde_json::to_string(&*t.app.v1.view_log.lock().unwrap()).unwrap()),
    ];
    let mut events = String::new();
    while let Ok(l) = rx.try_recv() {
        events.push_str(&l);
    }
    places.push(("events and toasts", events));
    for ch in &challenges {
        for (what, text) in &places {
            assert!(!text.contains(ch.as_str()), "the challenge reached {what}");
        }
    }
}
