//! The locked decision core (docs/pipeline-wave5-plan.md, Slice 2a): the per-stage lock,
//! the phone gates and the Phone decisions re-enable rule.
//!
//! A phone here is a client paired through the window's own steps (native Allow, a
//! sign_key) whose intents are signed and verified for real; the core gets the same
//! `consume` the intent route passes (the nonce is used only when it's called). Threads
//! that decide enter the test's runtime and the test thread never awaits, so no queued
//! turn starts (as in pipeline_app_tests.rs).

use super::hooks::{Gap, GAP, GAP_WAIT, SCAN_PROBE};
use super::tests::{decide, fp, heard, pick, set_gate, setup, write};
use super::*;
use crate::api::auth::IntentGrant;
use crate::api::clients::tests::{bundle, key, sign};
use crate::api::intents;
use p256::ecdsa::SigningKey;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const IDS: [&str; 3] = ["p", "i", "a"];

/// A paired phone granted read, decide and chat in one workspace.
pub(in crate::app) struct Phone {
    id: String,
    fp: String,
    /// Its read_key (request signatures) and sign_key (intents).
    rk: SigningKey,
    sk: SigningKey,
}

pub(in crate::app) fn pair(app: &App, ws: &str, seed: u8) -> Phone {
    let install = app.store.lock().unwrap().install_id.clone();
    let line = app.client_enroll_begin(&format!("phone {seed}"), "phone", None).unwrap();
    let ch = line.rsplit(':').next().unwrap().to_string();
    let (r, s) = (key(seed), key(seed.wrapping_add(100)));
    let shown = app.client_enroll_bundle(&bundle(&install, &ch, &r, Some(&s))).unwrap();
    let fp = shown["fingerprint"].as_str().unwrap().to_string();
    let g: BTreeMap<String, Vec<String>> = [(orch_key(ws), vec!["read".to_string(), "decide".into(), "chat".into()])].into();
    let allow = crate::native_allow::HardwareAllow::for_test(&fp, &g, None);
    let c = app.client_enroll_confirm(&fp, &g, Some(allow)).unwrap();
    Phone { id: c["id"].as_str().unwrap().to_string(), fp, rk: r.0, sk: s.0 }
}

fn w(app: &App, ws: &str) -> crate::app::V1Ws {
    app.v1_ws(&orch_key(ws)).expect("a v1 workspace")
}

/// The phone signs a `kind` intent over `parts` for `ws`, and the app checks the signature
/// (not yet the nonce): the grant, and the nonce.
pub(in crate::app) fn grant(app: &App, ph: &Phone, ws: &str, kind: &str, parts: Vec<String>) -> (IntentGrant, String) {
    let install = app.store.lock().unwrap().install_id.clone();
    let (ts, n) = (now() as i64, format!("n{}", crate::api::clients::random_crockford(20)));
    let msg = intents::intent_string(kind, &install, &ph.id, Some(&orch_key(ws)), &parts, &ts.to_string(), &n);
    let hv = format!("v=1,kind={kind},client={},ts={ts},nonce={n},sig={}", ph.id, sign(&ph.sk, &msg));
    let clients = app.store.lock().unwrap().clients.clone();
    let (c, h) = app.v1.guard.intent_precheck(&clients, &[hv.as_bytes()], &[kind], now()).map_err(|r| r.refusal).unwrap();
    let g = app.v1.guard.intent_verify(c, &h, &msg, "test", 0, now()).map_err(|r| r.refusal).unwrap();
    (g, n)
}

/// The route's `consume`: use the grant's nonce, a signed intent's proof.
pub(in crate::app) fn consume(app: &App, g: &IntentGrant) -> Result<By, Err1> {
    app.v1.guard.intent_consume(g, now()).map(By::Client).map_err(|r| Err1::from(r.refusal))
}

