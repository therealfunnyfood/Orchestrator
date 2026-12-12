//! Review packets (reviews.rs, app/reviews_app.rs; docs/review-packet-protocol.md). The CLI
//! path points at a file that doesn't exist, so a spawned thread's turn starts but nothing
//! real runs. Junctions are made with `mklink /J` in a child with no window.

use crate::app::App;
use crate::mcp::test_rpc::{list, tool};
use crate::reviews::{self, check_log_path, is_reparse_free, parse_verdict};
use serde_json::{json, Value};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// A development workspace, running, with no real CLI.
fn app() -> (Arc<App>, String, String) {
    let (app, ws, orch) = crate::app::v1_test_app();
    app.set_workspace_kind("development").unwrap();
    let root = Path::new(&ws).parent().unwrap().to_path_buf();
    app.settings.write().unwrap().cli_path = root.join("no-such-claude.exe").to_string_lossy().to_string();
    app.store.lock().unwrap().notes_mut(&ws).paused = false;
    (app, ws, orch)
}

fn junction(link: &Path, target: &Path) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let (link, target) = (link.to_string_lossy().replace('/', "\\"), target.to_string_lossy().replace('/', "\\"));
    let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target)
        .creation_flags(CREATE_NO_WINDOW).output().unwrap();
    assert!(made.status.success(), "mklink /J: {}", String::from_utf8_lossy(&made.stderr));
}

/// An empty folder outside the workspace (a junction's target).
fn outside(ws: &str) -> PathBuf {
    let o = Path::new(ws).parent().unwrap().join(format!("outside-{}", rand::random::<u32>()));
    std::fs::create_dir_all(&o).unwrap();
    o
}

fn entries(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect()
}

async fn ok(app: &Arc<App>, key: &str, name: &str, args: Value) -> String {
    let (err, text) = tool(app, key, name, args).await;
    assert!(!err, "{name}: {text}");
    text
}

async fn open(app: &Arc<App>, orch: &str, extra: Value) -> String {
    let mut args = json!({"kind": "fresh", "range": "aaa..bbb", "worktree": "wt", "area": "slim", "hashes": ["bbb"], "log": "docs/review-log-slim.md"});
    for (k, v) in extra.as_object().unwrap() {
        args[k] = v.clone();
    }
    let text = ok(app, orch, "review_open", args).await;
    text.split_whitespace().nth(3).unwrap().to_string()
}

async fn spawn(app: &Arc<App>, orch: &str, name: &str, id: &str) -> (bool, String) {
    tool(app, orch, "spawn_thread", json!({"name": name, "task": "review it", "review": id})).await
}

fn packet(app: &App, id: &str) -> reviews::Packet {
    app.store.lock().unwrap().reviews.get(id).cloned().unwrap()
}

// ---- Pure functions ----

#[test]
fn log_path_is_exactly_a_review_log_in_docs() {
    for good in ["docs/review-log-slim.md", "docs/review-log-a-1.md"] {
        assert!(check_log_path(good).is_ok(), "{good}");
    }
    for bad in ["C:/x/docs/review-log-a.md", "C:docs/review-log-a.md", "/docs/review-log-a.md", "\\\\host\\s\\docs/review-log-a.md",
        "docs/../docs/review-log-a.md", "docs/review-log-../x.md", "docs/review-log-a/../../x.md", "docs\\review-log-a.md",
        "docs/review-log-A.md", "docs/review-log-.md", "docs/other.md", "docs/review-log-a.md.bak", "src/review-log-a.md"] {
        assert!(check_log_path(bad).is_err(), "{bad} must be refused");
    }
}

#[test]
fn verdict_first_line_is_one_of_three() {
    assert_eq!(parse_verdict("PASS\nnothing").unwrap().0, "PASS");
    assert_eq!(parse_verdict("PASS-WITH-NITS: two LOW\na.rs:1 LOW x").unwrap().0, "PASS-WITH-NITS");
    assert_eq!(parse_verdict("\n**FIX-REQUIRED**\nb.rs:2 HIGH y").unwrap().0, "FIX-REQUIRED");
    for bad in ["PASSED", "pass", "Looks good", "", "PASS-WITH", &"x".repeat(9000)] {
        assert!(parse_verdict(bad).is_err(), "{bad:.20}");
    }
}

