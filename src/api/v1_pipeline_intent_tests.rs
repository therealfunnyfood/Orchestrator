//! Live-server tests of the 0.8.0 signed pipeline stage decisions
//! (docs/pipeline-wave5-plan.md, Slice 2b). A reference phone signs the protocol's bytes
//! (`vectors::pipeline_intent_bytes`, built without `intents`) with its real P-256 sign_key,
//! over the etag the board GET showed it. Real TCP; the workspaces are paused and the CLI
//! path points at nothing, so no turn runs; nothing shows on screen.

use super::clients::tests::sign;
use super::v1_pipeline_intents::hooks;
use super::v1_tests::{nonce, raw, serve_split, C, T};
use super::vectors::pipeline_intent_bytes;
use crate::pipeline_decide::{self as pd, Decision};
use p256::ecdsa::SigningKey;
use serde_json::{json, Value};
use std::path::Path;

fn j(b: &str) -> Value {
    serde_json::from_str(b).unwrap_or_else(|_| panic!("not JSON: {b}"))
}

/// Pipeline `p1`: stage `art` (user gate, one output), `alt` (user gate, two choices with
/// files) and `qa` (check gate, failed), all waiting for review on item `i1`, whose role's
/// thread is `writer-1` of the same workspace.
fn manifest(ws: &str, art_status: &str) {
    let m = json!({"schema": "content-pipeline/1", "id": "p1", "roles": [{"id": "writer", "label": "Writer", "thread": "writer-1"}],
        "stages": [{"id": "art", "role": "writer", "gate": "user"}, {"id": "alt", "role": "writer", "gate": "user"}, {"id": "qa", "role": "writer", "gate": "check"}],
        "items": [{"id": "i1", "stages": {
            "art": {"status": art_status, "outputs": ["out/a.txt"]},
            "alt": {"status": "review", "choices": [{"id": "c1", "label": "One", "path": "out/c1.txt"}, {"id": "c2", "label": "Two", "path": "out/c2.txt"}]},
            "qa": {"status": "review", "outputs": ["out/a.txt"], "check": {"result": "fail"}}}}]});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p1.json"), m.to_string()).unwrap();
}

fn seed(t: &T, ws: &str) {
    let out = Path::new(ws).join("out");
    std::fs::create_dir_all(&out).unwrap();
    for (f, text) in [("a.txt", "take 1"), ("c1.txt", "one"), ("c2.txt", "two")] {
        std::fs::write(out.join(f), text).unwrap();
    }
    manifest(ws, "review");
    t.app.store.lock().unwrap().threads.push(crate::store::ThreadRow { name: "writer-1".into(), workspace: ws.to_string(), ..Default::default() });
    t.app.pipeline_scan(ws);
}

/// The window turns phone decisions on (under 0.8.0, so pipeline stages are included).
fn switch_on(t: &T, ws: &str) {
    t.app.set_phone_decide(&super::By::Window(crate::test_seal()), ws, true).unwrap();
}

/// A served app laid out as installed, `p1` seeded in A, decisions on in A, and a phone
/// granted `scopes` in A only.
async fn setup(name: &str, scopes: &[&str]) -> (T, C) {
    let t = serve_split(name).await;
    let root = Path::new(&t.a.0).parent().unwrap().to_path_buf();
    t.app.settings.write().unwrap().cli_path = root.join("no-such-claude.exe").to_string_lossy().to_string();
    let a = t.a.0.clone();
    seed(&t, &a);
    switch_on(&t, &a);
    let c = t.pair(61, &[(&t.a.1, scopes)], true);
    (t, c)
}

const ALL: &[&str] = &["read", "decide", "chat"];

/// The board as the phone GETs it (request auth, `read`).
async fn board(t: &T, c: &C) -> Value {
    let (code, _, b) = t.req(c, "GET", &format!("/api/v1/workspaces/{}/pipelines/p1", t.a.1), "", "").await;
    assert_eq!(code, 200, "{b}");
    j(&b)
}

/// The etag of `i1`/`stage` the board shows the phone now.
async fn etag(t: &T, c: &C, stage: &str) -> String {
    let b = board(t, c).await;
    let item = b["items"].as_array().unwrap().iter().find(|i| i["id"] == "i1").unwrap();
    item["cells"][stage]["etag"].as_str().unwrap_or_else(|| panic!("no etag on {stage}: {item}")).to_string()
}

