use super::*;
use crate::store::{OrchRow, ThreadRow};

/// A test app (its workspace paused, so nothing runs) with its orchestrator, a thread
/// `writer-1` in it and a thread `elsewhere` in another workspace.
fn setup() -> (Arc<App>, String, String) {
    let (app, ws, orch) = crate::app::v1_test_app();
    let other = Path::new(&ws).parent().unwrap().join("other").to_string_lossy().to_string();
    {
        let mut st = app.store.lock().unwrap();
        st.orchestrators.insert(orch.clone(), OrchRow { workspace: ws.clone(), ..Default::default() });
        st.threads.push(ThreadRow { name: "writer-1".into(), workspace: ws.clone(), ..Default::default() });
        st.threads.push(ThreadRow { name: "elsewhere".into(), workspace: other, ..Default::default() });
    }
    std::fs::create_dir_all(Path::new(&ws).join("out")).unwrap();
    std::fs::write(Path::new(&ws).join("out/a.txt"), "take 1").unwrap();
    (app, ws, orch)
}

/// Write the pipeline file directly (as an agent or a script could). `thread` is the role's.
fn write(ws: &str, gate: &str, status: &str, thread: Option<&str>, extra: Value) {
    let mut role = json!({"id": "writer", "label": "Writer"});
    if let Some(t) = thread {
        role["thread"] = json!(t);
    }
    let mut st = json!({"status": status, "outputs": ["out/a.txt"]});
    for (k, v) in extra.as_object().into_iter().flatten() {
        st[k] = v.clone();
    }
    let m = json!({"schema": "content-pipeline/1", "id": "p", "roles": [role],
        "stages": [{"id": "a", "role": "writer", "gate": gate}],
        "items": [{"id": "i", "stages": {"a": st}}]});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.json"), m.to_string()).unwrap();
}

fn board(app: &App, ws: &str) -> Value {
    let m = pipeline::load(Path::new(ws), "p").unwrap().manifest.unwrap();
    app.pipeline_board(ws, &m)
}

fn fp(app: &App, ws: &str) -> String {
    board(app, ws)["cells"]["i/a"]["fingerprint"].as_str().unwrap().to_string()
}

fn decide(app: &Arc<App>, verdict: &str, fp: &str, note: &str) -> Result<Value, String> {
    app.pipeline_decide(&crate::test_seal(), &json!({"pipeline": "p", "item": "i", "stage": "a", "verdict": verdict, "fingerprint": fp, "note": note}))
}

fn reviews(app: &App, ws: &str) -> Vec<Need> {
    app.store.lock().unwrap().needs.iter().filter(|n| n.kind == "pipeline" && same_path(&n.workspace, ws)).cloned().collect()
}

/// What a conversation got: (sender, text) from its queue and its inbox.
fn heard(app: &App, key: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = app.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| (m.sender.clone(), m.text.clone())).collect()).unwrap_or_default();
    v.extend(app.inbox.lock().unwrap().get(key).cloned().unwrap_or_default());
    v
}