/// A signed phone Approve / Redo of p/i/a in `ws` against `etag`: the reply and the nonce.
fn phone_decide(app: &Arc<App>, ph: &Phone, ws: &str, verdict: &str, note: &str, etag: &str) -> (Result<Value, Err1>, String) {
    let (g, n) = grant(app, ph, ws, "pipeline_decide", intents::pipeline_decide_parts("p", "i", "a", verdict, etag, note));
    (app.pipeline_decide_by(&w(app, ws), IDS, verdict, note, etag, || consume(app, &g)), n)
}

fn phone_pick(app: &Arc<App>, ph: &Phone, ws: &str, choice: &str, etag: &str) -> (Result<Value, Err1>, String) {
    let (g, n) = grant(app, ph, ws, "pipeline_pick", intents::pipeline_pick_parts("p", "i", "a", choice, etag));
    (app.pipeline_pick_by(&w(app, ws), IDS, choice, etag, || consume(app, &g)), n)
}

/// The etag of p/i/a as the board shows it to the phone (built as S1's view is: the
/// board's cells, hashes from the stamp cache): what the phone signs. "x" for no cell (or
/// a file with errors).
fn board_etag(app: &App, ws: &str) -> String {
    let Ok(m) = load_clean(ws, "p") else { return "x".into() };
    let floors = app.pipeline_floors(ws, "p", &m);
    let dirs = crate::api::v1_media::served_dirs(app);
    let cells = pd::cells(Path::new(ws), "p", &m, &floors, &app.pipeline_decisions(ws, "p"), &dirs, false);
    let Some(c) = cells.into_iter().find(|c| c.item == "i" && c.stage == "a" && !c.kind.is_empty()) else { return "x".into() };
    let st = m.items[0].stages["a"].clone();
    let view = pd::view_cell(&c.out, &st, c.kind == "check", &|s| app.v1_scrub(s));
    pd::cell_etag(IDS, &view, &st.status, c.kind, c.state, c.decision.as_ref())
}

fn stored(app: &App, ws: &str) -> Option<Decision> {
    app.store.lock().unwrap().pipeline_decisions.get(&pd::decision_key(ws, "p", "i", "a")).cloned()
}

/// The reply of a decision that must succeed.
fn ok(r: Result<Value, Err1>) -> Value {
    r.unwrap_or_else(|e| panic!("{} {}: {}", e.status, e.code, e.message))
}

fn code(r: &Result<Value, Err1>) -> (u16, &'static str) {
    match r {
        Ok(_) => (200, "ok"),
        Err(e) => (e.status, e.code),
    }
}

/// Run `f` on a thread inside the test's runtime.
fn spawn<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> JoinHandle<T> {
    let rt = tokio::runtime::Handle::current();
    thread::spawn(move || {
        let _in = rt.enter();
        f()
    })
}

/// The test's side of a decision parked in the gap.
struct Parked {
    arrived: mpsc::Receiver<()>,
    release: mpsc::Sender<()>,
}

impl Parked {
    /// Wait (at most `GAP_WAIT`) for the decision to be parked, holding its stage lock.
    fn arrived(&self) {
        self.arrived.recv_timeout(GAP_WAIT).expect("the decision never reached the gap (it returned or failed before its stage lock)");
    }

    /// Let the parked decision go on.
    fn release(&self) {
        self.release.send(()).expect("the parked decision stopped waiting");
    }
}

/// Park the next decision in `ws` inside its stage lock, after `decide_checked`.
fn park(ws: &str) -> Parked {
    let (arrived_tx, arrived) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    GAP.lock().unwrap().push((ws.to_string(), Gap { arrived: arrived_tx, release: release_rx }));
    Parked { arrived, release }
}

/// Wait (at most `GAP_WAIT`) until someone besides the holder has taken a clone of p/i/a's
/// stage lock to wait on it: the map, the holder, the waiter and this check's own clone.
fn waits_on_stage(app: &App, ws: &str) {
    let l = app.stage_lock(ws, "p", "a");
    let t = Instant::now();
    while Arc::strong_count(&l) < 4 {
        assert!(t.elapsed() < GAP_WAIT, "nobody came to wait on the stage lock");
        thread::sleep(Duration::from_millis(5));
    }
}

