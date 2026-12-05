use super::*;
use crate::store::{OrchRow, ThreadRow};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;

/// A business workspace (paused, so nothing runs) named after its scratch root, so its
/// notices are told apart from other tests' in the fake notifier's shared record, with a
/// thread `writer-1` in it and a thread `elsewhere` in another workspace.
fn setup() -> (crate::pipeline::tests::Tmp, Arc<App>, String) {
    let root = crate::pipeline::tests::tmp("pcast");
    let name = root.file_name().unwrap().to_string_lossy().to_string();
    let (data, ws) = (root.join("data"), root.join(&name));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(ws.join("out")).unwrap();
    std::fs::write(ws.join("out/a.txt"), "take 1").unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws],
        "projects": {ws.clone(): {"kind": "business", "paused": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    let app = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    let other = root.join("other").to_string_lossy().to_string();
    {
        let mut st = app.store.lock().unwrap();
        st.orchestrators.insert(crate::app::orch_key(&ws), OrchRow { workspace: ws.clone(), ..Default::default() });
        st.threads.push(ThreadRow { name: "writer-1".into(), workspace: ws.clone(), ..Default::default() });
        st.threads.push(ThreadRow { name: "elsewhere".into(), workspace: other, ..Default::default() });
    }
    (root, app, ws)
}

/// p.json with roles writer (thread `writer`), editor (thread `editor`) and voice (none),
/// stages draft (writer, user-gated) and edit (editor), and `n` items whose draft has `draft`.
fn write(ws: &str, writer: &str, editor: &str, n: usize, draft: &str, edit: &str) {
    let items: Vec<Value> = (0..n).map(|i| json!({"id": format!("i{i}"), "stages": {
        "draft": {"status": draft, "outputs": ["out/a.txt"]}, "edit": {"status": edit}}})).collect();
    let m = json!({"schema": "content-pipeline/1", "id": "p",
        "roles": [{"id": "writer", "label": "Writer", "thread": writer}, {"id": "editor", "label": "Editor", "thread": editor},
            {"id": "voice", "label": "Voice"}],
        "stages": [{"id": "draft", "role": "writer", "gate": "user"}, {"id": "edit", "role": "editor", "needs": ["draft"]}],
        "items": items});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.json"), m.to_string()).unwrap();
}

fn cast(app: &App, ws: &str) -> Vec<Value> {
    let p = crate::pipeline::load(Path::new(ws), "p").unwrap();
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    app.pipeline_extras(ws, "p", p.manifest.as_ref().unwrap())["cast"].as_array().cloned().unwrap_or_default()
}

fn role<'a>(c: &'a [Value], id: &str) -> &'a Value {
    c.iter().find(|r| r["id"] == id).unwrap_or_else(|| panic!("no role {id} in {c:?}"))
}

/// Ready-for-review notices for `ws`: held for a digest, or sent (to the fake notifier).
fn notices(app: &App, ws: &str) -> Vec<String> {
    let name = Path::new(ws).file_name().unwrap().to_string_lossy().to_string();
    let held = app.store.lock().unwrap().notes(ws).map(|n| n.held.clone()).unwrap_or_default();
    held.into_iter().filter(|h| h.event == "pipeline_review").map(|h| h.body)
        .chain(crate::notify::recorded().into_iter().filter(|(_, t, _)| t.starts_with(&format!("{name}: "))).map(|(_, _, b)| b))
        .collect()
}

#[test]
fn cast_names_each_role_its_thread_state_and_work() {
    let (_root, app, ws) = setup();
    write(&ws, "writer-1", "nobody", 2, "working", "todo");
    let c = cast(&app, &ws);
    assert_eq!(c.len(), 3);
    let w = role(&c, "writer");
    assert_eq!((w["label"].as_str(), w["thread"].as_str(), w["state"].as_str()), (Some("Writer"), Some("writer-1"), Some("idle")));
    assert_eq!((w["item"].as_str(), w["stage"].as_str()), (Some("i0"), Some("draft")), "the first item it works on");
    // A thread the app doesn't have, and a role with none: unknown, no thread.
    for id in ["editor", "voice"] {
        let r = role(&c, id);
        assert_eq!((r["thread"].clone(), r["state"].as_str()), (Value::Null, Some("unknown")), "{r}");
        assert_eq!(r["item"], Value::Null);
    }
    // Colours: stable per role id, in range, and the same on the next call.
    for r in &c {
        assert!(r["colour"].as_u64().is_some_and(|i| i < CAST_COLOURS), "{r}");
    }
    assert_eq!(cast(&app, &ws), c);
    // A queued turn makes the thread working.
    app.workers.lock().unwrap().insert("writer-1".into());
    assert_eq!(role(&cast(&app, &ws), "writer")["state"], "working");
}