#[test]
fn reparse_check_sees_a_junction_anywhere_in_the_path() {
    let (_app, ws, _) = app();
    let o = outside(&ws);
    std::fs::create_dir_all(Path::new(&ws).join("a")).unwrap();
    junction(&Path::new(&ws).join("a").join("j"), &o);
    assert!(is_reparse_free(Path::new(&ws), "a/new/x.md"), "missing parts are fine");
    assert!(!is_reparse_free(Path::new(&ws), "a/j/x.md"));
    assert!(!is_reparse_free(Path::new(&ws), "a/j"));
    assert!(!is_reparse_free(Path::new(&ws), "../x.md"));
}

// ---- The flow ----

/// The whole flow: open, spawn binds (role reviewer, brief points at CONTEXT.md), the bound
/// thread is offered review_verdict, the verdict lands in the store, verdict.md, the log and
/// [context].
#[tokio::test]
async fn open_spawn_verdict_lands_everywhere() {
    let (app, ws, orch) = app();
    let id = open(&app, &orch, json!({})).await;
    assert_eq!(id, "rv-1");
    let ctx = std::fs::read_to_string(Path::new(&ws).join(".orchestrator/reviews/rv-1/CONTEXT.md")).unwrap();
    assert!(ctx.contains("aaa..bbb") && ctx.contains("review_verdict") && ctx.contains("## Check"), "{ctx}");
    let (err, text) = spawn(&app, &orch, "rv-a", &id).await;
    assert!(!err, "{text}");
    let row = app.store.lock().unwrap().get("rv-a").cloned().unwrap();
    assert_eq!(row.role, "reviewer");
    let p = packet(&app, &id);
    assert!(p.bound_to("rv-a", row.created_at) && !p.closed);
    assert!(app.review_context(&ws).contains("rv-1 fresh aaa..bbb, thread rv-a: open, no verdict"), "{}", app.review_context(&ws));
    assert!(list(&app, "rv-a").await.contains(&"review_verdict".to_string()));
    let text = ok(&app, "rv-a", "review_verdict", json!({"id": id, "verdict": "FIX-REQUIRED\nsrc/x.rs:1 HIGH fix it"})).await;
    assert!(text.contains("recorded FIX-REQUIRED"), "{text}");
    let p = packet(&app, &id);
    assert!(p.closed && p.verdict == "FIX-REQUIRED");
    let v = std::fs::read_to_string(Path::new(&ws).join(".orchestrator/reviews/rv-1/verdict.md")).unwrap();
    assert!(v.contains("rv-1 verdict: FIX-REQUIRED") && v.contains("src/x.rs:1 HIGH fix it"), "{v}");
    let log = std::fs::read_to_string(Path::new(&ws).join("docs/review-log-slim.md")).unwrap();
    assert!(log.ends_with("rv-1 fresh: FIX-REQUIRED on bbb (slim, rv-a)\n"), "{log}");
    let c = app.turn_context(&ws);
    assert!(c.contains("rv-1 fresh aaa..bbb, thread rv-a: FIX-REQUIRED (1 more lines), logged in docs/review-log-slim.md"), "{c}");
}