/// One Needs-you entry per waiting stage, however often the app looks; approving closes it
/// and tells the orchestrator; changed outputs void the approval and raise a new one.
#[tokio::test]
async fn approve_closes_the_single_entry_and_tells_the_orchestrator() {
    let (app, ws, orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    app.pipeline_scan(&ws);
    app.pipeline_scan(&ws);
    let open: Vec<Need> = reviews(&app, &ws).into_iter().filter(|n| n.status == "open").collect();
    assert_eq!(open.len(), 1, "dedup: one entry per item/stage");
    assert_eq!(open[0].ref_id, "pipeline:p/i/a");
    assert!(app.need_dismiss_agent(&orch, &open[0].id, "not needed").is_err(), "agents can't dismiss a review");
    let f = fp(&app, &ws);
    assert_eq!(decide(&app, "approve", &f, "").unwrap()["state"], "approved");
    assert_eq!(board(&app, &ws)["cells"]["i/a"]["state"], "approved");
    let n = &reviews(&app, &ws)[0];
    assert_eq!((n.status.as_str(), n.closed_by.as_str()), ("done", "user"));
    assert!(heard(&app, &orch).iter().any(|(_, t)| t.contains("approved: p/i/a")), "{:?}", heard(&app, &orch));
    app.pipeline_scan(&ws);
    assert!(reviews(&app, &ws).iter().all(|n| n.status != "open"), "approved: nothing waits");
    // The outputs change after the approval: void, waiting again, a new entry.
    std::fs::write(Path::new(&ws).join("out/a.txt"), "take 2, different").unwrap();
    assert_eq!(board(&app, &ws)["cells"]["i/a"]["state"], "awaiting");
    app.pipeline_scan(&ws);
    assert_eq!(reviews(&app, &ws).iter().filter(|n| n.status == "open").count(), 1);
    // The stage goes back to work: the entry closes by itself.
    write(&ws, "user", "working", Some("writer-1"), json!({}));
    app.pipeline_scan(&ws);
    assert!(reviews(&app, &ws).iter().all(|n| n.status != "open"));
}

/// A decision on outputs that changed since the board showed them records nothing.
#[tokio::test]
async fn a_stale_approve_is_refused() {
    let (app, ws, orch) = setup();
    write(&ws, "user", "review", None, json!({}));
    let seen = fp(&app, &ws);
    std::fs::write(Path::new(&ws).join("out/a.txt"), "swapped after the user looked").unwrap();
    assert_eq!(decide(&app, "approve", &seen, ""), Err(STALE.to_string()));
    assert!(app.store.lock().unwrap().pipeline_decisions.is_empty());
    assert!(!heard(&app, &orch).iter().any(|(_, t)| t.contains("approved")));
    assert_eq!(board(&app, &ws)["cells"]["i/a"]["state"], "awaiting");
    assert!(decide(&app, "approve", "", "").is_err(), "no fingerprint, no decision");
}

/// The redo note reaches the role's thread as the user's own message; with no thread of this
/// workspace it goes to the orchestrator. A redo needs a note.
#[tokio::test]
async fn redo_note_goes_to_the_role_thread_as_the_user_else_the_orchestrator() {
    let (app, ws, orch) = setup();
    write(&ws, "user", "review", Some("writer-1"), json!({}));
    assert!(decide(&app, "redo", &fp(&app, &ws), "  ").is_err(), "a redo needs a note");
    assert!(decide(&app, "redo", &fp(&app, &ws), &"x".repeat(2001)).is_err(), "capped");
    decide(&app, "redo", &fp(&app, &ws), "tighter intro").unwrap();
    assert!(heard(&app, "writer-1").contains(&("you".to_string(), "Redo p/i/a: tighter intro".to_string())), "{:?}", heard(&app, "writer-1"));
    assert_eq!(board(&app, &ws)["cells"]["i/a"]["state"], "redo");
    assert_eq!(board(&app, &ws)["cells"]["i/a"]["note"], "tighter intro");
    // A thread of another workspace (the file names it) never gets it.
    write(&ws, "user", "review", Some("elsewhere"), json!({}));
    std::fs::write(Path::new(&ws).join("out/a.txt"), "take 3").unwrap();
    decide(&app, "redo", &fp(&app, &ws), "shorter").unwrap();
    assert!(heard(&app, "elsewhere").is_empty());
    assert!(heard(&app, &orch).contains(&("you".to_string(), "Redo p/i/a: shorter".to_string())), "{:?}", heard(&app, &orch));
}

/// The gate floor is the app's: a hand edit to "auto", a delete and recreate, and a renamed
/// stage keep the stage the user's. "approved" in the file counts for nothing.
#[tokio::test]
async fn the_floor_holds_across_edits_and_the_file_cannot_approve() {
    let (app, ws, _) = setup();
    write(&ws, "user", "review", None, json!({"approved": true, "verdict": "approved"}));
    assert_eq!(board(&app, &ws)["cells"]["i/a"]["state"], "awaiting", "a decision word in the file is ignored");
    write(&ws, "auto", "review", None, json!({}));
    assert_eq!(board(&app, &ws)["gates"]["a"]["gate"], "user");
    std::fs::remove_file(Path::new(&ws).join(".orchestrator/pipelines/p.json")).unwrap();
    app.pipeline_scan(&ws);
    write(&ws, "check", "review", None, json!({}));
    assert_eq!(board(&app, &ws)["gates"]["a"]["gate"], "user", "recreated: the floor is still the user's");
    assert!(decide(&app, "approve", &fp(&app, &ws), "").is_ok(), "and the user still decides it");
    // The floor is kept in the app's data, not the file.
    assert_eq!(app.store.lock().unwrap().pipeline_floors[&crate::pipeline_decide::floor_key(&ws, "p")]["a"].gate, "user");
}

/// No HTTP route decides, with or without the shared token; the board's read route shows the
/// app's state.
#[tokio::test]
async fn no_http_route_decides_even_with_the_shared_token() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (app, ws, _) = setup();
    write(&ws, "user", "review", None, json!({}));
    let f = fp(&app, &ws);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    app.port.store(port, std::sync::atomic::Ordering::Relaxed);
    let r = crate::web::router(app.clone(), true);
    tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
    let tok = "t".repeat(40);
    let req = |method: &'static str, target: String, body: String| {
        let tok = tok.clone();
        async move {
            let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            let req = format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Orch-Token: {tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            s.write_all(req.as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            (out.split_whitespace().nth(1).and_then(|c| c.parse::<u16>().ok()).unwrap_or(0), out)
        }
    };
    let (code, out) = req("GET", "/api/pipelines/p".into(), String::new()).await;
    assert_eq!(code, 200, "{out}");
    assert!(out.contains("\"awaiting\""), "the read route shows the app's state: {out}");
    let body = json!({"pipeline": "p", "item": "i", "stage": "a", "verdict": "approve", "fingerprint": f}).to_string();
    for target in ["/api/pipelines/p/decide", "/api/pipelines/p", "/api/pipelines/p/i/a/approve", "/api/pipeline_decide", "/api/ipc"] {
        let (code, out) = req("POST", target.into(), body.clone()).await;
        assert!(code == 404 || code == 405, "{target}: {code} {out}");
    }
    assert!(app.store.lock().unwrap().pipeline_decisions.is_empty(), "nothing over HTTP decided");
    assert_eq!(board(&app, &ws)["cells"]["i/a"]["state"], "awaiting");
}

/// The board decides only over the window's IPC (never `api(...)`, which carries the shared
/// token) and builds every cell with textContent, never innerHTML.
#[test]
fn the_board_decides_over_ipc_and_never_uses_inner_html() {
    let js = include_str!("../../ui/app.js").replace("\r\n", "\n");
    assert!(js.contains("ipcCall(\"pipeline_decide\", { pipeline: pid, item, stage, verdict, fingerprint, note })"));
    assert_eq!(js.matches("pipeline_decide").count(), 1, "one caller, the IPC one");
    let start = js.find("// ---------------------------------------------------------------- pipelines").unwrap();
    let end = start + js[start..].find("\nfunction pipePreview(").unwrap();
    let board = &js[start..end];
    assert!(board.contains("function pipeDecide(") && !board.contains(".innerHTML") && !board.contains("insertAdjacentHTML"), "pipeline board code must not use innerHTML");
}