/// The file names the thread, so it's never trusted across workspaces: a thread of another
/// workspace is neither named nor its state read, exactly like a redo's recipient.
#[test]
fn cast_never_resolves_a_thread_from_another_workspace() {
    let (_root, app, ws) = setup();
    app.workers.lock().unwrap().insert("elsewhere".into());
    write(&ws, "elsewhere", "writer-1", 1, "working", "working");
    let c = cast(&app, &ws);
    let w = role(&c, "writer");
    assert_eq!((w["thread"].clone(), w["state"].as_str()), (Value::Null, Some("unknown")), "{w}");
    assert!(!serde_json::to_string(&c).unwrap().contains("elsewhere"), "{c:?}");
    assert_eq!(role(&c, "editor")["thread"], "writer-1");
}

#[test]
fn one_notice_for_all_the_reviews_a_scan_raises_and_none_when_nothing_is_new() {
    let (_root, app, ws) = setup();
    write(&ws, "writer-1", "nobody", 3, "review", "todo");
    app.pipeline_scan(&ws);
    assert_eq!(notices(&app, &ws), vec!["3 items in p wait for your review".to_string()]);
    app.pipeline_scan(&ws);
    assert_eq!(notices(&app, &ws).len(), 1, "nothing new, no notice");
    // One more item waits: one notice for it alone.
    write(&ws, "writer-1", "nobody", 4, "review", "todo");
    app.pipeline_scan(&ws);
    assert_eq!(notices(&app, &ws).last().map(String::as_str), Some("1 item in p waits for your review"));
    assert_eq!(notices(&app, &ws).len(), 2);
}

#[test]
fn an_opted_out_event_sends_nothing() {
    let (_root, app, ws) = setup();
    {
        let mut st = app.store.lock().unwrap();
        let n = st.notes_mut(&ws);
        n.notify_set = true;
        n.notify_events = vec!["deadline".into()];
        // Digests off: anything let through would be sent now, to the fake notifier.
        n.digest_set = true;
        n.digest_times = vec![];
    }
    write(&ws, "writer-1", "nobody", 2, "review", "todo");
    app.pipeline_scan(&ws);
    assert_eq!(app.store.lock().unwrap().needs.iter().filter(|n| n.kind == "pipeline").count(), 2, "the entries are raised");
    assert!(notices(&app, &ws).is_empty(), "{:?}", notices(&app, &ws));
    // Opted in, the next review is sent at once (digests off).
    app.store.lock().unwrap().notes_mut(&ws).notify_events.push("pipeline_review".into());
    write(&ws, "writer-1", "nobody", 3, "review", "todo");
    app.pipeline_scan(&ws);
    assert_eq!(notices(&app, &ws), vec!["1 item in p waits for your review".to_string()]);
}

/// `/api/pipelines/{id}` (the shared token's read route) always carries `extras`, null like
/// `app` when the file has errors; the cast there is the window workspace's, as `app` is.
#[tokio::test]
async fn the_read_route_carries_extras_and_null_for_a_broken_file() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (_root, app, ws) = setup();
    write(&ws, "elsewhere", "writer-1", 1, "working", "todo");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    app.port.store(port, std::sync::atomic::Ordering::Relaxed);
    let r = crate::web::router(app.clone(), true);
    tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
    let get = || async move {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!("GET /api/pipelines/p HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Orch-Token: {}\r\nConnection: close\r\n\r\n", "t".repeat(40));
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        let body = out.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
        serde_json::from_str::<Value>(&body).unwrap_or_else(|e| panic!("{e}: {out}"))
    };
    let v = get().await;
    let c = v["extras"]["cast"].as_array().cloned().unwrap_or_default();
    assert_eq!(role(&c, "editor")["thread"], "writer-1");
    assert_eq!(role(&c, "writer")["thread"], Value::Null);
    assert!(!v["extras"].to_string().contains("elsewhere"), "{v}");
    let dir = Path::new(&ws).join(".orchestrator/pipelines");
    std::fs::write(dir.join("p.json"), json!({"schema": "content-pipeline/1", "id": "p", "stages": "x"}).to_string()).unwrap();
    let v = get().await;
    assert_eq!(v["app"], Value::Null, "{v}");
    assert!(v.as_object().unwrap().contains_key("extras"), "{v}");
    assert_eq!(v["extras"], Value::Null);
}

/// Role labels and thread names are agent-written: the cast UI builds with textContent only.
#[test]
fn the_cast_ui_never_uses_inner_html() {
    let js = include_str!("../../ui/pipe_cast.js");
    assert!(js.contains("PIPE_HOOKS.page.push") && js.contains("PIPE_HOOKS.cell.push"));
    for bad in [".innerHTML", ".outerHTML", ".insertAdjacentHTML", "document.write("] {
        assert!(!js.contains(bad), "{bad}");
    }
}