/// The brief starts with the packet's CONTEXT.md; a plan packet gets plan-reviewer, whatever
/// role was asked for.
#[tokio::test]
async fn spawn_forces_the_role_and_points_at_the_packet() {
    let (app, _ws, orch) = app();
    let id = open(&app, &orch, json!({"kind": "plan", "range": "", "plan": "docs/p.md §C"})).await;
    let (err, text) = tool(&app, &orch, "spawn_thread", json!({"name": "pr", "task": "go", "review": id, "role": "builder"})).await;
    assert!(!err, "{text}");
    assert_eq!(app.store.lock().unwrap().get("pr").unwrap().role, "plan-reviewer");
    // The brief as the thread's transcript has it.
    let tr = app.paths.data_dir.join("transcripts").join("pr.jsonl");
    let mut seen = String::new();
    for _ in 0..250 {
        seen = std::fs::read_to_string(&tr).unwrap_or_default();
        if seen.contains("Read .orchestrator/reviews/rv-1/CONTEXT.md first") {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("the brief doesn't point at the packet: {seen}");
}

/// One reviewer per packet: a packet already bound, a closed one, an unknown one and another
/// workspace's are refused, and the refused spawn makes no thread.
#[tokio::test]
async fn spawn_refuses_bound_closed_and_unknown_packets() {
    let (app, _ws, orch) = app();
    let id = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "r1", &id).await.0);
    let (err, text) = spawn(&app, &orch, "r2", &id).await;
    assert!(err && text.contains("already bound"), "{text}");
    assert!(app.store.lock().unwrap().get("r2").is_none(), "no thread for a refused spawn");
    ok(&app, "r1", "review_verdict", json!({"id": id, "verdict": "PASS"})).await;
    let (err, text) = spawn(&app, &orch, "r3", &id).await;
    assert!(err && text.contains("closed"), "{text}");
    let (err, text) = spawn(&app, &orch, "r4", "rv-99").await;
    assert!(err && text.contains("no review packet rv-99"), "{text}");
    app.store.lock().unwrap().reviews.get_mut(&id).unwrap().workspace = "C:\\elsewhere".into();
    let (err, text) = spawn(&app, &orch, "r5", &id).await;
    assert!(err && text.contains("no review packet"), "{text}");
}

/// The handler's checks: another thread, a new thread reusing the bound name, a second
/// verdict and an unknown id are all refused.
#[tokio::test]
async fn verdict_refuses_other_threads_second_verdicts_and_unknown_ids() {
    let (app, ws, orch) = app();
    let a = open(&app, &orch, json!({})).await;
    let b = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "ra", &a).await.0);
    assert!(!spawn(&app, &orch, "rb", &b).await.0);
    // rb is bound (it may call the tool) but not to packet a.
    let (err, text) = tool(&app, "rb", "review_verdict", json!({"id": a, "verdict": "PASS"})).await;
    assert!(err && text.contains("isn't bound to this thread"), "{text}");
    // A plain reviewer with no packet isn't offered it and may not call it.
    app.create_thread_as(&ws, "plain", None, None, None, None, crate::roles::of("reviewer")).unwrap();
    assert!(!list(&app, "plain").await.contains(&"review_verdict".to_string()));
    let (err, text) = tool(&app, "plain", "review_verdict", json!({"id": a, "verdict": "PASS"})).await;
    assert!(err && text.contains("only available to a reviewer spawned with"), "{text}");
    let (err, text) = tool(&app, "ra", "review_verdict", json!({"id": "rv-77", "verdict": "PASS"})).await;
    assert!(err && text.contains("no review packet rv-77"), "{text}");
    let (err, text) = tool(&app, "ra", "review_verdict", json!({"id": a, "verdict": "LGTM"})).await;
    assert!(err && text.contains("first line"), "{text}");
    ok(&app, "ra", "review_verdict", json!({"id": a, "verdict": "PASS"})).await;
    // A closed packet's reviewer keeps its tool list, and is refused (single-turn).
    assert!(list(&app, "ra").await.contains(&"review_verdict".to_string()));
    let (err, text) = tool(&app, "ra", "review_verdict", json!({"id": a, "verdict": "FIX-REQUIRED"})).await;
    assert!(err && text.contains("already has a verdict (PASS)"), "{text}");
    assert_eq!(packet(&app, &a).verdict, "PASS");
    // A new thread that reuses the name "rb" isn't rb's binding (other created_at).
    app.store.lock().unwrap().threads.retain(|t| t.name != "rb");
    std::thread::sleep(std::time::Duration::from_millis(20));
    app.create_thread_as(&ws, "rb", None, None, None, None, crate::roles::of("reviewer")).unwrap();
    assert!(!list(&app, "rb").await.contains(&"review_verdict".to_string()));
    let (err, _) = tool(&app, "rb", "review_verdict", json!({"id": b, "verdict": "PASS"})).await;
    assert!(err);
    assert!(!packet(&app, &b).closed);
}