/// One signed request as the phone builds it: the kind, the path's stage, the body fields
/// (`note` always present here: absent signs as ""), the ts and nonce.
#[derive(Clone)]
struct Ask {
    kind: &'static str,
    ws: String,
    pid: String,
    item: String,
    stage: String,
    fields: Value,
    ts: i64,
    nonce: String,
}

impl Ask {
    fn decide(t: &T, stage: &str, verdict: &str, etag: &str, note: &str) -> Ask {
        Ask { kind: "pipeline_decide", ws: t.a.1.clone(), pid: "p1".into(), item: "i1".into(), stage: stage.into(), fields: json!({"verdict": verdict, "etag": etag, "note": note}), ts: crate::store::now() as i64, nonce: nonce() }
    }

    fn pick(t: &T, stage: &str, choice: &str, etag: &str) -> Ask {
        Ask { kind: "pipeline_pick", ws: t.a.1.clone(), pid: "p1".into(), item: "i1".into(), stage: stage.into(), fields: json!({"choice": choice, "etag": etag}), ts: crate::store::now() as i64, nonce: nonce() }
    }

    /// The reference bytes (vectors.rs) for this request from client `c`.
    fn bytes(&self, t: &T, c: &C) -> Vec<u8> {
        let mut f = self.fields.clone();
        for (k, v) in [("install_id", t.install.clone()), ("client", c.id.clone()), ("ws", self.ws.clone()), ("pid", self.pid.clone()), ("item", self.item.clone()), ("stage", self.stage.clone()), ("ts", self.ts.to_string()), ("nonce", self.nonce.clone())] {
            f[k] = json!(v);
        }
        pipeline_intent_bytes(self.kind, &f)
    }

    /// The JSON body: the fields, an empty note left out (absent).
    fn body(&self) -> String {
        let mut b = self.fields.clone();
        if b["note"] == "" {
            b.as_object_mut().unwrap().remove("note");
        }
        b.to_string()
    }
}

/// Send `a` signed with `key`, under header kind `hk`, to the route of stage `stage` in
/// workspace id `ws` (the pipeline and item `a`'s).
async fn send_raw(t: &T, c: &C, a: &Ask, key: &SigningKey, hk: &str, (ws, stage): (&str, &str)) -> (u16, Value) {
    let sig = sign(key, &a.bytes(t, c));
    let h = format!("Orch-Intent: v=1,kind={hk},client={},ts={},nonce={},sig={sig}\r\n", c.id, a.ts, a.nonce);
    let what = if a.kind == "pipeline_pick" { "pick" } else { "decision" };
    let target = format!("/api/v1/workspaces/{ws}/pipelines/{}/items/{}/stages/{stage}/{what}", a.pid, a.item);
    let (code, _, b) = raw(t.port, "POST", &target, &h, &a.body()).await;
    (code, if b.is_empty() { json!({}) } else { j(&b) })
}

/// Send `a` as the phone does: its sign_key, its kind, its own path.
async fn send(t: &T, c: &C, a: &Ask) -> (u16, Value) {
    send_raw(t, c, a, c.ssk.as_ref().expect("a phone"), a.kind, (&a.ws, &a.stage)).await
}

fn err(r: &(u16, Value)) -> (u16, &str) {
    (r.0, r.1["error"].as_str().unwrap_or(""))
}

fn stored(t: &T, stage: &str) -> Option<Decision> {
    stored_in(t, &t.a.0, stage)
}

fn stored_in(t: &T, ws: &str, stage: &str) -> Option<Decision> {
    t.app.store.lock().unwrap().pipeline_decisions.get(&pd::decision_key(ws, "p1", "i1", stage)).cloned()
}

fn fp_of(t: &T, c: &C) -> String {
    t.app.store.lock().unwrap().clients.iter().find(|x| x.id == c.id).unwrap().fingerprint.clone()
}

fn used(t: &T, c: &C, a: &Ask) -> bool {
    t.app.v1.guard.intent_nonce_used(&c.id, &a.nonce)
}

/// What the role's thread got: (sender, text), still queued or already taken into a turn
/// (a "you" message runs in a paused workspace: its worker moves it from the queue to the
/// transcript with no await between, so a test sees it in one or the other).
fn heard(t: &T) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = t.app.queued_senders("writer-1").into_iter().zip(t.app.agent_texts_for_test("writer-1")).collect();
    let s = |e: &Value, k: &str| e[k].as_str().unwrap_or("").to_string();
    v.extend(t.app.hub.history("writer-1", 1000).iter().filter(|e| e["kind"] == "user").map(|e| (s(e, "sender"), s(e, "text"))));
    v
}

