//! Brain v2 S3 (agent-facing): what each session sees of the Brain (D11), the lesson gate
//! (D9), the duplicate guard in brain_write (D17), the Command chat's tools (D16) and the
//! prompt and tool text that teaches brain_write (D9, D13, D14).

use super::*;
use crate::brain::{Brain, Kind, Note, Scope, Visibility};
use crate::config::Paths;
use crate::mcp::test_rpc::{list, tool};

struct Env {
    app: Arc<App>,
    ws: String,
    root: std::path::PathBuf,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A workspace of `kind` ("" development, "business") with the four lesson lists, paused so
/// messages to threads stay queued (nothing runs), and one idle thread `t1`.
fn env(name: &str, kind: &str) -> Env {
    let root = std::env::temp_dir().join(format!("orch-brainpol-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({
        "workspace": ws, "open_workspaces": [ws], "lessons_split": true, "lessons_scoped": true,
        "lessons": "- USERLESSON talks in shorthand", "dev_lessons": "- DEVLESSON zebra run the full test suite before review",
        "business_lessons": "- BIZLESSON zebra keep the ledger current every week",
        "projects": {ws.clone(): {"kind": kind, "paused": true, "lessons": "PROJLESSON x"}},
    });
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    app.brain_convert(Some(&ws));
    app.store.lock().unwrap().threads.push(ThreadRow { name: "t1".into(), workspace: ws.clone(), cwd: ws.clone(), ..Default::default() });
    Env { app, ws, root }
}

/// Runs a test's async part on its own runtime, so the SERIAL guard is never held across an await.
fn block<F: std::future::Future>(f: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(f)
}

fn central(e: &Env) -> Brain {
    Brain::open(&Scope::Central(e.root.clone())).unwrap()
}

async fn ok(e: &Env, key: &str, name: &str, args: Value) -> String {
    let (err, text) = tool(&e.app, key, name, args).await;
    assert!(!err, "{name}: {text}");
    text
}

async fn refused(e: &Env, key: &str, name: &str, args: Value) -> String {
    let (err, text) = tool(&e.app, key, name, args).await;
    assert!(err, "{name} should have been refused, got: {text}");
    text
}

fn lessons(b: &Brain) -> Vec<(String, Note)> {
    b.list().into_iter().filter(|(_, n)| crate::brain::is_lesson(n)).collect()
}

// ---------------------------------------------------------------- D9: the owed-lesson gate

#[test]
fn brain_write_lesson_clears_owed_gate() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("owed", "");
        let orch = orch_key(&e.ws);
        assert!(e.app.lesson_note(&orch, "no, that's wrong, I told you not to do that").is_some());
        ok(&e, &orch, "brain_write", json!({"title": "Ask before deleting", "body": "never delete a branch without asking",
            "tags": ["lesson", "lesson-user"], "scope": "central"})).await;
        assert!(!e.app.take_owed_lesson(&orch), "a lesson saved with brain_write clears the gate");
    });
}

#[test]
fn non_lesson_write_keeps_gate() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("owed-keep", "");
        let orch = orch_key(&e.ws);
        assert!(e.app.lesson_note(&orch, "no, that's wrong, I told you not to do that").is_some());
        ok(&e, &orch, "brain_write", json!({"title": "Build notes", "body": "cargo build takes a while", "tags": ["build"]})).await;
        assert!(e.app.take_owed_lesson(&orch), "a note that isn't a lesson leaves the gate up");
    });
}

/// The wait gate and both nudges name brain_write.
#[test]
fn nudges_and_wait_gate_name_brain_write() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("nudge", "");
        let orch = orch_key(&e.ws);
        let n = e.app.lesson_note(&orch, "no, that's wrong, I told you not to do that").unwrap();
        assert!(n.contains("brain_write") && !n.contains("save_lessons"), "{n}");
        e.app.store.lock().unwrap().since_lessons = 24;
        let n = e.app.lesson_note(&orch, "fine, carry on").unwrap();
        assert!(n.contains("brain_write") && !n.contains("save_lessons"), "{n}");
        e.app.owes_lesson.lock().unwrap().insert(orch.clone());
        let w = ok(&e, &orch, "wait_for_threads", json!({"names": [], "timeout_seconds": 1})).await;
        assert!(w.contains("brain_write") && !w.contains("save_lessons"), "{w}");
    });
}