/// Give `h` up to half a second to finish (it shouldn't, while it waits on a lock).
fn finishes_soon<T>(h: &JoinHandle<T>) -> bool {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(500) {
        if h.is_finished() {
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
    false
}

/// A phone Approve on a user-gated stage with the board's etag: recorded as the phone's
/// (`client:<fp>`), the review entry closed by the user, the orchestrator told, and the new
/// etag is the one the board shows now. A Redo reaches the role's thread as the user's
/// words, naming the phone; a Pick records the choice.
#[tokio::test]
async fn a_phone_decides_a_user_gated_stage_as_the_user() {
    let (_root, app, ws, orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    app.pipeline_scan(&ws);
    let ph = pair(&app, &ws, 1);
    let (r, n) = phone_decide(&app, &ph, &ws, "approve", "", &board_etag(&app, &ws));
    let v = ok(r);
    assert_eq!(v["state"], "approved");
    assert_eq!(v["etag"].as_str().unwrap(), board_etag(&app, &ws), "the new etag is the board's");
    assert!(app.v1.guard.intent_nonce_used(&ph.id, &n));
    let d = stored(&app, &ws).unwrap();
    assert_eq!((d.verdict.as_str(), d.source.clone()), ("approved", format!("client:{}", ph.fp)));
    let need = app.store.lock().unwrap().needs.iter().find(|n| n.kind == "pipeline").cloned().unwrap();
    assert_eq!((need.status.as_str(), need.closed_by.as_str()), ("done", "user"));
    assert!(heard(&app, &orch).iter().any(|(_, t)| t.contains("approved: p/i/a")), "{:?}", heard(&app, &orch));

    std::fs::write(Path::new(&ws).join("out/a.txt"), "take 2").unwrap();
    let (r, _) = phone_decide(&app, &ph, &ws, "redo", "  tighter intro ", &board_etag(&app, &ws));
    assert_eq!(ok(r)["state"], "redo");
    assert!(heard(&app, "writer-1").contains(&("you".to_string(), "Redo p/i/a (from phone 1): tighter intro".to_string())), "{:?}", heard(&app, "writer-1"));
    assert_eq!(stored(&app, &ws).unwrap().note, "tighter intro");

    write(&ws, "user", "review", Some("writer-1"), json!({"choices": [{"id": "c1", "label": "One"}, {"id": "c2", "label": "Two"}]}));
    let (r, _) = phone_decide(&app, &ph, &ws, "approve", "", &board_etag(&app, &ws));
    assert_eq!(code(&r), (409, "has_choices"));
    let (r, _) = phone_pick(&app, &ph, &ws, "c3", &board_etag(&app, &ws));
    assert_eq!(code(&r), (404, "not_found"));
    let (r, _) = phone_pick(&app, &ph, &ws, "c2", &board_etag(&app, &ws));
    assert_eq!(ok(r)["state"], "approved");
    let d = stored(&app, &ws).unwrap();
    assert_eq!((d.verdict.as_str(), d.pick.as_str()), ("picked", "c2"));
}

/// Plan test 1: the window's Approve is parked inside the stage lock; a phone Redo signed
/// on the view from before waits, then sees the approval and gets 409 stale_view: no note
/// reaches the thread, the nonce is unused, the approval stands. Guard: the window path
/// takes the stage lock.
#[tokio::test]
async fn the_window_holds_the_stage_so_a_phone_redo_on_the_old_view_is_stale() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    let ph = pair(&app, &ws, 2);
    let (etag, wfp) = (board_etag(&app, &ws), fp(&app, &ws));
    let gap = park(&ws);
    let a = app.clone();
    let window = spawn(move || decide(&a, "approve", &wfp, ""));
    gap.arrived();
    let (a, w2) = (app.clone(), ws.clone());
    let phone = spawn(move || {
        let (r, n) = phone_decide(&a, &ph, &w2, "redo", "do it again", &etag);
        (code(&r), a.v1.guard.intent_nonce_used(&ph.id, &n))
    });
    let raced = finishes_soon(&phone);
    gap.release();
    window.join().unwrap().unwrap();
    assert_eq!(phone.join().unwrap(), ((409, "stale_view"), false));
    assert!(!raced, "the phone ran while the window held the stage");
    assert!(heard(&app, "writer-1").is_empty(), "no redo note: {:?}", heard(&app, "writer-1"));
    assert_eq!(stored(&app, &ws).unwrap().verdict, "approved");
}

/// Plan test 4: a decision recorded between the phone's start and its turn at the lock
/// makes its etag stale: 409, the nonce unused, nothing of the phone's recorded. Guards: the
/// etag is recomputed inside the lock, and `consume` comes after the compare.
#[tokio::test]
async fn the_etag_is_compared_inside_the_lock_before_the_nonce() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    let ph = pair(&app, &ws, 3);
    let (etag, wfp) = (board_etag(&app, &ws), fp(&app, &ws));
    let gap = park(&ws);
    let a = app.clone();
    let window = spawn(move || decide(&a, "redo", &wfp, "the window's note"));
    gap.arrived();
    let (a, w2) = (app.clone(), ws.clone());
    let phone = spawn(move || {
        let (r, n) = phone_decide(&a, &ph, &w2, "approve", "", &etag);
        (code(&r), a.v1.guard.intent_nonce_used(&ph.id, &n))
    });
    waits_on_stage(&app, &ws);
    gap.release();
    window.join().unwrap().unwrap();
    assert_eq!(phone.join().unwrap(), ((409, "stale_view"), false));
    let d = stored(&app, &ws).unwrap();
    assert_eq!((d.verdict.as_str(), d.source.as_str()), ("redo", "window"));
}

/// Plan test 2: phone A is parked inside the lock; phone B's Redo on the same view waits,
/// then gets 409 after A records. Guard: the phone path takes the stage lock.
#[tokio::test]
async fn two_phones_on_one_view_decide_once() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    let (pa, pb) = (pair(&app, &ws, 4), pair(&app, &ws, 5));
    let etag = board_etag(&app, &ws);
    let gap = park(&ws);
    let (a, w1, e1) = (app.clone(), ws.clone(), etag.clone());
    let first = spawn(move || code(&phone_decide(&a, &pa, &w1, "approve", "", &e1).0));
    gap.arrived();
    let (a, w2) = (app.clone(), ws.clone());
    let second = spawn(move || code(&phone_decide(&a, &pb, &w2, "redo", "no, again", &etag).0));
    let raced = finishes_soon(&second);
    gap.release();
    assert_eq!(first.join().unwrap(), (200, "ok"));
    assert_eq!(second.join().unwrap(), (409, "stale_view"));
    assert!(!raced, "phone B ran while phone A held the stage");
    assert!(heard(&app, "writer-1").is_empty());
    assert_eq!(stored(&app, &ws).unwrap().verdict, "approved");
}