/// Plan tests 1 and 4: `read` alone can't decide (`missing_scope`, before the signature);
/// `decide` without `chat` can Approve but not Redo (no note reaches the thread). Guards:
/// `Scope::Decide` in `c.ws`; `need_in(Chat)` on Redo.
#[tokio::test]
async fn decide_needs_decide_and_redo_needs_chat() {
    let (t, reader) = setup("pi-scope", &["read"]).await;
    let e = etag(&t, &reader, "art").await;
    let a = Ask::decide(&t, "art", "approve", &e, "");
    let r = send(&t, &reader, &a).await;
    assert_eq!(err(&r), (403, "missing_scope"), "{r:?}");
    assert!(!used(&t, &reader, &a) && stored(&t, "art").is_none());

    let no_chat = t.pair(62, &[(&t.a.1, &["read", "decide"])], true);
    let a = Ask::decide(&t, "art", "redo", &e, "make it warmer");
    let r = send(&t, &no_chat, &a).await;
    assert_eq!(err(&r), (403, "missing_scope"), "{r:?}");
    assert!(!used(&t, &no_chat, &a) && stored(&t, "art").is_none());
    assert!(heard(&t).is_empty(), "no note delivered: {:?}", heard(&t));
    let r = send(&t, &no_chat, &Ask::decide(&t, "art", "approve", &e, "")).await;
    assert_eq!(r.0, 200, "{r:?}");
    assert_eq!(stored(&t, "art").unwrap().verdict, "approved");
}

/// Plan tests 2 and 3: the switch off is `decisions_off`; on from before 0.8.0 is
/// `decisions_reenable`, until the window turns it on again. Nothing is used up. Guards:
/// `switch: true`; the `phone_decide_pipelines_on` call.
#[tokio::test]
async fn the_switch_must_be_on_and_turned_on_under_0_8_0() {
    let (t, c) = setup("pi-switch", ALL).await;
    let e = etag(&t, &c, "art").await;
    t.app.set_phone_decide(&super::By::Window(crate::test_seal()), &t.a.0, false).unwrap();
    let a = Ask::decide(&t, "art", "approve", &e, "");
    let r = send(&t, &c, &a).await;
    assert_eq!(err(&r), (403, "decisions_off"), "{r:?}");
    {
        let mut st = t.app.store.lock().unwrap();
        let n = st.notes_mut(&t.a.0);
        n.phone_decide = true;
        n.phone_decide_v = 0;
    }
    for a in [Ask::decide(&t, "art", "approve", &e, ""), Ask::pick(&t, "alt", "c1", &e)] {
        let r = send(&t, &c, &a).await;
        assert_eq!(err(&r), (403, "decisions_reenable"), "{} {r:?}", a.kind);
        assert!(!used(&t, &c, &a));
    }
    assert!(stored(&t, "art").is_none() && stored(&t, "alt").is_none());
    switch_on(&t, &t.a.0);
    let r = send(&t, &c, &Ask::decide(&t, "art", "approve", &e, "")).await;
    assert_eq!(r.0, 200, "re-enabled in the window: {r:?}");
}

/// Plan test 5: a signature by the read_key (request auth's key) on the intent route is
/// `bad_signature`. Guard: intents verify with the sign_key only.
#[tokio::test]
async fn the_read_key_cannot_sign_a_decision() {
    let (t, c) = setup("pi-readkey", ALL).await;
    let a = Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "");
    let r = send_raw(&t, &c, &a, &c.sk, a.kind, (&t.a.1, "art")).await;
    assert_eq!(err(&r), (401, "bad_signature"), "{r:?}");
    assert!(!used(&t, &c, &a) && stored(&t, "art").is_none());
}