// ---------------------------------------------------------------- D11: visibility

#[test]
fn business_worker_never_recalls_dev_lessons() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("biz", "business");
        // The dev lesson is shared (workers may read shared central notes), but not in business work.
        assert!(central(&e).list().iter().any(|(_, n)| n.body.contains("DEVLESSON") && n.visibility == Visibility::Shared));
        let r = e.app.brain_recall(&e.ws, "zebra run the full test suite before review");
        assert!(!r.contains("DEVLESSON") && !r.to_lowercase().contains("test suite"), "{r}");
        assert!(r.contains("ledger"), "the business lesson is recalled: {r}");
        for key in ["t1".to_string(), orch_key(&e.ws)] {
            let s = ok(&e, &key, "brain_search", json!({"query": "zebra", "scope": "central"})).await;
            assert!(!s.to_lowercase().contains("test suite") && s.to_lowercase().contains("ledger"), "{key}: {s}");
            let rel = central(&e).list().into_iter().find(|(_, n)| n.body.contains("DEVLESSON")).unwrap().0;
            let r = refused(&e, &key, "brain_read", json!({"path": rel, "scope": "central"})).await;
            assert!(!r.contains("DEVLESSON"), "{r}");
        }
    });
}

#[test]
fn dev_worker_never_recalls_business_lessons() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("dev", "");
        let r = e.app.brain_recall(&e.ws, "zebra keep the ledger current every week");
        assert!(!r.contains("BIZLESSON") && !r.contains("ledger"), "{r}");
        let s = ok(&e, "t1", "brain_search", json!({"query": "zebra", "scope": "central"})).await;
        assert!(s.to_lowercase().contains("test suite") && !s.contains("ledger"), "{s}");
    });
}

#[test]
fn lesson_scope_none_hides_central_lessons_in_search() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("scope-none", "");
        let orch = orch_key(&e.ws);
        ok(&e, &orch, "brain_write", json!({"title": "Zebra crossing", "body": "zebra plain central note", "scope": "central", "visibility": "shared"})).await;
        e.app.set_lesson_scope_in(&e.ws, "none").unwrap();
        for q in ["zebra", "shorthand"] {
            let s = ok(&e, &orch, "brain_search", json!({"query": q, "scope": "central"})).await;
            assert!(!s.contains("USERLESSON") && !s.contains("shorthand") && !s.contains("test suite") && !s.contains("ledger"), "{q}: {s}");
        }
        assert!(ok(&e, &orch, "brain_search", json!({"query": "zebra", "scope": "central"})).await.contains("Zebra crossing"), "other notes stay");
        assert!(!e.app.brain_recall(&e.ws, "zebra run the full test suite").contains("test suite"));
        // about_me: only the lessons about the user.
        e.app.set_lesson_scope_in(&e.ws, "about_me").unwrap();
        assert!(ok(&e, &orch, "brain_search", json!({"query": "shorthand", "scope": "central"})).await.contains("shorthand"));
        let s = ok(&e, &orch, "brain_search", json!({"query": "zebra", "scope": "central"})).await;
        assert!(!s.contains("test suite") && !s.contains("ledger"), "{s}");
    });
}

/// The Command chat oversees every workspace: it keeps seeing every lesson.
#[test]
fn command_chat_sees_every_central_lesson() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("cmd-sees", "business");
        let s = ok(&e, &e.app.command_key(), "brain_search", json!({"query": "zebra"})).await;
        assert!(s.contains("test suite") && s.contains("ledger"), "{s}");
    });
}

#[test]
fn send_new_task_gets_recall() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("send", "");
        let orch = orch_key(&e.ws);
        ok(&e, &orch, "send_to_thread", json!({"name": "t1", "message": "zebra: run the full test suite before review"})).await;
        let q = e.app.queues.lock().unwrap().get("t1").cloned().unwrap_or_default();
        let m = q.back().map(|m| m.text.clone()).unwrap_or_default();
        assert!(m.starts_with("zebra: run the full test suite") && m.contains("Possibly relevant notes (Brain") && m.contains("DEVLESSON"), "{m}");
    });
}