/// The orchestrator opens packets; a thread can't, and the orchestrator isn't offered the
/// verdict tool.
#[tokio::test]
async fn review_open_is_the_orchestrators() {
    let (app, ws, orch) = app();
    app.create_thread(&ws, "w1", None, None, None, None).unwrap();
    let (err, _) = tool(&app, "w1", "review_open", json!({"range": "a..b"})).await;
    assert!(err);
    assert!(!list(&app, &orch).await.contains(&"review_verdict".to_string()));
    let (err, text) = tool(&app, &orch, "review_open", json!({"range": "a..b", "log": "../x.md"})).await;
    assert!(err && text.contains("log must be"), "{text}");
    assert!(app.store.lock().unwrap().reviews.is_empty());
}

/// A shared workspace refuses both tools (and spawn_thread's review field).
#[tokio::test]
async fn shared_exposure_refuses_both_tools() {
    let (app, ws, orch) = app();
    let id = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "rs", &id).await.0);
    crate::exposure::test_share(&ws);
    let (err, text) = tool(&app, &orch, "review_open", json!({"range": "a..b"})).await;
    assert!(err && text.contains("shared workspace"), "{text}");
    let (err, text) = tool(&app, "rs", "review_verdict", json!({"id": id, "verdict": "PASS"})).await;
    assert!(err && text.contains("shared workspace"), "{text}");
    let (err, text) = spawn(&app, &orch, "rs2", &id).await;
    assert!(err && text.contains("doesn't take review"), "{text}");
    assert!(!list(&app, &orch).await.contains(&"review_open".to_string()));
    assert!(!list(&app, "rs").await.contains(&"review_verdict".to_string()));
}

/// A hand-written verdict.md (PASS, before the tool) is never read: the store stays open,
/// [context] says "open, no verdict", the reviewer's verdict succeeds and replaces the file.
#[tokio::test]
async fn hand_written_verdict_is_ignored_and_replaced() {
    let (app, ws, orch) = app();
    let id = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "rh", &id).await.0);
    let vf = Path::new(&ws).join(".orchestrator/reviews/rv-1/verdict.md");
    std::fs::write(&vf, "PASS\nwritten by hand").unwrap();
    assert!(!packet(&app, &id).closed);
    let c = app.turn_context(&ws);
    assert!(c.contains("rv-1 fresh aaa..bbb, thread rh: open, no verdict") && !c.contains(": PASS"), "{c}");
    ok(&app, "rh", "review_verdict", json!({"id": id, "verdict": "FIX-REQUIRED\na.rs:1 HIGH x"})).await;
    let v = std::fs::read_to_string(&vf).unwrap();
    assert!(v.contains("verdict: FIX-REQUIRED") && !v.contains("written by hand"), "{v}");
    assert!(app.turn_context(&ws).contains("thread rh: FIX-REQUIRED"));
}

/// A junction at the packet folder (made after review_open, before the verdict) is refused:
/// nothing is written outside. The store still has the verdict (it is the authority).
#[tokio::test]
async fn junction_at_the_packet_folder_is_refused() {
    let (app, ws, orch) = app();
    let id = open(&app, &orch, json!({"log": ""})).await;
    assert!(!spawn(&app, &orch, "rj", &id).await.0);
    let dir = Path::new(&ws).join(".orchestrator/reviews/rv-1");
    std::fs::remove_dir_all(&dir).unwrap();
    let o = outside(&ws);
    junction(&dir, &o);
    let text = ok(&app, "rj", "review_verdict", json!({"id": id, "verdict": "PASS"})).await;
    // Refused by the path check, before any open (the handle check is the second line).
    assert!(text.contains(".orchestrator/reviews/rv-1: a link or junction is in the path; nothing was written"), "{text}");
    assert!(entries(&o).is_empty(), "written outside: {:?}", entries(&o));
    assert_eq!(packet(&app, &id).verdict, "PASS");
}