/// Plan test 6: the header's kind must be the route's: `decide` (the queue's kind, signed
/// under its own label) is refused before the body is read. Guard: kind = route.
#[tokio::test]
async fn the_header_kind_must_be_the_routes() {
    let (t, c) = setup("pi-kind", ALL).await;
    let e = etag(&t, &c, "art").await;
    let a = Ask::decide(&t, "art", "approve", &e, "");
    let parts = super::intents::decide_parts("i1", "approve", "", &e, "");
    let msg = super::intents::intent_string("decide", &t.install, &c.id, Some(&t.a.1), &parts, &a.ts.to_string(), &a.nonce);
    let h = format!("Orch-Intent: v=1,kind=decide,client={},ts={},nonce={},sig={}\r\n", c.id, a.ts, a.nonce, sign(c.ssk.as_ref().unwrap(), &msg));
    let (code, _, b) = raw(t.port, "POST", &format!("/api/v1/workspaces/{}/pipelines/p1/items/i1/stages/art/decision", t.a.1), &h, &a.body()).await;
    let v = j(&b);
    assert_eq!((code, v["error"].as_str()), (401, Some("bad_signature")), "{v}");
    assert!(v.to_string().contains("this route takes a pipeline_decide intent"), "refused by the kind check: {v}");
    assert!(stored(&t, "art").is_none());
}

/// Plan test 7: a request signed per the vectors' bytes is accepted; the same signature
/// posted to another `{stage}` is exactly `bad_signature` (the ids come from the path).
/// Guard: the parts built from the path params (`pipeline_decide_parts`).
#[tokio::test]
async fn the_signature_covers_the_path_ids() {
    let (t, c) = setup("pi-parts", ALL).await;
    let a = Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "");
    let ssk = c.ssk.clone().unwrap();
    let r = send_raw(&t, &c, &a, &ssk, a.kind, (&t.a.1, "alt")).await;
    assert_eq!(err(&r), (401, "bad_signature"), "{r:?}");
    assert!(stored(&t, "alt").is_none() && !used(&t, &c, &a));
    let r = send(&t, &c, &a).await;
    assert_eq!(r.0, 200, "signed per the vectors: {r:?}");
    assert_eq!(r.1["state"], "approved");
    // A pick: the same bytes rule.
    let p = Ask::pick(&t, "alt", "c2", &etag(&t, &c, "alt").await);
    let r = send(&t, &c, &p).await;
    assert_eq!(r.0, 200, "{r:?}");
    assert_eq!(stored(&t, "alt").unwrap().pick, "c2");
}

/// Plan test 8: a retry with the same nonce and body gets the stored reply and decides
/// nothing again; the same nonce with another body is `replayed_nonce`. Guard:
/// `intent_consume` (single use, the stored reply).
#[tokio::test]
async fn a_replay_gets_the_stored_reply_once() {
    let (t, c) = setup("pi-replay", ALL).await;
    let a = Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "");
    let first = send(&t, &c, &a).await;
    assert_eq!(first.0, 200, "{first:?}");
    let at = stored(&t, "art").unwrap().at;
    std::thread::sleep(std::time::Duration::from_millis(5));
    let again = send(&t, &c, &a).await;
    assert_eq!(again, first, "the stored reply");
    assert_eq!(stored(&t, "art").unwrap().at, at, "recorded once");
    let mut other = a.clone();
    other.fields["note"] = json!("ship it");
    let r = send(&t, &c, &other).await;
    assert_eq!(err(&r), (409, "replayed_nonce"), "{r:?}");
    assert_eq!(stored(&t, "art").unwrap().at, at);
}

/// Plan test 9: one output byte changed after signing is `stale_view`, with no nonce used;
/// the byte restored, the very same signed request (same nonce, within 120 s) is accepted.
/// Guards: the etag compare; the nonce used only after it.
#[tokio::test]
async fn changed_bytes_are_stale_and_use_no_nonce() {
    let (t, c) = setup("pi-bytes", ALL).await;
    let a = Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "");
    let f = Path::new(&t.a.0).join("out/a.txt");
    std::fs::write(&f, "take 2").unwrap();
    let r = send(&t, &c, &a).await;
    assert_eq!(err(&r), (409, "stale_view"), "{r:?}");
    assert!(!used(&t, &c, &a) && stored(&t, "art").is_none());
    std::fs::write(&f, "take 1").unwrap();
    let r = send(&t, &c, &a).await;
    assert_eq!(r.0, 200, "the same signed request: {r:?}");
}