/// Plan test 3: a phone Approve is parked inside the lock; the window's gate change
/// user -> check on that stage doesn't finish before the phone records; after it, a phone
/// Approve is 403 window_only. Guard: `pipeline_set_gate` takes the stage lock.
#[tokio::test]
async fn a_gate_change_waits_for_the_phone_that_holds_the_stage() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    let ph = pair(&app, &ws, 6);
    let etag = board_etag(&app, &ws);
    let gap = park(&ws);
    let (a, w1) = (app.clone(), ws.clone());
    let phone = spawn(move || code(&phone_decide(&a, &ph, &w1, "approve", "", &etag).0));
    gap.arrived();
    let a = app.clone();
    let gate = spawn(move || set_gate(&a, "a", json!("check")));
    let raced = finishes_soon(&gate);
    gap.release();
    assert_eq!(phone.join().unwrap(), (200, "ok"));
    gate.join().unwrap().unwrap();
    assert!(!raced, "the gate changed while the phone held the stage");
    std::fs::write(Path::new(&ws).join("out/a.txt"), "take 2").unwrap();
    let ph = pair(&app, &ws, 7);
    let (r, n) = phone_decide(&app, &ph, &ws, "approve", "", &board_etag(&app, &ws));
    assert_eq!(code(&r), (403, "window_only"));
    assert!(!app.v1.guard.intent_nonce_used(&ph.id, &n));
}

