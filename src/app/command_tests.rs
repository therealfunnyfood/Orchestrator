//! The Command chat's guards: its tools only for its key, no-approval messages only from it
//! (and logged on both sides), draft Send only from the window, and create_workspace's path rules.

use super::*;
use crate::config::Paths;
use std::time::Duration;

/// Two open workspaces under root/ws: dev, and biz (paused, so a delivered message waits in
/// its queue and no CLI turn starts), with a thread "worker-b" in biz. The app's data and
/// config are root/data and root/cfg. Returns (app, root, dev, biz).
fn app(name: &str) -> (Arc<App>, PathBuf, String, String) {
    let root = std::env::temp_dir().join(format!("orch-cmd-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mk = |n: &str| { let p = root.join(n); std::fs::create_dir_all(&p).unwrap(); p.to_string_lossy().to_string() };
    let (dev, biz, data, cfg) = (mk("ws/dev"), mk("ws/biz"), mk("data"), mk("cfg"));
    let state = json!({
        "workspace": dev, "open_workspaces": [dev, biz],
        "projects": {biz.clone(): {"kind": "business", "paused": true}},
        "threads": [{"name": "worker-b", "workspace": biz, "cwd": biz, "status": "idle"}],
    });
    std::fs::write(Path::new(&data).join("state.json"), state.to_string()).unwrap();
    let app = App::new(Paths { config_dir: cfg.into(), data_dir: data.into() }, "t".repeat(40));
    (app, root, dev, biz)
}

fn queued(app: &App, key: &str) -> Vec<String> {
    app.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| m.text.clone()).collect()).unwrap_or_default()
}

fn events(app: &App, key: &str, kind: &str) -> Vec<Value> {
    app.hub.history(key, 200).into_iter().filter(|e| e["kind"] == kind).collect()
}