/// Plan test 10: the agent marks the stage `done` (same files) after the phone signed at
/// `review`: `stale_view` (status is in the etag). Marked `working`: `not_waiting`.
/// Guards: `status` in `cell_etag`; `ready`.
#[tokio::test]
async fn a_changed_status_is_stale_or_not_waiting() {
    let (t, c) = setup("pi-status", ALL).await;
    let a = Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "");
    manifest(&t.a.0, "done");
    let r = send(&t, &c, &a).await;
    assert_eq!(err(&r), (409, "stale_view"), "{r:?}");
    manifest(&t.a.0, "working");
    let r = send(&t, &c, &Ask::decide(&t, "art", "approve", a.fields["etag"].as_str().unwrap(), "")).await;
    assert_eq!(err(&r), (409, "not_waiting"), "{r:?}");
    assert!(stored(&t, "art").is_none());
}

/// A signed decision on `art` over the etag the board shows now, which must pass.
async fn decided(t: &T, c: &C, verdict: &str, note: &str) {
    let r = send(t, c, &Ask::decide(t, "art", verdict, &etag(t, c, "art").await, note)).await;
    assert_eq!(r.0, 200, "{verdict}: {r:?}");
}

/// Plan test 11: the stage is approved (t1) and the phone loads it; then a redo is asked
/// and it's approved again (t3, same files, same verdict): the phone's Redo signed on the
/// view at t1 is `stale_view`, and nothing reaches the thread from it. Guard: `at_ms` in
/// `cell_etag`. (The decisions in between are another signed intent's: api/ never calls
/// the window's own entry points, mcp.rs's static test; the window's interleaving with a
/// phone is pipeline_lock_tests.rs's.)
#[tokio::test]
async fn a_newer_decision_with_the_same_verdict_is_stale() {
    let (t, c) = setup("pi-at", ALL).await;
    decided(&t, &c, "approve", "").await;
    let seen = etag(&t, &c, "art").await;
    let t1 = stored(&t, "art").unwrap().at;
    std::thread::sleep(std::time::Duration::from_millis(5));
    decided(&t, &c, "redo", "another take").await;
    std::thread::sleep(std::time::Duration::from_millis(5));
    decided(&t, &c, "approve", "").await;
    let d = stored(&t, "art").unwrap();
    assert!(d.verdict == "approved" && pd::at_ms(d.at) != pd::at_ms(t1), "approved again at another ms");
    let before = heard(&t).len();
    let r = send(&t, &c, &Ask::decide(&t, "art", "redo", &seen, "phone redo")).await;
    assert_eq!(err(&r), (409, "stale_view"), "{r:?}");
    assert_eq!(heard(&t).len(), before, "nothing delivered");
    assert_eq!(stored(&t, "art").unwrap().at, d.at);
}

/// Plan test 12 (and window_only): a choice the stage doesn't list is 404; Approve on a
/// stage with choices is `has_choices`; a check stage is decided in the window only.
/// Guards: the `choices.any` check; the `!choices.is_empty()` check; the user-gate check.
#[tokio::test]
async fn picks_and_gates_are_checked() {
    let (t, c) = setup("pi-choices", ALL).await;
    let e = etag(&t, &c, "alt").await;
    let r = send(&t, &c, &Ask::pick(&t, "alt", "c3", &e)).await;
    assert_eq!(err(&r), (404, "not_found"), "{r:?}");
    let r = send(&t, &c, &Ask::decide(&t, "alt", "approve", &e, "")).await;
    assert_eq!(err(&r), (409, "has_choices"), "{r:?}");
    let a = Ask::decide(&t, "qa", "approve", &etag(&t, &c, "qa").await, "");
    let r = send(&t, &c, &a).await;
    assert_eq!(err(&r), (403, "window_only"), "{r:?}");
    assert!(!used(&t, &c, &a));
    assert!(stored(&t, "alt").is_none() && stored(&t, "qa").is_none());
}

/// Plan test 13: a Redo needs a note (empty or blank: 400, nonce unused); with one, the
/// role's thread gets it as the user's words naming the phone, a take is kept, and the
/// decision's source is the phone's `client:<fp>`. Guards: the note check; `by.via()`.
#[tokio::test]
async fn a_redo_is_the_users_note_from_the_phone() {
    let (t, c) = setup("pi-redo", ALL).await;
    let e = etag(&t, &c, "art").await;
    for note in ["", "   "] {
        let a = Ask::decide(&t, "art", "redo", &e, note);
        let r = send(&t, &c, &a).await;
        assert_eq!(err(&r), (400, "bad_request"), "{note:?}: {r:?}");
        assert!(!used(&t, &c, &a));
    }
    assert!(heard(&t).is_empty() && stored(&t, "art").is_none());
    let r = send(&t, &c, &Ask::decide(&t, "art", "redo", &e, "  Warmer, please ☕\nand a bigger mug ")).await;
    assert_eq!((r.0, r.1["state"].as_str()), (200, Some("redo")), "{r:?}");
    let want = ("you".to_string(), "Redo p1/i1/art (from client 61): Warmer, please ☕\nand a bigger mug".to_string());
    assert!(heard(&t).contains(&want), "{:?}", heard(&t));
    let d = stored(&t, "art").unwrap();
    assert_eq!((d.verdict.as_str(), d.source.clone()), ("redo", format!("client:{}", fp_of(&t, &c))));
    assert!(t.app.paths.data_dir.join("pipeline-takes").read_dir().unwrap().next().is_some(), "a take is kept");
}