/// Plan tests 5 and 6 (and the orchestrator's check of the refusal's place): every check
/// cell, whatever its result (fail, warn, none, a pass), a check set by
/// the user's gate over a file's "user", and an `auto` stage are 403 window_only for the
/// phone, Approve and Redo alike: nothing recorded, no note, no take, the nonce unused. A
/// result the file can't have ("PASS", agent text) makes the file refused: 404.
/// Guard: the not-`user` refusal under `Compare::None` (mutations: refuse only fail; drop it,
/// so the old errors answer).
#[tokio::test]
async fn the_phone_never_decides_a_check_cell_or_an_auto_stage() {
    let (_root, app, ws, orch) = setup();
    let ph = pair(&app, &ws, 8);
    let refused_as = |what: &str, want: (u16, &str)| {
        for (verdict, note) in [("approve", ""), ("redo", "again")] {
            let (r, n) = phone_decide(&app, &ph, &ws, verdict, note, &board_etag(&app, &ws));
            assert_eq!(code(&r), want, "{what} {verdict}");
            assert!(!app.v1.guard.intent_nonce_used(&ph.id, &n), "{what}: nonce used");
            assert!(stored(&app, &ws).is_none(), "{what}: recorded");
            assert!(heard(&app, "writer-1").is_empty() && heard(&app, &orch).is_empty(), "{what}: a note went out");
            assert!(!app.paths.data_dir.join("pipeline-takes").exists(), "{what}: a take was kept");
        }
    };
    let refused = |what: &str| refused_as(what, (403, "window_only"));
    let gate = |app: &App| {
        let m = load_clean(&ws, "p").unwrap();
        pd::effective(&app.pipeline_floors(&ws, "p", &m), &m, "a").gate
    };
    // First, while the workspace has no floors: the file's "check" is the stage's floor.
    let checks = [json!({"result": "fail"}), json!({"result": "warn"}), Value::Null, json!({"result": "pass"})];
    for c in &checks {
        let extra = if c.is_null() { json!({}) } else { json!({"check": c}) };
        write(&ws, "check", "review", Some("writer-1"), extra);
        assert_eq!(gate(&app), "check");
        refused(&format!("check {c}"));
    }
    // Any other result ("PASS", agent text) is an error in the file (pipeline.rs
    // CHECK_RESULTS): the whole file is refused, before any stage is read.
    for r in ["PASS", "looks fine to me"] {
        write(&ws, "check", "review", Some("writer-1"), json!({"check": {"result": r}}));
        assert!(load_clean(&ws, "p").is_err());
        refused_as(&format!("check {r}"), (404, "not_found"));
    }
    // The user's own gate (the window's setting) can loosen a stage to auto.
    write(&ws, "check", "review", Some("writer-1"), json!({}));
    set_gate(&app, "a", json!("auto")).unwrap();
    assert_eq!(gate(&app), "auto");
    refused("auto");
    set_gate(&app, "a", Value::Null).unwrap();
    for r in ["pass", "fail", "warn"] {
        write(&ws, "user", "review", Some("writer-1"), json!({"check": {"result": r}}));
        set_gate(&app, "a", json!("check")).unwrap();
        assert_eq!(gate(&app), "check");
        refused(&format!("user's check gate, {r}"));
        set_gate(&app, "a", Value::Null).unwrap();
    }
}

