//! The batch review queue (`pipeline_queue.rs`): Slice 1's tests (docs/pipeline-wave3-plan.md).

use super::*;
use std::sync::Arc;

/// A test app (both workspaces paused, so nothing runs) with the window on workspace `a` and
/// a second open workspace `b`. The first value is the scratch root (deleted when dropped,
/// last): bind it first.
fn setup() -> (crate::pipeline::tests::Tmp, Arc<App>, String, String) {
    let root = crate::pipeline::tests::tmp("pqueue");
    let data = root.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let [a, b] = ["a", "b"].map(|n| {
        let ws = root.join(n);
        std::fs::create_dir_all(ws.join("out")).unwrap();
        std::fs::write(ws.join("out/a.txt"), format!("take of {n}")).unwrap();
        ws.to_string_lossy().to_string()
    });
    let state = json!({"workspace": a, "open_workspaces": [a, b],
        "projects": {a.clone(): {"kind": "business", "paused": true}, b.clone(): {"kind": "business", "paused": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    let app = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    app.store.lock().unwrap().orchestrators.insert(super::super::orch_key(&a), crate::store::OrchRow { workspace: a.clone(), ..Default::default() });
    (root, app, a, b)
}

/// Write `ws`/.orchestrator/pipelines/`id`.json: one stage `a` (gate `gate`), one entry per
/// item: `(item id, stage a's state)`.
fn put(ws: &str, id: &str, gate: &str, items: &[(&str, Value)]) {
    let items: Vec<Value> = items.iter().map(|(i, st)| json!({"id": i, "stages": {"a": st}})).collect();
    let m = json!({"schema": "content-pipeline/1", "id": id, "roles": [{"id": "writer", "label": "Writer"}],
        "stages": [{"id": "a", "role": "writer", "gate": gate}], "items": items});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(format!("{id}.json")), m.to_string()).unwrap();
}

fn review() -> Value {
    json!({"status": "review", "outputs": ["out/a.txt"]})
}

/// `(pipeline, item, stage)` of each queued entry, in order.
fn keys(q: &Value) -> Vec<(String, String, String)> {
    q["items"].as_array().unwrap().iter()
        .map(|v| (v["pipeline"].as_str().unwrap().into(), v["item"].as_str().unwrap().into(), v["stage"].as_str().unwrap().into()))
        .collect()
}

fn k(p: &str, i: &str, s: &str) -> (String, String, String) {
    (p.into(), i.into(), s.into())
}

/// Only the awaiting cells of the given workspace: two workspaces with the same pipeline id
/// (and the same item/stage, so the same review ref), each listing only its own, with its
/// own Needs-you entry's time; a stage not ready and one already approved aren't listed.
#[tokio::test]
async fn the_queue_lists_only_awaiting_cells_of_the_given_workspace() {
    let (_root, app, a, b) = setup();
    put(&a, "p", "user", &[("i", review()), ("w", json!({"status": "working"})), ("d", review())]);
    put(&b, "p", "user", &[("i", review()), ("only-b", review())]);
    app.pipeline_scan(&b);
    app.pipeline_scan(&a);
    // b's entries are older than a's: a's queue must still carry a's own time.
    {
        let mut st = app.store.lock().unwrap();
        for n in st.needs.iter_mut() {
            n.created_at = if same_path(&n.workspace, &b) { 1000.0 } else if n.pipeline["item"] == "i" { 3000.0 } else { 2000.0 };
        }
    }
    let fp_d = app.pipeline_queue(&a)["items"].as_array().unwrap().iter().find(|v| v["item"] == "d").unwrap()["fingerprint"].as_str().unwrap().to_string();
    app.pipeline_decide(&crate::test_seal(), &json!({"pipeline": "p", "item": "d", "stage": "a", "verdict": "approve", "fingerprint": fp_d})).unwrap();
    let qa = app.pipeline_queue(&a);
    assert_eq!(keys(&qa), vec![k("p", "i", "a")], "{qa}");
    let created = |ws: &str, item: &str| app.store.lock().unwrap().needs.iter()
        .find(|n| same_path(&n.workspace, ws) && n.pipeline["item"] == item).unwrap().created_at;
    assert_eq!(qa["items"][0]["waiting_since"], json!(created(&a, "i")));
    assert_ne!(qa["items"][0]["waiting_since"], json!(created(&b, "i")));
    assert_eq!(qa["items"][0]["outputs"], json!(["out/a.txt"]));
    assert!(qa["items"][0]["fingerprint"].as_str().is_some_and(|f| !f.is_empty()));
    let qb = app.pipeline_queue(&b);
    assert_eq!(keys(&qb), vec![k("p", "i", "a"), k("p", "only-b", "a")], "{qb}");
    assert_eq!(qb["items"][0]["waiting_since"], json!(1000.0));
    assert_ne!(qa["items"][0]["fingerprint"], qb["items"][0]["fingerprint"], "each workspace's own outputs");
}

/// Oldest first, across the workspace's pipelines; a stage not yet raised in Needs you
/// (no time) comes last.
#[tokio::test]
async fn the_queue_is_oldest_first() {
    let (_root, app, a, _b) = setup();
    put(&a, "p", "user", &[("i", review()), ("j", review())]);
    put(&a, "q", "user", &[("i", review())]);
    app.pipeline_scan(&a);
    {
        let mut st = app.store.lock().unwrap();
        for n in st.needs.iter_mut() {
            n.created_at = match (n.pipeline["pipeline"].as_str().unwrap_or(""), n.pipeline["item"].as_str().unwrap_or("")) {
                ("p", "i") => 30.0,
                ("p", "j") => 10.0,
                _ => 20.0,
            };
        }
    }
    put(&a, "q", "user", &[("i", review()), ("new", review())]);
    assert_eq!(keys(&app.pipeline_queue(&a)), vec![k("p", "j", "a"), k("q", "i", "a"), k("p", "i", "a"), k("q", "new", "a")]);
    assert!(app.pipeline_queue(&a)["items"][3]["waiting_since"].is_null());
}

/// P18: a stage the user set to `auto` isn't listed; set back to the user's, it is again.
#[tokio::test]
async fn a_stage_the_user_set_to_auto_is_not_listed() {
    let (_root, app, a, _b) = setup();
    put(&a, "p", "user", &[("i", review())]);
    assert_eq!(keys(&app.pipeline_queue(&a)), vec![k("p", "i", "a")]);
    app.pipeline_set_gate(&crate::test_seal(), &json!({"pipeline": "p", "stage": "a", "gate": "auto"})).unwrap();
    assert_eq!(keys(&app.pipeline_queue(&a)), vec![], "the user's auto wins over the file's user gate");
    app.pipeline_set_gate(&crate::test_seal(), &json!({"pipeline": "p", "stage": "a", "gate": null})).unwrap();
    assert_eq!(keys(&app.pipeline_queue(&a)), vec![k("p", "i", "a")]);
}

/// A pipeline file with errors is skipped (the clean one beside it is still listed).
#[tokio::test]
async fn a_manifest_with_errors_is_skipped() {
    let (_root, app, a, _b) = setup();
    put(&a, "p", "user", &[("i", review())]);
    put(&a, "q", "user", &[("i", review())]);
    let f = Path::new(&a).join(".orchestrator/pipelines/q.json");
    let mut m: Value = serde_json::from_str(&std::fs::read_to_string(&f).unwrap()).unwrap();
    m["stages"][0]["needs"] = json!(["no-such-stage"]);
    std::fs::write(&f, m.to_string()).unwrap();
    assert!(!crate::pipeline::load(Path::new(&a), "q").unwrap().errors.is_empty(), "the file must have errors");
    assert_eq!(keys(&app.pipeline_queue(&a)), vec![k("p", "i", "a")]);
    std::fs::write(&f, "{ not json").unwrap();
    assert_eq!(keys(&app.pipeline_queue(&a)), vec![k("p", "i", "a")]);
}

/// A choices stage carries its choice ids (with the agent's labels and paths, shown as
/// text only); an output with a problem carries it.
#[tokio::test]
async fn choices_and_problems_are_carried() {
    let (_root, app, a, _b) = setup();
    std::fs::write(Path::new(&a).join("out/c1.txt"), "one").unwrap();
    put(&a, "p", "user", &[
        ("c", json!({"status": "review", "outputs": ["out/a.txt"], "choices": [
            {"id": "x", "label": "LABEL-X", "path": "out/c1.txt"}, {"id": "y", "label": "LABEL-Y"}]})),
        ("gone", json!({"status": "review", "outputs": ["out/missing.txt"]}))]);
    let q = app.pipeline_queue(&a);
    let one = |item: &str| q["items"].as_array().unwrap().iter().find(|v| v["item"] == item).cloned().unwrap();
    let c = one("c");
    assert_eq!(c["choices"], json!([{"id": "x", "label": "LABEL-X", "path": "out/c1.txt"}, {"id": "y", "label": "LABEL-Y", "path": null}]));
    assert!(c["problem"].is_null());
    let g = one("gone");
    assert!(g["problem"].as_str().is_some_and(|p| !p.is_empty()), "{g}");
    assert_eq!(g["choices"], json!([]));
}

fn crlf(s: &str) -> String {
    s.replace("\r\n", "\n")
}

/// P17 decides only through the one send site per op: no `ipcCall(` at all in
/// pipe_review.js (a built op name can't slip in), and it calls `pipeSend` and `pipePick`.
#[test]
fn pipe_review_decides_only_through_pipe_send_and_pipe_pick() {
    let js = crlf(include_str!("../../ui/pipe_review.js"));
    assert!(!js.contains("ipcCall"), "pipe_review.js must not call ipcCall");
    assert!(!js.contains("sendIpc") && !js.contains("chrome.webview") && !js.contains("window.ipc"), "no other IPC path");
    assert!(js.contains("pipeSend(") && js.contains("pipePick("), "it approves/redoes and picks through pipeSend/pipePick");
}

/// pipe_review.js renders agent text with textContent only, never posts, and reads only the
/// queue (`/api/pipeline-queue`; previews go through `pipePreview`'s own URL).
#[test]
fn pipe_review_has_no_inner_html_no_post_and_reads_only_the_queue() {
    let js = crlf(include_str!("../../ui/pipe_review.js"));
    for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "document.write", "method:", "method :", "XMLHttpRequest", "sendBeacon"] {
        assert!(!js.contains(bad), "pipe_review.js must not use {bad}");
    }
    let apis: Vec<&str> = js.match_indices("/api/").map(|(i, _)| &js[i..]).collect();
    assert!(!apis.is_empty(), "it reads the queue");
    for a in apis {
        assert!(a.starts_with("/api/pipeline-queue\""), "pipe_review.js reads only /api/pipeline-queue: {}", &a[..a.len().min(40)]);
    }
    assert!(js.contains("pipePreview("), "outputs are shown through pipePreview");
}

/// P19: the redo chips are an app literal (they become the user's words), never read from
/// the manifest or the board: a frozen array of string literals, used as it is.
#[test]
fn redo_chips_are_an_app_literal() {
    let js = crlf(include_str!("../../ui/pipe_review.js"));
    let start = js.find("const PIPE_REDO_CHIPS = Object.freeze([").expect("PIPE_REDO_CHIPS is a frozen literal array");
    let body = &js[start + "const PIPE_REDO_CHIPS = Object.freeze([".len()..];
    let body = &body[..body.find("]);").expect("the literal ends with ]);")];
    // Only double-quoted string literals (no escapes), commas and white space.
    let mut rest = String::new();
    let mut n = 0;
    for (i, part) in body.split('"').enumerate() {
        if i % 2 == 1 {
            assert!(!part.contains('\\') && !part.contains('$') && !part.is_empty(), "a plain chip text: {part}");
            n += 1;
        } else {
            rest.push_str(part);
        }
    }
    assert_eq!(n, 8, "the eight built-in chips");
    assert!(rest.chars().all(|c| c == ',' || c.is_whitespace()), "PIPE_REDO_CHIPS holds string literals only: {rest:?}");
    assert_eq!(js.matches("PIPE_REDO_CHIPS").count(), 2, "declared once and read once (by the redo hook), never added to");
    assert!(js.contains("for (const chip of PIPE_REDO_CHIPS) {"), "the redo hook shows exactly the literal chips");
}

/// The queue route is GET only, takes nothing from the request (the window's workspace),
/// and is registered once.
#[test]
fn the_queue_route_is_get_only_and_the_window_workspace_only() {
    let web = crlf(include_str!("../web.rs"));
    assert_eq!(web.matches("\"/api/pipeline-queue\"").count(), 1, "registered once");
    let at = web.find(".route(\"/api/pipeline-queue\"").expect("the queue route");
    let rest = &web[at + 1..];
    let reg = &rest[..rest.find(".route(").unwrap_or(rest.len())];
    assert_eq!(reg.trim_end(), "route(\"/api/pipeline-queue\", get(pipeline_queue_list))", "GET only");
    assert!(web.contains("async fn pipeline_queue_list(State(app): State<Shared>) -> "), "no workspace from the request");
    let f = &web[web.find("async fn pipeline_queue_list(").unwrap()..];
    let f = &f[..f.find("\n}\n").unwrap()];
    assert!(f.contains("let ws = app.workspace();") && f.contains("app.pipeline_queue(&ws)"), "the window's workspace");
}

/// The body of `function name(` in `js`, up to its closing brace at the start of a line.
fn js_fn<'a>(js: &'a str, name: &str) -> &'a str {
    let at = js.find(&format!("function {name}(")).unwrap_or_else(|| panic!("function {name} not found"));
    let body = &js[at..];
    &body[..body.find("\n}\n").unwrap_or_else(|| panic!("end of {name} not found"))]
}