/// Plan test 14: the stage's Needs-you entry can't be closed by the `need` intent: it stays
/// open until the stage is decided. Guard: the pipeline refusal in `need_user` (done).
#[tokio::test]
async fn the_review_entry_isnt_closed_by_a_need_intent() {
    let (t, c) = setup("pi-need", ALL).await;
    let n = t.app.store.lock().unwrap().needs.iter().find(|n| n.kind == "pipeline" && n.ref_id == pd::review_ref("p1", "i1", "art")).cloned().expect("the review entry");
    let eh = crate::phone::sha256_hex(&super::intents::entry_text(&n.title, &n.tldr, &n.why));
    let parts = super::intents::need_parts(&n.id, "pipeline", &eh, "done", "");
    let ts = crate::store::now() as i64;
    let nc = nonce();
    let msg = super::intents::intent_string("need", &t.install, &c.id, Some(&t.a.1), &parts, &ts.to_string(), &nc);
    let h = format!("Orch-Intent: v=1,kind=need,client={},ts={ts},nonce={nc},sig={}\r\n", c.id, sign(c.ssk.as_ref().unwrap(), &msg));
    let body = json!({"entry_kind": "pipeline", "entry_hash": eh}).to_string();
    let (code, _, b) = raw(t.port, "POST", &format!("/api/v1/workspaces/{}/needs/{}/done", t.a.1, n.id), &h, &body).await;
    assert_ne!(code, 200, "{b}");
    assert!(b.contains("pipeline board"), "refused as a pipeline entry: {b}");
    let now = t.app.store.lock().unwrap().needs.iter().find(|x| x.id == n.id).cloned().unwrap();
    assert_eq!(now.status, "open");
    let r = send(&t, &c, &Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "")).await;
    assert_eq!(r.0, 200, "{r:?}");
    let now = t.app.store.lock().unwrap().needs.iter().find(|x| x.id == n.id).cloned().unwrap();
    assert_eq!((now.status.as_str(), now.closed_by.as_str()), ("done", "user"));
}

/// An error body without its `request_id` (new on every reply): "the same bytes" otherwise.
fn sans_id(mut v: Value) -> Value {
    v.as_object_mut().unwrap().remove("request_id").expect("a request_id");
    v
}

/// Unknown pipeline, item, stage or choice: the same 404 bytes for each, no nonce used,
/// nothing recorded; and a bad signature is 401 whether the ids exist or not (checked
/// before anything is looked up). Guards: `one_404`; the signature before the lookup.
#[tokio::test]
async fn unknown_ids_share_one_404_and_use_no_nonce() {
    let (t, c) = setup("pi-404", ALL).await;
    let e = etag(&t, &c, "art").await;
    let mut asks = vec![];
    for (pid, item, stage) in [("nope", "i1", "art"), ("p1", "nope", "art"), ("p1", "i1", "nope")] {
        let mut a = Ask::decide(&t, stage, "approve", &e, "");
        (a.pid, a.item) = (pid.into(), item.into());
        asks.push(a);
    }
    asks.push(Ask::pick(&t, "alt", "nope", &etag(&t, &c, "alt").await));
    let mut bodies = vec![];
    for a in &asks {
        let r = send(&t, &c, a).await;
        assert_eq!(r.0, 404, "{}/{}/{}: {r:?}", a.pid, a.item, a.stage);
        assert!(!used(&t, &c, a), "{}/{}/{}: a nonce was used", a.pid, a.item, a.stage);
        bodies.push(sans_id(r.1));
    }
    assert!(bodies.iter().all(|b| *b == bodies[0]), "not the same 404: {bodies:?}");
    assert!(stored(&t, "art").is_none() && stored(&t, "alt").is_none());
    // The read_key's signature: 401, the same bytes, for known ids and for an unknown
    // pipeline, item and stage.
    let known = Ask::decide(&t, "art", "approve", &e, "");
    let mut sig = vec![];
    for a in [&known, &asks[0], &asks[1], &asks[2]] {
        let r = send_raw(&t, &c, a, &c.sk, a.kind, (&t.a.1, &a.stage)).await;
        assert_eq!(err(&r), (401, "bad_signature"), "{}/{}/{}: {r:?}", a.pid, a.item, a.stage);
        sig.push(sans_id(r.1));
    }
    assert!(sig.iter().all(|b| *b == sig[0]), "a bad signature tells nothing about the ids: {sig:?}");
    assert!(stored(&t, "art").is_none());
}