/// A junction at docs/ is refused for the log: nothing is appended outside.
#[tokio::test]
async fn junction_at_docs_is_refused() {
    let (app, ws, orch) = app();
    let id = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "rd", &id).await.0);
    let o = outside(&ws);
    junction(&Path::new(&ws).join("docs"), &o);
    let text = ok(&app, "rd", "review_verdict", json!({"id": id, "verdict": "PASS"})).await;
    assert!(text.contains("docs: a link or junction") && text.contains("nothing was written"), "{text}");
    assert!(entries(&o).is_empty(), "written outside: {:?}", entries(&o));
}

/// The check-then-swap race: the folder becomes a junction after the path checks, before the
/// open (a test hook). The handle check refuses it and nothing stays outside.
#[test]
fn swap_between_check_and_open_is_refused() {
    let (_app, ws, _) = app();
    let w = PathBuf::from(&ws);
    let dir = w.join(".orchestrator/reviews/rv-9");
    std::fs::create_dir_all(&dir).unwrap();
    let o = outside(&ws);
    let (d2, o2) = (dir.clone(), o.clone());
    reviews::BEFORE_OPEN.with(|h| *h.borrow_mut() = Some(Box::new(move || {
        if !is_junction(&d2) {
            std::fs::remove_dir_all(&d2).unwrap();
            junction(&d2, &o2);
        }
    })));
    let r = reviews::safe_write(&w, ".orchestrator/reviews/rv-9/verdict.md", b"PASS");
    reviews::BEFORE_OPEN.with(|h| *h.borrow_mut() = None);
    let e = r.unwrap_err();
    assert!(e.contains("changed into a link or junction"), "{e}");
    assert!(entries(&o).is_empty(), "written outside: {:?}", entries(&o));
    // The log the same way: docs/ swapped after the checks.
    let docs = w.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let o3 = outside(&ws);
    let (d3, o4) = (docs.clone(), o3.clone());
    reviews::BEFORE_OPEN.with(|h| *h.borrow_mut() = Some(Box::new(move || {
        if !is_junction(&d3) {
            std::fs::remove_dir_all(&d3).unwrap();
            junction(&d3, &o4);
        }
    })));
    let r = reviews::safe_append(&w, "docs/review-log-x.md", "- line\n");
    reviews::BEFORE_OPEN.with(|h| *h.borrow_mut() = None);
    assert!(r.unwrap_err().contains("changed into a link or junction"));
    assert!(!o3.join("review-log-x.md").exists(), "no file left outside: {:?}", entries(&o3));
    assert!(entries(&o3).is_empty(), "no file left outside: {:?}", entries(&o3));
}

/// Two swaps: docs/ points outside (A) when the log is made, then at another outside folder (B)
/// holding a same-named file before the refused file is cleaned up. The cleanup goes through
/// the checked handle, so only the file this call made (in A) goes; B's file is untouched.
#[test]
fn second_swap_before_cleanup_spares_a_file_outside() {
    let (_app, ws, _) = app();
    let w = PathBuf::from(&ws);
    let docs = w.join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let (a, b) = (outside(&ws), outside(&ws));
    std::fs::write(b.join("review-log-x.md"), "keep").unwrap();
    let (d1, a2) = (docs.clone(), a.clone());
    reviews::BEFORE_OPEN.with(|h| *h.borrow_mut() = Some(Box::new(move || {
        std::fs::remove_dir_all(&d1).unwrap();
        junction(&d1, &a2);
    })));
    let (d2, b2) = (docs.clone(), b.clone());
    reviews::BEFORE_CLEANUP.with(|h| *h.borrow_mut() = Some(Box::new(move || {
        std::fs::remove_dir(&d2).unwrap();
        junction(&d2, &b2);
    })));
    let r = reviews::safe_append(&w, "docs/review-log-x.md", "- line\n");
    reviews::BEFORE_OPEN.with(|h| *h.borrow_mut() = None);
    reviews::BEFORE_CLEANUP.with(|h| *h.borrow_mut() = None);
    assert!(r.unwrap_err().contains("changed into a link or junction"));
    assert_eq!(std::fs::read_to_string(b.join("review-log-x.md")).ok().as_deref(), Some("keep"), "the file outside must survive");
    assert!(entries(&a).is_empty(), "the file this call made stays: {:?}", entries(&a));
}