/// review-w3-s1 HIGH-1: one call in flight, and nothing is sent again for the entry just
/// decided. A call makes the entry not ready as it starts, and "busy" clears only after the
/// reloaded queue has drawn (so a quick A or 1-9 can't reach the old entry and fingerprint).
#[test]
fn a_decision_keeps_review_busy_until_the_queue_has_reloaded() {
    let js = crlf(include_str!("../../ui/pipe_review.js"));
    let send = js_fn(&js, "pipeReviewSend");
    let (busy, unready, call) = (send.find("PR.busy = true;"), send.find("PR.ready = false;"), send.find("call()"));
    assert!(busy.is_some() && unready.is_some() && call.is_some(), "{send}");
    assert!(busy < call && unready < call, "busy and not ready before the call starts:\n{send}");
    let fin = &send[send.find(".finally(").expect("busy clears in finally")..];
    let (reload, clear) = (fin.find("await pipeReviewLoad();"), fin.find("PR.busy = false;"));
    assert!(reload.is_some() && clear.is_some() && reload < clear, "busy clears only after the reload drew:\n{send}");
    assert_eq!(js.matches("PR.busy = false").count(), 1, "busy clears in one place only");
    assert!(js_fn(&js, "pipeReviewLoad").contains("pipeReviewRender("), "the reload draws before it returns");
    for f in ["pipeReviewApprove", "pipeReviewPick", "pipeReviewRedo"] {
        assert!(js_fn(&js, f).contains("PR.busy"), "{f} does nothing while a call is in flight");
    }
}