/// Pinned central rule notes marked shared reach every thread's rules, all of them in full
/// (D11; nothing cut past the size, only a heads-up: user rule 12-12).
#[test]
fn shared_central_rule_reaches_worker_rules() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("rules", "");
        let rule = |t: &str, body: String, vis: Visibility| Note { title: t.into(), kind: Kind::Rule, pinned: true, visibility: vis, body, source: "test".into(), ..Default::default() };
        central(&e).write(&rule("Shared house rule", "SHARED-RULE never push to main".into(), Visibility::Shared)).unwrap();
        central(&e).write(&rule("Private rule", "PRIVATE-RULE orchestrator only".into(), Visibility::Orchestrator)).unwrap();
        let p = e.app.worker_prompt(&e.ws);
        assert!(p.contains("SHARED-RULE never push to main") && !p.contains("PRIVATE-RULE"), "{p}");
        // Past the size: every rule still whole, and one heads-up.
        let big = "word ".repeat(1200);
        central(&e).write(&rule("Big shared rule", format!("BIG-RULE {big} END-OF-BIG"), Visibility::Shared)).unwrap();
        let p = e.app.worker_prompt(&e.ws);
        assert!(p.contains("SHARED-RULE") && p.contains("END-OF-BIG"), "nothing is cut");
        e.app.brain_over_check(&e.ws);
        e.app.brain_over_check(&e.ws);
        let n = e.app.store.lock().unwrap().needs.iter().filter(|n| n.title.to_lowercase().contains("shared rules")).count();
        assert_eq!(n, 1, "one heads-up per state");
    });
}

// ---------------------------------------------------------------- D16: the Command chat

#[test]
fn command_chat_has_no_save_project_notes() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("cmd", "");
        let ck = e.app.command_key();
        assert!(e.app.is_command(&ck));
        let names = list(&e.app, &ck).await;
        for t in ["save_project_notes", "save_tuning_notes"] {
            assert!(!names.contains(&t.to_string()), "{t} offered to the Command chat");
            assert!(refused(&e, &ck, t, json!({"brief": "x", "notes": "x"})).await.contains("Command chat"), "{t}");
            assert!(list(&e.app, &orch_key(&e.ws)).await.contains(&t.to_string()), "orchestrators keep {t}");
        }
        assert!(COMMAND_PROMPT.contains("brain_write"), "command.md has a Brain line");
    });
}

// ---------------------------------------------------------------- D17: the guard in brain_write

#[test]
fn brain_write_lesson_dedupe_exact() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("dd-exact", "");
        let orch = orch_key(&e.ws);
        let before = lessons(&central(&e)).len();
        let (rel, old) = lessons(&central(&e)).into_iter().find(|(_, n)| n.body.contains("USERLESSON")).unwrap();
        // Same title, different case and punctuation: the note is updated, not a second one made.
        let title = format!("  {}!! ", old.title.to_uppercase());
        let r = ok(&e, &orch, "brain_write", json!({"title": title, "body": "USERLESSON-V2 writes in shorthand, expects the gist", "tags": ["lesson-user"], "scope": "central"})).await;
        assert!(r.contains(&rel), "{r}");
        let after = lessons(&central(&e));
        assert_eq!(after.len(), before, "no new note");
        let n = &after.iter().find(|(r2, _)| *r2 == rel).unwrap().1;
        assert!(n.body.contains("USERLESSON-V2") && n.title == old.title && n.tags.contains(&"lesson-user".to_string()), "{n:?}");
        assert!(std::fs::read_dir(e.root.join("brain").join("archive")).unwrap().flatten()
            .any(|f| std::fs::read_to_string(f.path()).unwrap_or_default().contains("USERLESSON talks")), "old body archived");
    });
}