/// A parent folder swapped for a junction between the check and the folder being made: no
/// empty folder stays outside, and the error says so.
#[test]
fn swap_before_mkdir_leaves_no_folder_outside() {
    let (_app, ws, _) = app();
    let w = PathBuf::from(&ws);
    let reviews_dir = w.join(".orchestrator/reviews");
    std::fs::create_dir_all(&reviews_dir).unwrap();
    let o = outside(&ws);
    let (d, o2) = (reviews_dir.clone(), o.clone());
    reviews::BEFORE_MKDIR.with(|h| *h.borrow_mut() = Some(Box::new(move || {
        if !is_junction(&d) {
            std::fs::remove_dir_all(&d).unwrap();
            junction(&d, &o2);
        }
    })));
    let r = reviews::safe_write(&w, ".orchestrator/reviews/rv-5/verdict.md", b"PASS");
    reviews::BEFORE_MKDIR.with(|h| *h.borrow_mut() = None);
    let e = r.unwrap_err();
    assert!(e.contains("changed into a link or junction"), "{e}");
    assert!(entries(&o).is_empty(), "left outside: {:?}", entries(&o));
}

/// The temp file is checked on its open handle before the rename: moved away after the write
/// (a test hook), it is refused and nothing is renamed into place.
#[test]
fn temp_file_moved_before_the_rename_is_refused() {
    let (_app, ws, _) = app();
    let w = PathBuf::from(&ws);
    let dir = w.join(".orchestrator/reviews/rv-8");
    std::fs::create_dir_all(&dir).unwrap();
    let o = outside(&ws);
    let (d, o2) = (dir.clone(), o.clone());
    reviews::BEFORE_RENAME.with(|h| *h.borrow_mut() = Some(Box::new(move |tmp: &Path| {
        std::fs::rename(tmp, o2.join("moved.tmp")).unwrap();
        let _ = &d;
    })));
    let r = reviews::safe_write(&w, ".orchestrator/reviews/rv-8/verdict.md", b"PASS");
    reviews::BEFORE_RENAME.with(|h| *h.borrow_mut() = None);
    let e = r.unwrap_err();
    assert!(e.contains("nothing was renamed into place"), "{e}");
    assert!(!dir.join("verdict.md").exists());
    assert!(entries(&o).is_empty(), "the moved temp file is removed through the handle: {:?}", entries(&o));
}

/// A refused log append is said so in [context], not "logged in".
#[tokio::test]
async fn context_says_when_the_log_was_not_written() {
    let (app, ws, orch) = app();
    let id = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "rn", &id).await.0);
    let o = outside(&ws);
    junction(&Path::new(&ws).join("docs"), &o);
    ok(&app, "rn", "review_verdict", json!({"id": id, "verdict": "PASS"})).await;
    let c = app.turn_context(&ws);
    assert!(c.contains("NOT logged in docs/review-log-slim.md (docs: a link or junction") && !c.contains(", logged in"), "{c}");
    assert!(packet(&app, &id).log_failed.contains("nothing was written"));
}