/// review-w3-s1 MED-2: Approve and pick are off until EVERY output and choice file of the
/// entry has loaded (you approve what you saw). Ready is set only when the last of them
/// loaded, or when there is none; a file counts only once shown (load, media metadata, text
/// fetched) and still in the layer; the buttons and the key handlers check it.
#[test]
fn approve_and_pick_wait_for_every_file_to_load() {
    let js = crlf(include_str!("../../ui/pipe_review.js"));
    let render = js_fn(&js, "pipeReviewRender");
    assert!(render.contains("const files = [...(it.outputs || []), ...choices.filter((c) => c.path).map((c) => c.path)];\n  let left = files.length;"),
        "every output and choice file is counted");
    assert!(render.contains("PR.ready = false;"), "each entry starts not ready");
    assert!(render.contains("if (--left === 0) { PR.ready = true; pipeReviewButtons(); }") && render.contains("if (!left) PR.ready = true;"),
        "ready only once the last file loaded, or with none");
    assert_eq!(js.matches("PR.ready = true").count(), 2, "ready is set nowhere else");
    assert_eq!(render.matches("pipeReviewWatch(pv, loaded);").count(), 2, "outputs and choice files are both watched");
    let watch = js_fn(&js, "pipeReviewWatch");
    assert_eq!(watch.matches("done(").count(), 1, "done is called from one place");
    // review-w3-s1 LOW-7: no other listener counts a file (an "error" one must never): the
    // definition plus the five loaded paths below.
    assert_eq!(watch.matches("shown").count(), 6, "shown is reached only from the loaded paths:\n{watch}");
    assert!(!watch.contains("error"), "a failed file never counts as loaded");
    assert!(watch.contains("const shown = () => { if (el.isConnected) done(); };"), "a file closed before it loaded never counts (LOW-5)");
    for ev in ["el.addEventListener(\"load\", shown, { once: true })", "el.addEventListener(\"loadedmetadata\", shown, { once: true })",
               "new MutationObserver((_, o) => { o.disconnect(); shown(); })"] {
        assert!(watch.contains(ev), "loaded means {ev}");
    }
    assert!(js_fn(&js, "pipeReviewButtons").contains("const can = PR.ready && !PR.busy;"), "the buttons wait for ready");
    assert!(js_fn(&js, "pipeReviewApprove").contains("!PR.ready"), "A waits for ready");
    assert!(js_fn(&js, "pipeReviewPick").contains("!PR.ready"), "1-9 waits for ready");
}

/// review-w3-s1 LOW-4: a stage with a problem can't be picked (as on the board): no pick
/// buttons, and 1-9 does nothing.
#[test]
fn a_stage_with_a_problem_has_no_picks() {
    let js = crlf(include_str!("../../ui/pipe_review.js"));
    assert!(js_fn(&js, "pipeReviewPick").contains("it.problem"), "1-9 does nothing on a stage with a problem");
    assert!(js_fn(&js, "pipeReviewRender").contains("if (!it.problem) {\n      const b = h(\"button\", \"btn sm pipe-review-pick\""), "no pick buttons on a stage with a problem");
}