#[test]
fn brain_write_lesson_dedupe_near() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("dd-near", "");
        let orch = orch_key(&e.ws);
        let before = lessons(&central(&e)).len();
        let (rel, old) = lessons(&central(&e)).into_iter().find(|(_, n)| n.body.contains("DEVLESSON")).unwrap();
        let r = refused(&e, &orch, "brain_write", json!({"title": "Tests first", "body": "DEVLESSON zebra: run the full test suite before review",
            "tags": ["lesson", "lesson-dev"], "scope": "central", "visibility": "shared"})).await;
        assert!(r.contains(&format!("similar to \"{}\"", old.title)) && r.contains(&rel) && r.contains("supersedes"), "{r}");
        assert_eq!(lessons(&central(&e)).len(), before, "no new note");
        // Naming the note updates it in place.
        let r = ok(&e, &orch, "brain_write", json!({"title": "Tests first", "body": "DEVLESSON-V2 zebra: run the full test suite before every review",
            "tags": ["lesson-dev"], "scope": "central", "supersedes": rel})).await;
        assert!(r.contains(&rel), "{r}");
        let after = lessons(&central(&e));
        assert_eq!(after.len(), before);
        let n = &after.iter().find(|(r2, _)| *r2 == rel).unwrap().1;
        assert!(n.body.contains("DEVLESSON-V2") && n.visibility == Visibility::Shared, "visibility kept: {n:?}");
    });
}

#[test]
fn brain_write_lesson_dedupe_new() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("dd-new", "");
        let orch = orch_key(&e.ws);
        let before = lessons(&central(&e)).len();
        ok(&e, &orch, "brain_write", json!({"title": "Release notes", "body": "write release notes in plain words, newest first",
            "tags": ["lesson-user"], "scope": "central"})).await;
        assert_eq!(lessons(&central(&e)).len(), before + 1);
        // Not a lesson: no guard, even when the text is the same as a lesson's.
        ok(&e, &orch, "brain_write", json!({"title": "Suite note", "body": "DEVLESSON zebra run the full test suite before review", "scope": "central"})).await;
    });
}

/// A worker can't use the guard's update to overwrite a lesson it didn't write.
#[test]
fn worker_lesson_update_still_needs_its_own_note() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("dd-worker", "");
        let b = Brain::open(&Scope::Workspace(std::path::PathBuf::from(&e.ws))).unwrap();
        let (rel, old) = lessons(&b).into_iter().find(|(_, n)| n.body.contains("PROJLESSON")).unwrap();
        let r = refused(&e, "t1", "brain_write", json!({"title": "other", "body": "PROJLESSON y", "tags": ["lesson-project"], "supersedes": rel})).await;
        assert!(r.contains("can't replace"), "{r}");
        assert_eq!(b.read(&rel).unwrap().body, old.body);
    });
}

/// brain_write to the brief, rules or tuning note goes through `write_whole` (D3): the field
/// copy an older app reads stays equal to the note.
#[test]
fn brain_write_whole_title_keeps_field_copy() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("whole", "");
        let orch = orch_key(&e.ws);
        ok(&e, &orch, "brain_write", json!({"title": "Project rules", "type": "rule", "body": "RULES-V2 one rule"})).await;
        let field = e.app.store.lock().unwrap().notes(&e.ws).map(|n| n.rules.clone()).unwrap_or_default();
        assert_eq!(field, "RULES-V2 one rule");
        let b = Brain::open(&Scope::Workspace(std::path::PathBuf::from(&e.ws))).unwrap();
        let n = b.read("rules/project-rules.md").unwrap();
        assert!(n.pinned && n.source.starts_with("wrapper:") && n.body == "RULES-V2 one rule", "{n:?}");
    });
}

// ---------------------------------------------------------------- prompt and tool text

#[test]
fn orch_prompt_teaches_brain_write_for_lessons() {
    for p in [crate::config::with_models(ORCH_APPEND), business_append()] {
        let learning = &p[p.find("# Learning from the user").unwrap()..p.find("# Project memory").unwrap()];
        assert!(learning.contains("brain_write") && learning.contains("lesson-user") && learning.contains("lesson-project"), "{learning}");
        assert!(learning.contains("supersedes"), "{learning}");
        let memory = &p[p.find("# Project memory").unwrap()..];
        assert!(memory.contains("brain_write"), "{memory}");
    }
    assert!(BUSINESS_MODE.contains("lesson-project"));
    assert!(WORKER_APPEND.contains("brain_search") && WORKER_APPEND.contains("brain_write"));
    for h in [ORCH_HANDOFF_PROMPT, THREAD_HANDOFF_PROMPT] {
        assert!(h.starts_with("[handoff] First save each durable decision, rule or gotcha with brain_write"), "{h}");
    }
}