/// Every intent route (`Auth::Intent` or `Auth::Both`) has a row in the dispatch table,
/// so none falls through to its 404; the pipeline decisions' rows say `Blocking`.
#[test]
fn every_intent_route_has_a_dispatch_row() {
    use super::routes::{Auth, ROUTES};
    use super::v1_intents::{handler, Run};
    let intent: Vec<_> = ROUTES.iter().filter(|r| matches!(r.auth, Auth::Intent(_) | Auth::Both(_))).collect();
    assert!(intent.len() > 20, "only {} intent routes", intent.len());
    for r in intent {
        let row = handler(r).unwrap_or_else(|| panic!("{} {} has no dispatch row", r.method, r.path));
        assert_eq!(row.1 == Run::Blocking, r.path.contains("/pipelines/"), "{} {}", r.method, r.path);
    }
}

/// Plan test 15: a phone granted A only, signing for B (seeded the same, decisions on):
/// the bytes of an unknown workspace, B untouched, no nonce used. Guard: `client.sees`.
#[tokio::test]
async fn a_grant_on_a_never_decides_in_b() {
    let (t, c) = setup("pi-cross", ALL).await;
    let b = t.b.0.clone();
    seed(&t, &b);
    switch_on(&t, &b);
    let mut a = Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "");
    a.ws = t.b.1.clone();
    let r = send(&t, &c, &a).await;
    assert_eq!(err(&r), (404, "no_workspace"), "{r:?}");
    assert!(!used(&t, &c, &a) && stored_in(&t, &b, "art").is_none());
}

/// Plan test 16: request auth (the read_key's `Orch-Sig`), from a client holding every
/// scope, is refused on both routes and nothing is recorded. Guard: the rows are
/// `Auth::Intent`.
#[tokio::test]
async fn request_auth_never_decides() {
    let (t, c) = setup("pi-reqauth", &["status", "read", "stop", "act", "chat", "decide"]).await;
    let e = etag(&t, &c, "art").await;
    for (what, body) in [("decision", json!({"verdict": "approve", "etag": e})), ("pick", json!({"choice": "c1", "etag": e}))] {
        let stage = if what == "pick" { "alt" } else { "art" };
        let (code, _, b) = t.req(&c, "POST", &format!("/api/v1/workspaces/{}/pipelines/p1/items/i1/stages/{stage}/{what}", t.a.1), &body.to_string(), "").await;
        assert_eq!((code, j(&b)["error"].clone()), (401, json!("intent_required")), "{what}: {b}");
    }
    assert!(stored(&t, "art").is_none() && stored(&t, "alt").is_none());
}

/// Plan test 17: the decision (it hashes the stage's files) runs off the async workers.
/// The test's runtime has one thread, which also serves: the route must run on another.
/// Guard: the `spawn_blocking` branch in `handle`.
#[tokio::test]
async fn the_decision_runs_on_a_blocking_thread() {
    let (t, c) = setup("pi-blocking", ALL).await;
    let me = std::thread::current().id();
    let r = send(&t, &c, &Ask::pick(&t, "alt", "c1", &etag(&t, &c, "alt").await)).await;
    assert_eq!(r.0, 200, "{r:?}");
    let on = hooks::ran_on(&t.a.1).expect("the route ran");
    assert_ne!(on, me, "the pick ran on the async worker");
    let r = send(&t, &c, &Ask::decide(&t, "art", "approve", &etag(&t, &c, "art").await, "")).await;
    assert_eq!(r.0, 200, "{r:?}");
    assert_ne!(hooks::ran_on(&t.a.1).unwrap(), me, "the decision ran on the async worker");
}