/// Plan test 7: a client's request signature (not a signed intent), or any proof but a
/// signed intent, from `consume` is 403 window_only: nothing recorded, no note. Guard:
/// `by.is_intent()` after `consume`.
#[tokio::test]
async fn only_a_signed_intent_proof_decides_for_the_phone() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    let ph = pair(&app, &ws, 9);
    let install = app.store.lock().unwrap().install_id.clone();
    let (ts, n, target) = (now() as i64, format!("n{}", crate::api::clients::random_crockford(20)), "/api/v1/workspaces/x/pipelines/p/items/i/stages/a/decision");
    let msg = crate::api::clients::req_string(&install, &ph.id, "POST", target, &crate::phone::sha256_hex(""), &ts.to_string(), &n);
    let hv = format!("Orch-Sig v=1,client={},ts={ts},nonce={n},sig={}", ph.id, sign(&ph.rk, &msg));
    let clients = app.store.lock().unwrap().clients.clone();
    let authed = app.v1.guard.authenticate(&clients, &install, 0, &[hv.as_bytes()], "POST", target, b"", crate::api::auth::Class::Write, now(), &crate::api::Transport::Loopback)
        .map_err(|r| r.refusal).unwrap();
    assert_eq!(authed.proof.kind(), crate::api::auth::ProofKind::Request);
    for (what, by) in [("request", By::Client(authed.proof.clone())), ("window", By::window_for_test())] {
        for verdict in ["approve", "redo"] {
            let r = app.pipeline_decide_by(&w(&app, &ws), IDS, verdict, "again", &board_etag(&app, &ws), || Ok(by.clone()));
            assert_eq!(code(&r), (403, "window_only"), "{what} {verdict}");
        }
    }
    assert!(stored(&app, &ws).is_none());
    assert!(heard(&app, "writer-1").is_empty());
}

/// Plan test 9: the window shows workspace A, the phone decides in B: B's decision is
/// recorded, A's stage untouched. Guard: `decide_checked` takes the caller's workspace.
#[tokio::test]
async fn the_phone_decides_in_its_own_workspace_not_the_windows() {
    let (root, app, a, _orch) = setup();
    let b = root.join("ws-b").to_string_lossy().to_string();
    std::fs::create_dir_all(Path::new(&b).join("out")).unwrap();
    std::fs::write(Path::new(&b).join("out/a.txt"), "take 1").unwrap();
    {
        let mut st = app.store.lock().unwrap();
        st.orchestrators.insert(orch_key(&b), crate::store::OrchRow { workspace: b.clone(), ..Default::default() });
        st.open_workspaces.push(b.clone());
    }
    write(&a, "user", "review", None, json!({}));
    write(&b, "user", "review", None, json!({}));
    assert_eq!(app.workspace(), a);
    let ph = pair(&app, &b, 10);
    let (r, _) = phone_decide(&app, &ph, &b, "approve", "", &board_etag(&app, &b));
    assert_eq!(code(&r), (200, "ok"));
    assert_eq!(stored(&app, &b).unwrap().verdict, "approved");
    assert!(stored(&app, &a).is_none());
}

/// Plan test 10: the board's stamp cache is warm, then poisoned with another hash under the
/// file's current stamp (bytes swapped with the stamp kept); the board shows it and the
/// phone signs that etag; the core hashes afresh: 409 stale_view, nothing recorded, the
/// nonce unused, even with the cache poisoned again after the core's own hashing. Guards:
/// `cached = false` in `decide_checked`, and the core's view built from those outputs (not
/// `pd::cells`).
#[tokio::test]
async fn a_poisoned_hash_cache_cant_approve_from_the_phone() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    let ph = pair(&app, &ws, 11);
    let honest = board_etag(&app, &ws);
    let c = crate::pipeline_preview::open_plain(Path::new(&ws), None, "out/a.txt", &[], &[]).unwrap();
    assert!(pd::cache_put(&c.key, &"0".repeat(64)), "the board load cached the hash");
    let poisoned = board_etag(&app, &ws);
    assert_ne!(poisoned, honest, "the board shows the poisoned hash");
    // `decide_checked`'s fresh hash puts the true one back in the cache: poison it again
    // while the phone is parked after it, so a view read from the cache would match.
    let gap = park(&ws);
    let (a, w2, key) = (app.clone(), ws.clone(), c.key.clone());
    let phone = spawn(move || {
        let (r, n) = phone_decide(&a, &ph, &w2, "approve", "", &poisoned);
        (code(&r), a.v1.guard.intent_nonce_used(&ph.id, &n))
    });
    gap.arrived();
    assert!(pd::cache_put(&key, &"0".repeat(64)));
    gap.release();
    assert_eq!(phone.join().unwrap(), ((409, "stale_view"), false));
    assert!(stored(&app, &ws).is_none());
}