#[test]
fn tool_text_teaches_the_guard_and_marks_save_lessons_legacy() {
    let src = include_str!("../mcp.rs");
    let src = &src[..src.find("#[cfg(test)]").unwrap()];
    let desc = |name: &str| {
        let at = src.find(&format!("\"name\": \"{name}\"")).unwrap();
        src[at..at + src[at..].find("inputSchema").unwrap()].to_string()
    };
    assert!(desc("save_lessons").to_lowercase().contains("legacy: prefer brain_write, one note per lesson"));
    let w = desc("brain_write");
    assert!(w.contains("lesson") && w.contains("similar") && w.contains("supersedes"), "{w}");
}

/// An update the Brain refuses (too long here) leaves the old lesson in place, not archived.
#[test]
fn refused_lesson_update_keeps_the_old_note() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("dd-rollback", "");
        let orch = orch_key(&e.ws);
        let (rel, old) = lessons(&central(&e)).into_iter().find(|(_, n)| n.body.contains("USERLESSON")).unwrap();
        let long = "y".repeat(crate::brain::NOTE_MAX_CHARS + 1);
        refused(&e, &orch, "brain_write", json!({"title": old.title, "body": long, "tags": ["lesson-user"], "scope": "central"})).await;
        assert_eq!(central(&e).read(&rel).unwrap().body, old.body);
    });
}

// ---------------------------------------------------------------- S3 review fixes

/// User decision (12-12, "no ceiling, always all in full"): pinned rule notes past the
/// workspace budget still reach every thread in full; the budget only flags them.
#[test]
fn pinned_ws_rules_never_dropped_from_thread_rules() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("rules-all", "");
        let b = Brain::open(&Scope::Workspace(std::path::PathBuf::from(&e.ws))).unwrap();
        for i in 0..4 {
            let n = Note { title: format!("Big rule {i}"), kind: Kind::Rule, pinned: true, source: "test".into(),
                body: format!("RULEBODY{i} {} END{i}", "word ".repeat(1500)), ..Default::default() };
            b.write(&n).unwrap();
        }
        let r = e.app.brain_rules(&e.ws);
        for i in 0..4 {
            assert!(r.contains(&format!("RULEBODY{i} ")) && r.contains(&format!("END{i}")), "rule {i} dropped or cut");
        }
        assert!(!e.app.brain_build(&e.ws).over_ws.is_empty(), "still flagged for a tidy");
    });
}

/// The same for the orchestrator's pinned workspace and central notes.
#[test]
fn pinned_notes_never_dropped_from_orchestrator_prompt() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("pinned-all", "");
        let w = Brain::open(&Scope::Workspace(std::path::PathBuf::from(&e.ws))).unwrap();
        for i in 0..4 {
            let n = |scope: &str| Note { title: format!("Big {scope} {i}"), kind: Kind::Fact, pinned: true, source: "test".into(),
                body: format!("{scope}BODY{i} {} END{scope}{i}", "word ".repeat(1500)), ..Default::default() };
            w.write(&n("WS")).unwrap();
            central(&e).write(&n("CEN")).unwrap();
        }
        let b = e.app.brain_build(&e.ws);
        let t: String = b.sections.iter().map(|(h, t)| format!("{h}\n{t}\n")).collect();
        for i in 0..4 {
            for s in ["WS", "CEN"] {
                assert!(t.contains(&format!("{s}BODY{i} ")) && t.contains(&format!("END{s}{i}")), "{s} {i} dropped or cut");
            }
        }
        assert!(!b.over_ws.is_empty() && !b.over_central.is_empty(), "still flagged");
    });
}

