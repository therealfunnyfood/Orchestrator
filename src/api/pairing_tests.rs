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
    let ask = t.app.client_enroll_ask(&fp, &g).unwrap();
    assert_eq!(ask.replaces.as_ref().map(|r| r.0.as_str()), Some(a.id.as_str()));
    assert!(crate::native_allow::ask_text(&ask).contains("Replaces \"phone 70\""));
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