/// Plan test 11: 300 stages locked and let go leave at most 256 entries plus the live
/// holders; a lock held across the prunes keeps its entry, so a second `stage_lock` of the
/// same stage on another thread waits for it. Guard: only entries nobody holds are pruned.
#[tokio::test]
async fn the_lock_map_prunes_only_locks_nobody_holds() {
    let (_root, app, ws, _orch) = setup();
    let keep = app.stage_lock(&ws, "p", "held");
    let held = keep.lock().unwrap();
    for i in 0..300 {
        drop(app.stage_lock(&ws, "p", &format!("s{i}")).lock().unwrap());
    }
    assert!(app.pipeline_locks.lock().unwrap().len() <= MAX_STAGE_LOCKS + 1);
    let (a, w2) = (app.clone(), ws.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    let second = thread::spawn(move || {
        let l = a.stage_lock(&w2, "p", "held");
        let _g = l.lock().unwrap();
        tx.send(()).unwrap();
    });
    assert!(rx.recv_timeout(Duration::from_millis(300)).is_err(), "a second lock for a held stage");
    drop(held);
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    second.join().unwrap();
}

/// Plan test 12: `pipeline_set_gate` lets go of the stage lock before the scan: the scan
/// finds the stage's lock free. Guard: the early release.
#[tokio::test]
async fn the_gate_setting_lets_go_of_the_stage_before_the_scan() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    SCAN_PROBE.lock().unwrap().push((ws.clone(), "p".into(), "a".into(), None));
    set_gate(&app, "a", json!("check")).unwrap();
    let seen = SCAN_PROBE.lock().unwrap().iter().find(|p| p.0 == ws).and_then(|p| p.3);
    assert_eq!(seen, Some(true), "the scan found the stage locked");
}

/// The window's Pick and Approve still work through the shared core (with the window's
/// proof, `source` "window").
#[tokio::test]
async fn the_window_still_decides_through_the_core() {
    let (_root, app, ws, _orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({"choices": [{"id": "c1", "label": "One"}]}));
    pick(&app, "c1", &fp(&app, &ws)).unwrap();
    assert_eq!(stored(&app, &ws).unwrap().source, "window");
}

/// Plan test 8: the re-enable rule. On with the version 0, or on in a pre-0.8.0 store file
/// with no `phone_decide_v` at all: not for pipeline stages (still on for the rest). The
/// window turning it on: yes; off: no. The grant grid says the same.
#[tokio::test]
async fn phone_decisions_must_be_turned_on_again_for_pipeline_stages() {
    let (root, app, ws, _orch) = setup();
    app.store.lock().unwrap().notes_mut(&ws).phone_decide = true;
    assert!(app.phone_decide_on(&ws) && !app.phone_decide_pipelines_on(&ws), "on from before 0.8.0");
    let grid = |app: &App| app.clients_json()["workspaces"].as_array().unwrap().iter().find(|w| w["id"] == orch_key(&ws)).unwrap()["phone_decide_pipelines"].clone();
    assert_eq!(grid(&app), json!(false));
    let w = By::window_for_test();
    app.set_phone_decide(&w, &ws, true).unwrap();
    assert!(app.phone_decide_pipelines_on(&ws));
    assert_eq!(grid(&app), json!(true));
    app.set_phone_decide(&w, &ws, false).unwrap();
    assert!(!app.phone_decide_pipelines_on(&ws) && app.store.lock().unwrap().notes(&ws).unwrap().phone_decide_v == 0);
    // A store written before 0.8.0: the switch on, no field.
    let data = root.join("old");
    std::fs::create_dir_all(&data).unwrap();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "projects": {ws.clone(): {"kind": "business", "paused": true, "phone_decide": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    let old = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    assert!(old.phone_decide_on(&ws) && !old.phone_decide_pipelines_on(&ws), "a pre-0.8.0 switch doesn't cover pipeline stages");
}