/// The guard only compares with lessons the writer may see: a business lesson's title or path
/// never reaches a development orchestrator, and it can't overwrite it by its title.
#[test]
fn dedupe_ignores_lessons_the_writer_cannot_see() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("dd-vis", "");
        let orch = orch_key(&e.ws);
        let (rel, biz) = lessons(&central(&e)).into_iter().find(|(_, n)| n.body.contains("BIZLESSON")).unwrap();
        let r = refused(&e, &orch, "brain_write", json!({"title": biz.title, "body": "something else entirely about invoices",
            "tags": ["lesson-dev"], "scope": "central"})).await;
        assert!(!r.contains(&biz.title) && !r.contains(&rel) && !r.contains("BIZLESSON"), "names a hidden lesson: {r}");
        assert_eq!(central(&e).read(&rel).unwrap().body, biz.body, "not overwritten");
        // A close copy of the hidden lesson's text is not matched against it.
        let r = ok(&e, &orch, "brain_write", json!({"title": "Ledger habit", "body": "BIZLESSON zebra keep the ledger current every week",
            "tags": ["lesson-dev"], "scope": "central"})).await;
        assert!(!r.contains(&rel) && !r.contains("similar"), "{r}");
    });
}

/// A lesson tag on the brief, rules or tuning note doesn't count as the owed lesson.
#[test]
fn lesson_tag_on_whole_title_keeps_owed_gate() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("owed-whole", "");
        let orch = orch_key(&e.ws);
        assert!(e.app.lesson_note(&orch, "no, that's wrong, I told you not to do that").is_some());
        ok(&e, &orch, "brain_write", json!({"title": "Project rules", "type": "rule", "body": "R", "tags": ["lesson-project"]})).await;
        assert!(e.app.take_owed_lesson(&orch), "the gate stays up");
    });
}

/// A message into a running turn is a redirect, not a new task: no recall.
#[test]
fn injected_message_gets_no_recall() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("inject", "");
        let orch = orch_key(&e.ws);
        e.app.workers.lock().unwrap().insert("t1".into());
        ok(&e, &orch, "send_to_thread", json!({"name": "t1", "message": "zebra: run the full test suite before review"})).await;
        let q = e.app.queues.lock().unwrap().get("t1").cloned().unwrap_or_default();
        let m = q.back().map(|m| m.text.clone()).unwrap_or_default();
        assert_eq!(m, "zebra: run the full test suite before review");
    });
}

/// lesson_scope none hides every central lesson, whatever its lesson-* tag (fail closed).
#[test]
fn scope_none_hides_unknown_lesson_tags() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    block(async {
        let e = env("scope-ops", "");
        let orch = orch_key(&e.ws);
        ok(&e, &orch, "brain_write", json!({"title": "Ops habit", "body": "OPSLESSON quokka restart the box on sundays",
            "tags": ["lesson-ops"], "scope": "central", "visibility": "shared"})).await;
        assert!(ok(&e, &orch, "brain_search", json!({"query": "quokka", "scope": "central"})).await.contains("Ops habit"));
        e.app.set_lesson_scope_in(&e.ws, "none").unwrap();
        for key in [orch.clone(), "t1".to_string()] {
            assert!(!ok(&e, &key, "brain_search", json!({"query": "quokka", "scope": "central"})).await.contains("Ops habit"), "{key}");
        }
        assert!(!e.app.brain_recall(&e.ws, "quokka restart the box").contains("Ops habit"));
        // A plain dev- or business-tagged note (not a lesson) follows the same rule: shown by type,
        // hidden when the scope is about_me.
        e.app.set_lesson_scope_in(&e.ws, "type").unwrap();
        ok(&e, &orch, "brain_write", json!({"title": "Dev tip", "body": "OKAPI use the shared target dir", "tags": ["dev"], "scope": "central"})).await;
        assert!(ok(&e, &orch, "brain_search", json!({"query": "okapi", "scope": "central"})).await.contains("Dev tip"));
        e.app.set_lesson_scope_in(&e.ws, "about_me").unwrap();
        assert!(!ok(&e, &orch, "brain_search", json!({"query": "okapi", "scope": "central"})).await.contains("Dev tip"));
    });
}