async fn list(app: &Arc<App>, key: &str) -> Vec<String> {
    let r = crate::mcp::handle(app, key, &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"})).await.unwrap();
    r["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect()
}

async fn tool(app: &Arc<App>, key: &str, name: &str, args: Value) -> (bool, String) {
    let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
    let r = crate::mcp::handle(app, key, &msg).await.unwrap();
    (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
}

/// Only the Command session is offered or can run its tools; any other session (a
/// workspace's orchestrator, a thread) is refused before anything happens.
#[tokio::test]
async fn command_tools_are_only_for_the_command_session() {
    let (app, root, dev, biz) = app("expose");
    let ck = app.command_key();
    let cmd = list(&app, &ck).await;
    for t in COMMAND_TOOLS {
        assert!(cmd.contains(&t.to_string()), "Command lacks {t}: {cmd:?}");
    }
    let new_ws = root.join("ws2").join("fresh");
    for key in [orch_key(&dev), orch_key(&biz), "worker-b".to_string()] {
        let names = list(&app, &key).await;
        for t in COMMAND_TOOLS {
            assert!(!names.contains(&t.to_string()), "{key} is offered {t}");
        }
        let calls = [
            ("list_workspaces", json!({})),
            ("workspace_status", json!({"workspace": "biz"})),
            ("message_workspace", json!({"workspace": "biz", "message": "sneaky"})),
            ("create_workspace", json!({"path": new_ws.to_string_lossy()})),
            ("draft_workspace_prompt", json!({"workspace": "biz", "summary": "s", "prompt": "p"})),
        ];
        for (name, args) in calls {
            let (err, text) = tool(&app, &key, name, args).await;
            assert!(err && text.contains("only available to the Command chat"), "{key} {name}: {text}");
        }
    }
    assert!(queued(&app, &orch_key(&biz)).is_empty(), "a refused message was delivered");
    assert!(!new_ws.exists(), "a refused create_workspace made a folder");
    assert!(app.cmd_drafts.lock().unwrap().is_empty(), "a refused draft was stored");
    // Defence in depth: the functions check the caller themselves, not only the dispatcher.
    let refused = |r: Result<String, String>| r.is_err_and(|e| e.contains("not the Command chat"));
    assert!(refused(app.cmd_message(&orch_key(&dev), "biz", "", "x")));
    assert!(refused(app.cmd_draft(&orch_key(&dev), "biz", "p", "s")));
    assert!(refused(app.cmd_create_workspace("worker-b", &new_ws.to_string_lossy(), None)));
    assert!(refused(app.cmd_workspace_status(&orch_key(&dev), "biz")) && refused(app.cmd_list_workspaces("worker-b")));
    assert!(queued(&app, &orch_key(&biz)).is_empty() && !new_ws.exists() && app.cmd_drafts.lock().unwrap().is_empty());
}

/// message_workspace from the Command chat goes straight through, marked [from Command], and
/// is logged in the Command chat and the audit log. message_session from it still asks.
#[tokio::test]
async fn command_messages_skip_approval_and_are_logged_both_sides() {
    let (app, _root, _dev, biz) = app("msg");
    let ck = app.command_key();
    let (err, text) = tool(&app, &ck, "message_workspace", json!({"workspace": "biz", "message": "please rebase on main"})).await;
    assert!(!err, "{text}");
    let q = queued(&app, &orch_key(&biz));
    assert_eq!(q.len(), 1, "{q:?}");
    assert!(q[0].starts_with("[from Command] please rebase on main"), "{q:?}");
    assert!(app.queues.lock().unwrap()[&orch_key(&biz)][0].sender == "command");
    let logs = events(&app, &ck, "cmd_log");
    assert!(logs.len() == 1 && logs[0]["text"] == "please rebase on main" && logs[0]["to"] == "biz / orchestrator", "{logs:?}");
    assert!(app.store.lock().unwrap().audit.iter().any(|(_, w, l)| same_path(w, &biz) && l.contains("command -> orchestrator: please rebase")));
    assert!(app.xws_pending.lock().unwrap().is_empty(), "no approval asked");
    // To a thread.
    let (err, text) = tool(&app, &ck, "message_workspace", json!({"workspace": "biz", "session": "worker-b", "message": "status?"})).await;
    assert!(!err, "{text}");
    assert!(queued(&app, "worker-b").iter().any(|m| m.starts_with("[from Command] status?")));

    // message_session keeps its approval, for the Command chat too.
    let a = app.clone();
    let k = ck.clone();
    let h = tokio::spawn(async move {
        a.message_session_with(&k, &json!({"workspace": "biz", "message": "x", "why": "y"}), Duration::from_millis(400)).await
    });
    let r = h.await.unwrap();
    assert!(r.is_err(), "message_session went through without the user: {r:?}");
    assert_eq!(queued(&app, &orch_key(&biz)).len(), 1, "message_session delivered without approval");
}

/// A draft is shown, sends nothing by itself, delivers the user's edited text on Send (over
/// the window's IPC function), and is single-use. A closed target refuses and keeps it.
#[tokio::test]
async fn a_draft_is_sent_only_by_the_user_and_only_once() {
    let (app, _root, _dev, biz) = app("draft");
    let ck = app.command_key();
    let to = orch_key(&biz);
    let (err, text) = tool(&app, &ck, "draft_workspace_prompt", json!({"workspace": "biz", "summary": "start the shop", "prompt": "# Goal\nBuild it"})).await;
    assert!(!err, "{text}");
    assert!(queued(&app, &to).is_empty(), "a draft sent itself");
    let cards = events(&app, &ck, "cmd_draft");
    assert_eq!(cards.len(), 1);
    let id = cards[0]["id"].as_str().unwrap().to_string();
    assert_eq!(cards[0]["prompt"], "# Goal\nBuild it");

    assert!(app.cmd_draft_user("send", &json!({"id": "nope", "prompt": "x"})).is_err(), "unknown id");
    assert!(app.cmd_draft_user("approve", &json!({"id": id, "prompt": "x"})).is_err(), "unknown action");
    assert!(app.cmd_draft_user("send", &json!({"id": id, "prompt": "  "})).is_err(), "empty brief");
    app.cmd_draft_user("send", &json!({"id": id, "prompt": "# Goal\nBuild it, edited"})).unwrap();
    assert_eq!(queued(&app, &to), vec!["[from Command] # Goal\nBuild it, edited".to_string()]);
    let res = events(&app, &ck, "cmd_draft_result");
    assert!(res.len() == 1 && res[0]["outcome"] == "sent" && res[0]["edited"] == true, "{res:?}");
    assert!(app.cmd_draft_user("send", &json!({"id": id, "prompt": "again"})).is_err(), "a draft sent twice");
    assert!(app.cmd_draft_user("discard", &json!({"id": id})).is_err());
    assert_eq!(queued(&app, &to).len(), 1);

    // Discard consumes it and sends nothing.
    app.cmd_draft(&ck, "biz", "p2", "s2").unwrap();
    let id2 = events(&app, &ck, "cmd_draft")[1]["id"].as_str().unwrap().to_string();
    app.cmd_draft_user("discard", &json!({"id": id2})).unwrap();
    assert!(app.cmd_draft_user("send", &json!({"id": id2, "prompt": "p2"})).is_err());
    assert_eq!(queued(&app, &to).len(), 1);

    // The target closed meanwhile: refused, and the draft stays for a later Send.
    app.cmd_draft(&ck, "biz", "p3", "s3").unwrap();
    let id3 = events(&app, &ck, "cmd_draft")[2]["id"].as_str().unwrap().to_string();
    // (Closed from another window: its queued message keeps close_workspace from running here.)
    app.store.lock().unwrap().open_workspaces.retain(|w| !same_path(w, &biz));
    let e = app.cmd_draft_user("send", &json!({"id": id3, "prompt": "p3"})).unwrap_err();
    assert!(e.contains("isn't open"), "{e}");
    assert!(app.cmd_drafts.lock().unwrap().contains_key(&id3));
    assert_eq!(queued(&app, &to).len(), 1);
}

/// create_workspace refuses unsafe paths and creates or adopts a good one, opening it as a
/// tab without changing what the window shows.
#[tokio::test]
async fn create_workspace_checks_the_path() {
    let (app, root, dev, _biz) = app("create");
    let ck = app.command_key();
    let r = |p: &str| app.cmd_create_workspace(&ck, p, None);
    let data = app.paths.data_dir.to_string_lossy().to_string();
    let bad = [
        "".to_string(), "relative\\folder".into(), r"\\server\share\x".into(), r"\\?\C:\x".into(), r"\\.\C:\x".into(),
        "C:\\".into(), format!("{}\\ws\\..\\escape", root.display()), format!("{}\\.\\x", root.display()),
        format!("{data}\\command"), format!("{data}\\sub"), root.display().to_string(),
        format!("{}\\cfg\\x", root.display()), dev.clone(), format!("{dev}\\inner"), format!("{}\\ws", root.display()),
        format!("{}\\ws3\\a:b", root.display()),
    ];
    for p in &bad {
        assert!(r(p).is_err(), "accepted {p:?}");
    }
    // Each of these is refused by its own rule (other rules would catch some of them too).
    let other_drive = if root.to_string_lossy().to_uppercase().starts_with("Q:") { "R:\\" } else { "Q:\\" };
    assert!(r(other_drive).unwrap_err().contains("drive root"));
    assert!(r(&format!("{}\\ws3\\a:b", root.display())).unwrap_err().contains("':'"));
    assert!(r(r"\\server\share\x").unwrap_err().contains("UNC"));
    assert!(r(r"\\?\C:\x").unwrap_err().contains("UNC"));
    // Mixed slashes slip past the text check; the parsed prefix catches them.
    for p in [r"\/server\share\x", r"/\server\share\x"] {
        assert!(r(p).unwrap_err().contains("drive letter"), "{p}");
    }
    assert!(!root.join("ws").join("..").join("escape").exists());
    assert!(!Path::new(&format!("{dev}\\inner")).exists());
    // A junction anywhere on the way is refused.
    let real = root.join("real");
    std::fs::create_dir_all(&real).unwrap();
    let link = root.join("link");
    let made = junction(&link, &real);
    if made {
        let e = r(&format!("{}\\proj", link.display())).unwrap_err();
        assert!(e.contains("link or junction"), "{e}");
        assert!(!real.join("proj").exists());
    }
    // Bad names.
    for n in ["..", "a\\b", "a/b", "c:", "x?"] {
        assert!(app.cmd_create_workspace(&ck, &root.join("ws4").to_string_lossy(), Some(n)).is_err(), "name {n}");
    }
    // Good: created (with name), and adopted.
    let shown = app.workspace();
    let out = app.cmd_create_workspace(&ck, &root.join("ws5").to_string_lossy(), Some("shop")).unwrap();
    assert!(out.starts_with("created"), "{out}");
    assert!(root.join("ws5").join("shop").is_dir());
    std::fs::create_dir_all(root.join("ws6")).unwrap();
    let out = r(&root.join("ws6").to_string_lossy()).unwrap();
    assert!(out.starts_with("adopted"), "{out}");
    let open = app.store.lock().unwrap().open_workspaces.clone();
    assert!(open.iter().any(|w| w.ends_with("shop")) && open.iter().any(|w| w.ends_with("ws6")), "{open:?}");
    assert_eq!(app.workspace(), shown, "the window kept what it showed");
    assert!(r(&root.join("ws6").to_string_lossy()).is_err(), "already open");
    assert!(made, "couldn't make a junction to test with");
}

/// The Command chat's home is shown but never a tab, and its prompt carries its own
/// instructions and every lessons list; a workspace orchestrator's doesn't.
#[tokio::test]
async fn command_home_is_pinned_not_a_tab_and_its_prompt_has_the_lessons() {
    let (app, _root, dev, _biz) = app("home");
    {
        let mut st = app.store.lock().unwrap();
        st.lessons = "about-me-lesson".into();
        st.dev_lessons = "dev-lesson".into();
        st.business_lessons = "biz-lesson".into();
    }
    let c = app.command_dir();
    assert_eq!(app.set_workspace(&c, false).unwrap(), c);
    assert!(app.is_command_ws(&app.workspace()));
    let st = { let s = app.store.lock().unwrap(); (s.open_workspaces.clone(), s.recent_workspaces.clone()) };
    assert!(!st.0.iter().any(|w| same_path(w, &c)) && !st.1.iter().any(|w| same_path(w, &c)), "Command became a tab");
    assert_eq!(app.command_json()["current"], true);
    let (p, ..) = app.prompt_for_turn(&c, None, false);
    assert!(p.starts_with(COMMAND_PROMPT) && p.contains("about-me-lesson") && p.contains("dev-lesson") && p.contains("biz-lesson"));
    let (o, ..) = app.prompt_for_turn(&dev, None, false);
    assert!(!o.contains(COMMAND_PROMPT.trim()) && !o.contains("biz-lesson"));
    assert!(app.is_command(&app.command_key()) && !app.is_command(&orch_key(&dev)));
}

/// `mklink /J` (no window: a console child of the test process).
fn junction(link: &Path, target: &Path) -> bool {
    std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target)
        .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .status().is_ok_and(|s| s.success())
}