/// Only the newest 100 closed packets are kept; open ones always stay.
#[tokio::test]
async fn closed_packets_are_pruned_to_a_hundred() {
    let (app, _ws, orch) = app();
    {
        let mut st = app.store.lock().unwrap();
        for i in 0..105u32 {
            let p = reviews::Packet { id: format!("rv-c{i}"), workspace: _ws.clone(), closed: true, closed_at: 1000.0 + f64::from(i), ..Default::default() };
            st.reviews.insert(p.id.clone(), p);
        }
        let old_open = reviews::Packet { id: "rv-open".into(), workspace: _ws.clone(), opened_at: 1.0, ..Default::default() };
        st.reviews.insert(old_open.id.clone(), old_open);
    }
    let id = open(&app, &orch, json!({})).await;
    let st = app.store.lock().unwrap();
    let closed: Vec<_> = st.reviews.values().filter(|p| p.closed).collect();
    assert_eq!(closed.len(), reviews::KEEP_CLOSED);
    for i in 0..5 {
        assert!(!st.reviews.contains_key(&format!("rv-c{i}")), "oldest rv-c{i} must go");
    }
    assert!(st.reviews.contains_key("rv-c5") && st.reviews.contains_key("rv-c104"));
    assert!(st.reviews.contains_key("rv-open") && st.reviews.contains_key(&id), "open packets stay");
}

/// A restart: open packets (bound and unbound) come back from the saved store, still open,
/// the binding intact, and the id counter goes on.
#[tokio::test]
async fn open_packets_survive_a_restart() {
    let (app, ws, orch) = app();
    let a = open(&app, &orch, json!({})).await;
    let b = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "rr", &a).await.0);
    let row = app.store.lock().unwrap().get("rr").cloned().unwrap();
    let st = crate::store::Store::load(app.paths.data_dir.join("state.json"));
    let (pa, pb) = (st.reviews.get(&a).unwrap(), st.reviews.get(&b).unwrap());
    assert!(!pa.closed && pa.bound_to("rr", row.created_at), "{pa:?}");
    assert!(!pb.closed && !pb.bound() && crate::store::same_path(&pb.workspace, &ws), "{pb:?}");
    assert_eq!(st.review_seq, 2);
}

fn is_junction(p: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    std::fs::symlink_metadata(p).is_ok_and(|m| m.file_attributes() & 0x400 != 0)
}

/// The log is appended to: every earlier byte stays, and a missing last newline is added.
#[tokio::test]
async fn log_keeps_every_earlier_byte() {
    let (app, ws, orch) = app();
    let docs = Path::new(&ws).join("docs");
    std::fs::create_dir_all(&docs).unwrap();
    let before = "# Review log\n\nold line with no newline";
    std::fs::write(docs.join("review-log-slim.md"), before).unwrap();
    let id = open(&app, &orch, json!({})).await;
    assert!(!spawn(&app, &orch, "rl", &id).await.0);
    ok(&app, "rl", "review_verdict", json!({"id": id, "verdict": "PASS-WITH-NITS\na.rs:2 LOW nit"})).await;
    let log = std::fs::read_to_string(docs.join("review-log-slim.md")).unwrap();
    assert!(log.starts_with(&format!("{before}\n- ")), "{log}");
    assert!(log.ends_with("rv-1 fresh: PASS-WITH-NITS on bbb (slim, rl)\n"), "{log}");
}

/// send_to_thread to a reviewer whose packet is closed gets the "open a new packet" tip.
#[tokio::test]
async fn send_to_a_closed_packet_reviewer_tips_a_new_packet() {
    let (app, _ws, orch) = app();
    let id = open(&app, &orch, json!({"log": ""})).await;
    assert!(!spawn(&app, &orch, "rt", &id).await.0);
    let (_, text) = tool(&app, &orch, "send_to_thread", json!({"name": "rt", "message": "hi"})).await;
    assert!(!text.contains("open a new packet"), "{text}");
    ok(&app, "rt", "review_verdict", json!({"id": id, "verdict": "PASS"})).await;
    let (_, text) = tool(&app, &orch, "send_to_thread", json!({"name": "rt", "message": "again", "when": "after"})).await;
    assert!(text.contains("open a new packet with review_open"), "{text}");
}

/// Both tools are never batched.
#[test]
fn review_tools_are_never_batched() {
    assert!(crate::mcp_tools::never_batch("review_open") && crate::mcp_tools::never_batch("review_verdict"));
}
