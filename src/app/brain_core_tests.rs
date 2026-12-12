//! Brain v2 (S1): conversion of the old fields into notes, the downgrade copy, prompt rendering
//! (every lesson in full), the one budget, and injection through the 0.8.3 prompt-stability path.

use super::*;
use crate::brain::{Brain, Kind, Note, Scope, Visibility};
use crate::config::Paths;
use super::brain_convert::{hash, is_converted, row};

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

fn env(name: &str, extra: Value) -> Env {
    env_pre(name, extra, |_| {})
}

/// `env`, with `pre(root)` run before the app starts (to seed what an older app left behind).
fn env_pre(name: &str, extra: Value, pre: impl Fn(&std::path::Path)) -> Env {
    let root = std::env::temp_dir().join(format!("orch-brainc2-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let mut state = json!({
        "workspace": ws, "open_workspaces": [ws], "lessons_split": true, "lessons_scoped": true,
        "lessons": "- LESSON-ONE about me\n- LESSON-TWO shorthand", "dev_lessons": "DEV-LESSON run tests",
        "business_lessons": "BIZ-LESSON keep costs low",
        "projects": {ws.clone(): {"brief": "BRIEF-ONE\nline two", "rules": "RULE-ONE never force push", "tuning": "TUNE-ONE", "lessons": "PROJ-LESSON x"}},
    });
    for (k, v) in extra.as_object().cloned().unwrap_or_default() {
        state[k] = v;
    }
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    pre(&root);
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    Env { app, ws, root }
}

fn ws_brain(e: &Env) -> Brain {
    Brain::open(&Scope::Workspace(std::path::PathBuf::from(&e.ws))).unwrap()
}

fn central(e: &Env) -> Brain {
    Brain::open(&Scope::Central(e.root.clone())).unwrap()
}

fn pinned(title: &str, kind: Kind, body: &str) -> Note {
    Note { title: title.into(), kind, pinned: true, body: body.into(), source: "test".into(), ..Default::default() }
}

/// The pinned central notes a worker may see, by the shared filter.
fn worker_central(e: &Env) -> Vec<(String, String)> {
    central(e).list().into_iter().map(|(_, n)| n).filter(|n| n.pinned && crate::brain::worker_visible(n))
        .map(|n| (n.title, n.body)).collect()
}

fn text(sections: &[(String, String)]) -> String {
    sections.iter().map(|(h, t)| format!("{h}\n{t}\n")).collect()
}

/// Start converts every field: brief, rules and tuning become one pinned note each (marked
/// current for an older app), the fields stay as they were.
#[tokio::test]
async fn start_converts_whole_fields_into_pinned_notes() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("lossless", json!({}));
    let w = ws_brain(&e).list();
    for (title, body, field) in [("Project brief", "BRIEF-ONE\nline two", "brief"), ("Project rules", "RULE-ONE never force push", "rules"), ("Tuning notes", "TUNE-ONE", "tuning")] {
        let n = w.iter().find(|(_, n)| n.title == title).map(|(_, n)| n.clone()).unwrap_or_else(|| panic!("no note {title}"));
        assert!(n.pinned && n.body.trim() == body, "{title}: {n:?}");
        assert_eq!(n.source, format!("wrapper:{}", hash(body)), "{title}");
        assert!(is_converted(&e.app.store.lock().unwrap(), row(field), &e.ws));
    }
    assert_eq!(e.app.store.lock().unwrap().notes(&e.ws).unwrap().rules, "RULE-ONE never force push", "fields untouched");
}

/// The wrappers write the field (the downgrade copy) and the note.
#[tokio::test]
async fn wrappers_write_both_the_field_and_the_note() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("dual", json!({}));
    let ws = e.ws.clone();
    e.app.save_notes(&ws, Some("BRIEF-NEW"), Some("RULE-NEW")).unwrap();
    // The note half must already be there, before anything else mirrors it.
    let rules = |e: &Env| ws_brain(e).list().into_iter().find(|(_, n)| n.title == "Project rules").unwrap().1.body;
    assert_eq!(rules(&e).trim(), "RULE-NEW", "save_notes wrote the field but not the note");
    e.app.save_tuning(&ws, "TUNE-NEW").unwrap();
    let tuning = ws_brain(&e).list().into_iter().find(|(_, n)| n.title == "Tuning notes").unwrap().1.body;
    assert_eq!(tuning.trim(), "TUNE-NEW", "save_tuning wrote the field but not the note");
    e.app.save_lessons("", Some(&ws), Lessons { general: Some("LESSON-NEW"), dev: Some("DEV-NEW"), business: None, project: Some((&ws, "PROJ-NEW")) }).unwrap();
    {
        let st = e.app.store.lock().unwrap();
        let n = st.notes(&ws).unwrap();
        assert_eq!((n.brief.as_str(), n.rules.as_str(), n.tuning.as_str()), ("BRIEF-NEW", "RULE-NEW", "TUNE-NEW"));
        // S2 (D3): converted lesson lists stay frozen; the new lines are notes only.
        assert_eq!((n.lessons.as_str(), st.dev_lessons.as_str()), ("PROJ-LESSON x", "DEV-LESSON run tests"));
    }
    let body = |b: &Brain, t: &str| b.list().into_iter().find(|(_, n)| n.title == t).unwrap().1.body;
    let (w, c) = (ws_brain(&e), central(&e));
    assert_eq!((body(&w, "Project brief").as_str(), body(&w, "Project rules").as_str()), ("BRIEF-NEW", "RULE-NEW"));
    assert_eq!((body(&w, "Tuning notes").as_str(), body(&w, "PROJ-NEW").as_str()), ("TUNE-NEW", "PROJ-NEW"));
    assert_eq!((body(&c, "LESSON-NEW").as_str(), body(&c, "DEV-NEW").as_str()), ("LESSON-NEW", "DEV-NEW"), "a new line is one new note");
    assert!(c.list().iter().any(|(_, n)| n.body == "LESSON-ONE about me"), "nothing deleted");
}

#[tokio::test]
async fn worker_prompt_has_today_s_rules_text_and_nothing_central() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("worker", json!({}));
    let p = e.app.worker_prompt(&e.ws);
    assert!(p.ends_with("Rules for this project (never break these without asking the user via ask_user):\nRULE-ONE never force push"), "{p}");
    for s in ["LESSON-ONE", "DEV-LESSON", "BIZ-LESSON", "BRIEF-ONE", "TUNE-ONE"] {
        assert!(!p.contains(s), "{s} in a worker prompt");
    }
}

#[tokio::test]
async fn orchestrator_sections_keep_today_s_headings_and_command_gets_central_only() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("sections", json!({}));
    let o = e.app.notes_sections(&e.ws);
    let heads: Vec<&str> = o.iter().map(|(h, _)| h.as_str()).collect();
    assert_eq!(&heads[..4], ["Project brief (saved with save_project_notes)", "Project rules (every thread follows these)",
        "Your tuning notes (model/effort lessons for this project)", "Lessons about this user (every workspace; brain_write tag lesson-user)"], "{heads:?}");
    let t = text(&o);
    assert!(t.contains("DEV-LESSON") && !t.contains("BIZ-LESSON") && t.contains("PROJ-LESSON"), "{t}");
    let c = e.app.notes_sections(&e.app.command_dir());
    let ct = text(&c);
    assert!(ct.contains("LESSON-ONE") && ct.contains("DEV-LESSON") && ct.contains("BIZ-LESSON"), "{ct}");
    assert!(!ct.contains("BRIEF-ONE") && !ct.contains("RULE-ONE") && !ct.contains("PROJ-LESSON") && !ct.contains("TUNE-ONE"), "{ct}");
}

/// A pinned-note change reaches a running session as [notes updated], and its system
/// prompt stays byte-identical.
#[tokio::test]
async fn a_pinned_note_change_arrives_as_a_notes_updated_block() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("stable", json!({}));
    let (p1, none, sp) = e.app.prompt_for_turn(&e.ws, None, false);
    assert!(none.is_none());
    e.app.session_notes.lock().unwrap().insert("sid".into(), sp);
    ws_brain(&e).write(&pinned("Deploy gate", Kind::Decision, "PINNED-NEW-FACT")).unwrap();
    let (p2, block, _) = e.app.prompt_for_turn(&e.ws, Some("sid"), false);
    assert_eq!(p1, p2, "system prompt unchanged");
    let block = block.expect("a notes block");
    assert!(block.starts_with("[notes updated]") && block.contains("PINNED-NEW-FACT"), "{block}");
    assert!(!p2.contains("PINNED-NEW-FACT"));
}

/// M-C7: a secret pasted into a note file is not in the prompt.
#[cfg(windows)]
#[tokio::test]
async fn secret_pasted_into_a_note_file_is_not_in_the_prompt() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("secret", json!({}));
    let v = crate::vault::Vault::load(e.root.join("vault.json"));
    let value = ["zq9-brainc2-", "value-5521-unique"].concat();
    v.set("ws", "C2_TEST", &value, "approved").unwrap();
    std::fs::write(std::path::Path::new(&e.ws).join(".orchestrator/brain/facts/raw.md"),
        format!("---\ntitle: Raw\ntype: fact\npinned: true\n---\nleaked {value}")).unwrap();
    let t = text(&e.app.notes_sections(&e.ws));
    v.remove("ws", "C2_TEST");
    assert!(t.contains("leaked") && !t.contains(&value), "{t}");
}

#[tokio::test]
async fn over_budget_flags_and_starts_a_tidy_never_a_silent_cut() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("over", json!({}));
    let b = ws_brain(&e);
    for i in 0..4 {
        b.write(&pinned(&format!("Big {i}"), Kind::Fact, &format!("fill{i} ").repeat(1000))).unwrap();
    }
    assert!(!e.app.brain_build(&e.ws).over_ws.is_empty());
    let _ = e.app.housekeeping_text(&e.ws);
    assert!(e.app.store.lock().unwrap().brain_tidy_due.contains(&format!("ws:{}", e.ws)));
    // The brief, rules and tuning still all arrive.
    let t = text(&e.app.notes_sections(&e.ws));
    // Every pinned note is in the prompt whole, past the budget too (user decision 12-12: no
    // ceiling); the budget only names the ones past it for the tidy.
    let secs = e.app.notes_sections(&e.ws);
    let pinned_secs: Vec<&(String, String)> = secs.iter().filter(|(h, _)| h.starts_with("Brain note")).collect();
    assert_eq!(pinned_secs.len(), 4, "none left out");
    for (h, body) in &pinned_secs {
        assert_eq!(body.matches("fill").count(), 1000, "{h}: whole, never cut in half");
    }
    let over = e.app.brain_build(&e.ws).over_ws.len();
    assert!(over > 0 && over < 4, "the ones past the budget are counted: {over}");
    assert!(t.contains("BRIEF-ONE") && t.contains("RULE-ONE") && t.contains("TUNE-ONE"));
}

/// Personal lessons convert as orchestrator-only, dev and business lessons as shared; the
/// worker filter gives only shared ones (remove the filter and this fails).
#[tokio::test]
async fn personal_lessons_are_orchestrator_only_and_workers_get_shared_only() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("visibility", json!({}));
    let c = central(&e).list();
    let vis = |body: &str| c.iter().find(|(_, n)| n.body == body).unwrap_or_else(|| panic!("no note {body}")).1.visibility;
    assert_eq!(vis("LESSON-ONE about me"), Visibility::Orchestrator);
    assert_eq!(vis("DEV-LESSON run tests"), Visibility::Shared);
    assert_eq!(vis("BIZ-LESSON keep costs low"), Visibility::Shared);
    let shared: String = c.iter().filter(|(_, n)| crate::brain::worker_visible(n)).map(|(_, n)| format!("{}\n", n.body)).collect();
    assert!(shared.contains("DEV-LESSON") && shared.contains("BIZ-LESSON"), "{shared}");
    assert!(!shared.contains("LESSON-ONE") && !shared.contains("LESSON-TWO"), "personal lessons visible to workers: {shared}");
    // A pinned note with no visibility set is fail-closed.
    let mut n = pinned("Unmarked", Kind::Fact, "UNMARKED-BODY");
    n.visibility = Visibility::default();
    central(&e).write(&n).unwrap();
    assert!(!text(&worker_central(&e)).contains("UNMARKED-BODY"));
    // The worker's system prompt stays at parity.
    assert!(!e.app.worker_prompt(&e.ws).contains("DEV-LESSON"));
}

/// Conversion must not recreate the folder of a workspace the user deleted.
#[tokio::test]
async fn migration_does_not_recreate_a_deleted_workspace_folder() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("orch-brainc2-gone-{}", std::process::id()));
    let (ws, gone) = (root.join("ws").to_string_lossy().to_string(), root.join("gone").to_string_lossy().to_string());
    let e = env("gone", json!({"projects": {ws: {"rules": "R"}, gone.clone(): {"rules": "RULE-OF-A-DELETED-FOLDER", "brief": "B"}}}));
    assert!(!std::path::Path::new(&gone).exists(), "conversion recreated {gone}");
    // Prompt building and the wrappers don't either.
    let _ = e.app.notes_sections(&gone);
    let _ = e.app.worker_prompt(&gone);
    e.app.save_notes(&gone, Some("x"), None).unwrap();
    assert!(!std::path::Path::new(&gone).exists(), "a prompt or save recreated {gone}");
}

/// A saved secret in an old field converts redacted, the field keeps its text, and the
/// user gets a heads-up.
#[cfg(windows)]
#[tokio::test]
async fn migration_redacts_a_saved_secret_and_raises_a_heads_up() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let vroot = std::env::temp_dir().join(format!("orch-brainc2-vault-{}", std::process::id()));
    std::fs::create_dir_all(&vroot).unwrap();
    let v = crate::vault::Vault::load(vroot.join("vault.json"));
    let value = ["zq9-brainc2mig-", "value-8842-unique"].concat();
    v.set("ws", "C2_MIG", &value, "approved").unwrap();
    let ws = std::env::temp_dir().join(format!("orch-brainc2-mig-{}", std::process::id())).join("ws").to_string_lossy().to_string();
    let e = env("mig", json!({"projects": {ws.clone(): {"rules": format!("use the key {value} for deploys")}}}));
    let note = ws_brain(&e).list().into_iter().find(|(_, n)| n.title == "Project rules").unwrap().1;
    let field = e.app.store.lock().unwrap().notes(&e.ws).unwrap().rules.clone();
    let needs: Vec<String> = e.app.needs_of(&e.ws).open.iter().map(|n| n.title.clone()).collect();
    v.remove("ws", "C2_MIG");
    let _ = std::fs::remove_dir_all(&vroot);
    assert!(note.body.contains("[secret:C2_MIG]") && !note.body.contains(&value), "{}", note.body);
    assert!(field.contains(&value), "the field keeps its text");
    assert_eq!(needs.iter().filter(|t| t.starts_with("A saved secret was in your notes")).count(), 1, "one heads-up: {needs:?}");
}

/// One user-visible heads-up per distinct over-budget state; it names titles and carries no body text.
#[tokio::test]
async fn over_budget_raises_one_heads_up_per_state_with_titles_only() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("overhead", json!({}));
    let b = ws_brain(&e);
    for i in 0..4 {
        b.write(&pinned(&format!("Big {i}"), Kind::Fact, &format!("SECRET-BODY-{i} {}", "word ".repeat(1300)))).unwrap();
    }
    let heads = |e: &Env| e.app.store.lock().unwrap().needs.iter().filter(|n| n.kind == "heads_up" && n.title.contains("over the prompt budget")).cloned().collect::<Vec<_>>();
    for _ in 0..3 {
        let _ = e.app.housekeeping_text(&e.ws);
    }
    let h = heads(&e);
    assert_eq!(h.len(), 1, "one heads-up for the state, not one per turn: {h:?}");
    let all = format!("{} {} {}", h[0].title, h[0].tldr, h[0].details);
    assert!(all.contains("Big ") && !all.contains("SECRET-BODY") && !all.contains("word word"), "titles only: {all}");
    assert!(e.app.needs_json(&e.ws).to_string().contains("over the prompt budget"), "it is on the Needs list");
    // The state ends (everything unpinned), then comes back: a new state, a new heads-up.
    for (rel, n) in b.list() {
        if n.title.starts_with("Big") {
            b.set_pinned(&rel, false).unwrap();
        }
    }
    let _ = e.app.housekeeping_text(&e.ws);
    assert_eq!(heads(&e).len(), 1);
    for (rel, n) in b.list() {
        if n.title.starts_with("Big") {
            b.set_pinned(&rel, true).unwrap();
        }
    }
    let _ = e.app.housekeeping_text(&e.ws);
    assert_eq!(heads(&e).len(), 2, "the state came back after ending: report again");
}

// ---------------------------------------------------------------- Brain v2 S1

fn archived(b: &Brain) -> Vec<(String, String)> {
    let dir = b.root().join("archive");
    let mut out: Vec<(String, String)> = std::fs::read_dir(&dir).map(|d| d.flatten()
        .map(|e| (e.file_name().to_string_lossy().to_string(), std::fs::read_to_string(e.path()).unwrap_or_default())).collect()).unwrap_or_default();
    out.sort();
    out
}

fn lessons(b: &Brain) -> Vec<(String, Note)> {
    b.list().into_iter().filter(|(_, n)| crate::brain::is_lesson(n)).collect()
}

/// A mirror note as an older app (0.8.4) writes it: pinned, `wrapper:<hash(field)>`.
fn mirror_084(title: &str, kind: Kind, field: &str) -> Note {
    Note { title: title.into(), kind, pinned: true, source: format!("wrapper:{}", hash(field)), body: field.trim().into(), ..Default::default() }
}

/// 0.8.4's `mirror()` decision (brain_core.rs:77-88 at 2680a21): Kept (true) when the note at
/// the path is current for this field text, or there is none and the field is empty.
fn mirror_084_keeps(notes: &[(String, Note)], rel: &str, field: &str) -> bool {
    let ex = notes.iter().find(|(r, _)| r == rel).map(|(_, n)| n);
    let current = ex.is_some_and(|n| super::brain_convert::source_hash(&n.source) == Some(hash(field).as_str()));
    current || (ex.is_none() && field.trim().is_empty())
}

fn snapshots(e: &Env) -> usize {
    std::fs::read_dir(e.root.join("brain-snapshots")).map(|d| d.count()).unwrap_or(0)
}

fn set_dev(e: &Env, t: &str) {
    let mut st = e.app.store.lock().unwrap();
    st.dev_lessons = t.into();
    st.save();
}

#[tokio::test]
async fn convert_lists_one_note_per_line() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("lists", json!({}));
    let c = lessons(&central(&e));
    let w = lessons(&ws_brain(&e));
    let find = |l: &[(String, Note)], body: &str| l.iter().find(|(_, n)| n.body == body).map(|(_, n)| n.clone()).unwrap_or_else(|| panic!("no lesson {body}"));
    for (l, body, tag) in [(&c, "LESSON-ONE about me", "lesson-user"), (&c, "LESSON-TWO shorthand", "lesson-user"),
        (&c, "DEV-LESSON run tests", "lesson-dev"), (&c, "BIZ-LESSON keep costs low", "lesson-business"), (&w, "PROJ-LESSON x", "lesson-project")] {
        let n = find(l, body);
        assert!(!n.pinned && n.tags.contains(&tag.to_string()) && n.tags.contains(&"lesson".to_string()), "{body}: {n:?}");
    }
    assert_eq!((c.len(), w.len()), (4, 1), "one note per line");
    for f in ["lessons", "dev_lessons", "business_lessons"] {
        assert!(is_converted(&e.app.store.lock().unwrap(), row(f), ""), "{f}");
    }
}

#[tokio::test]
async fn convert_is_idempotent() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("idem", json!({}));
    let state = |e: &Env| (central(e).list(), ws_brain(e).list(), archived(&central(e)), archived(&ws_brain(e)));
    let before = state(&e);
    let snaps = snapshots(&e);
    for _ in 0..3 {
        e.app.brain_convert_all();
        let _ = e.app.notes_sections(&e.ws);
    }
    assert!(before == state(&e), "a second pass changed the Brain");
    assert_eq!(snapshots(&e), snaps, "no new snapshot when nothing converts");
}

/// D2: a prompt build racing app start converts once (one snapshot, one archive copy).
#[tokio::test]
async fn convert_concurrent_start_and_prompt_once() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("race", json!({}));
    for round in 0..5 {
        {
            let mut st = e.app.store.lock().unwrap();
            st.notes_mut(&e.ws).brief = format!("BRIEF-ROUND-{round}");
            st.dev_lessons = format!("{}\nDEV-ROUND-{round} new line", st.dev_lessons);
        }
        let snaps = snapshots(&e);
        let arch = archived(&ws_brain(&e)).len();
        let bar = Arc::new(std::sync::Barrier::new(6));
        let hs: Vec<_> = (0..6).map(|i| {
            let (app, ws, bar) = (e.app.clone(), e.ws.clone(), bar.clone());
            std::thread::spawn(move || {
                bar.wait();
                if i % 2 == 0 { app.brain_convert_all() } else { let _ = app.brain_build(&ws); }
            })
        }).collect();
        for h in hs {
            h.join().unwrap();
        }
        assert_eq!(snapshots(&e), snaps + 2, "round {round}: one snapshot per Brain, not one per racer");
        assert_eq!(archived(&ws_brain(&e)).len(), arch + 1, "round {round}: the old brief archived once");
        let devs = lessons(&central(&e)).into_iter().filter(|(_, n)| n.body.starts_with(&format!("DEV-ROUND-{round}"))).count();
        assert_eq!(devs, 1, "round {round}");
    }
}

/// D3: the fields stay as they were (an older app reads them), on disk too, and every Whole
/// note is current for 0.8.4's mirror.
#[tokio::test]
async fn downgrade_still_sees_old_fields() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("downgrade", json!({}));
    let _ = e.app.notes_sections(&e.ws);
    let disk: Value = serde_json::from_str(&std::fs::read_to_string(e.root.join("state.json")).unwrap()).unwrap();
    assert_eq!(disk["lessons"], "- LESSON-ONE about me\n- LESSON-TWO shorthand");
    assert_eq!(disk["dev_lessons"], "DEV-LESSON run tests");
    assert_eq!(disk["business_lessons"], "BIZ-LESSON keep costs low");
    let p = disk["projects"].as_object().unwrap().values().next().unwrap().clone();
    assert_eq!((p["brief"].as_str(), p["rules"].as_str(), p["tuning"].as_str(), p["lessons"].as_str()),
        (Some("BRIEF-ONE\nline two"), Some("RULE-ONE never force push"), Some("TUNE-ONE"), Some("PROJ-LESSON x")));
    let notes = ws_brain(&e).list();
    for (f, t) in [("brief", "BRIEF-ONE\nline two"), ("rules", "RULE-ONE never force push"), ("tuning", "TUNE-ONE")] {
        assert!(mirror_084_keeps(&notes, &row(f).rel(), t), "{f}: 0.8.4 would rewrite it");
    }
}

/// D3: convert → 0.8.4 puts a list mirror back, adds a lesson line, edits the brief → convert
/// again: the mirror is archived, the new line is one note, the brief note holds the new text
/// (old body archived), and every lesson renders once.
#[tokio::test]
async fn downgrade_edit_reupgrade_no_dup_no_loss() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("roundtrip", json!({}));
    let dev = "DEV-LESSON run tests\nDEV-084 added in the older app";
    set_dev(&e, dev);
    central(&e).write(&mirror_084("Dev lessons", Kind::Gotcha, dev)).unwrap();
    e.app.store.lock().unwrap().notes_mut(&e.ws).brief = "BRIEF-084".into();
    e.app.brain_convert_all();
    let c = central(&e);
    assert!(c.read("gotchas/dev-lessons.md").is_err(), "mirror archived");
    assert!(archived(&c).iter().any(|(_, t)| t.contains("DEV-084")), "mirror kept in archive/");
    let b = ws_brain(&e).read(&row("brief").rel()).unwrap();
    assert_eq!(b.body.trim(), "BRIEF-084");
    assert!(archived(&ws_brain(&e)).iter().any(|(_, t)| t.contains("BRIEF-ONE")), "old brief body archived");
    let t = text(&e.app.notes_sections(&e.ws));
    for s in ["DEV-LESSON run tests", "DEV-084 added", "LESSON-ONE", "LESSON-TWO", "PROJ-LESSON", "BIZ-LESSON"] {
        let want = if s == "BIZ-LESSON" { 0 } else { 1 };
        assert_eq!(t.matches(s).count(), want, "{s} in:\n{t}");
    }
    assert_eq!(lessons(&c).iter().filter(|(_, n)| n.body.contains("DEV-")).count(), 2, "no pinned duplicate");
}

/// D3: every pass (not only the first) archives a mirror an older app re-created.
#[tokio::test]
async fn reconvert_archives_recreated_mirror_every_pass() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("recreated", json!({}));
    let c = central(&e);
    for pass in 1..=3 {
        c.write(&mirror_084("Dev lessons", Kind::Gotcha, "DEV-LESSON run tests")).unwrap();
        let _ = e.app.notes_sections(&e.ws);
        assert!(c.read("gotchas/dev-lessons.md").is_err(), "pass {pass}: mirror still there");
        assert_eq!(archived(&c).iter().filter(|(f, _)| f.starts_with("dev-lessons")).count(), pass, "kept in archive/, never overwritten");
    }
    assert!(!text(&e.app.notes_sections(&e.ws)).contains("Brain note: Dev lessons"));
}

/// D3: brief, rules and tuning notes carry `wrapper:` on purpose; no pass ever archives them.
#[tokio::test]
async fn reconvert_never_archives_whole_notes() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("wholekeep", json!({}));
    for i in 0..4 {
        set_dev(&e, &format!("DEV-LESSON run tests\nDEV-PASS-{i}"));
        e.app.store.lock().unwrap().notes_mut(&e.ws).lessons = format!("PROJ-LESSON x\nPROJ-PASS-{i}");
        e.app.brain_convert_all();
        let _ = e.app.notes_sections(&e.ws);
    }
    let w = ws_brain(&e);
    for (f, body) in [("brief", "BRIEF-ONE\nline two"), ("rules", "RULE-ONE never force push"), ("tuning", "TUNE-ONE")] {
        assert_eq!(w.read(&row(f).rel()).unwrap().body.trim(), body, "{f}");
    }
    assert!(archived(&w).is_empty(), "{:?}", archived(&w));
}

/// D3: every v2 write of a Whole note leaves 0.8.4's mirror() deciding Kept.
#[tokio::test]
async fn v2_whole_write_keeps_0_8_4_mirror_current() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("current084", json!({}));
    e.app.write_whole(&e.ws, "rules", "RULE-V2 written in place\nsecond line").unwrap();
    e.app.save_tuning(&e.ws, "TUNE-V2").unwrap();
    let notes = ws_brain(&e).list();
    let (rules, tuning) = {
        let st = e.app.store.lock().unwrap();
        let n = st.notes(&e.ws).unwrap();
        (n.rules.clone(), n.tuning.clone())
    };
    assert_eq!(rules, "RULE-V2 written in place\nsecond line", "the field copy is the full text");
    assert!(mirror_084_keeps(&notes, &row("rules").rel(), &rules));
    assert!(mirror_084_keeps(&notes, &row("tuning").rel(), &tuning));
    assert!(text(&e.app.notes_sections(&e.ws)).contains("RULE-V2 written in place\nsecond line"));
}

/// D2: a mirror edited after it was written from this same field wins; the field follows it.
#[tokio::test]
async fn whole_convert_keeps_hand_edited_note() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env_pre("handedit", json!({}), |r| {
        let b = Brain::open(&Scope::Workspace(r.join("ws"))).unwrap();
        let mut n = mirror_084("Project rules", Kind::Rule, "RULE-ONE never force push");
        n.body = "RULE-EDITED in Obsidian".into();
        b.write(&n).unwrap();
    });
    assert_eq!(ws_brain(&e).read(&row("rules").rel()).unwrap().body.trim(), "RULE-EDITED in Obsidian");
    assert_eq!(e.app.store.lock().unwrap().notes(&e.ws).unwrap().rules, "RULE-EDITED in Obsidian", "field copy follows the note");
    assert!(archived(&ws_brain(&e)).is_empty());
    assert!(mirror_084_keeps(&ws_brain(&e).list(), &row("rules").rel(), "RULE-EDITED in Obsidian"));
}

/// D2: a field changed after the mirror was written (an older app) wins; the old body is archived.
#[tokio::test]
async fn whole_convert_newer_field_wins_old_body_archived() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env_pre("newerfield", json!({}), |r| {
        let b = Brain::open(&Scope::Workspace(r.join("ws"))).unwrap();
        b.write(&mirror_084("Project rules", Kind::Rule, "RULE-OLDER")).unwrap();
    });
    assert_eq!(ws_brain(&e).read(&row("rules").rel()).unwrap().body.trim(), "RULE-ONE never force push");
    assert!(archived(&ws_brain(&e)).iter().any(|(_, t)| t.contains("RULE-OLDER")), "{:?}", archived(&ws_brain(&e)));
    assert_eq!(e.app.store.lock().unwrap().notes(&e.ws).unwrap().rules, "RULE-ONE never force push");
}

/// D3: an older app edits the list after conversion; the next pass only adds: a changed line
/// replaces its own converted note (old one archived), a new line is a new note, a removed
/// line's note stays, and a note edited in the Brain since is kept.
#[tokio::test]
async fn roundtrip_older_app_edit_reconverts_adds_only() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("addsonly", json!({}));
    set_dev(&e, "GATE: run tests first\nKEEP: one line\nDROP: line removed later");
    e.app.brain_convert(None);
    let c = central(&e);
    let (rel, mut keep) = lessons(&c).into_iter().find(|(_, n)| n.title == "KEEP").unwrap();
    keep.body = "KEEP: edited in the Brain".into();
    std::fs::write(c.root().join(&rel), crate::brain::render(&keep)).unwrap();
    set_dev(&e, "GATE: run tests first and twice\nKEEP: one line\nNEW: added by the older app");
    e.app.brain_convert(None);
    let l = lessons(&c);
    let body = |t: &str| l.iter().filter(|(_, n)| n.title == t).map(|(_, n)| n.body.clone()).collect::<Vec<_>>();
    assert_eq!(body("GATE"), ["GATE: run tests first and twice"]);
    assert_eq!(body("KEEP"), ["KEEP: edited in the Brain"]);
    assert_eq!(body("NEW"), ["NEW: added by the older app"]);
    assert_eq!(body("DROP"), ["DROP: line removed later"], "nothing deleted");
    assert!(archived(&c).iter().any(|(_, t)| t.contains("GATE: run tests first\n") || t.trim_end().ends_with("GATE: run tests first")));
}

/// #8: a line that looks like a secret blocks the whole row (nothing half-written), one
/// heads-up per text, no retries; the field keeps reaching the prompt as before.
#[tokio::test]
async fn convert_blocked_on_secret_heads_up_once() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let key = ["sk-", "abcdefghij", "klmnopqrstuv1234"].concat();
    let e = env("blocked", json!({"dev_lessons": format!("DEV-FIRST fine line\nDEV-SECOND uses {key}")}));
    for _ in 0..3 {
        e.app.brain_convert_all();
        let _ = e.app.notes_sections(&e.ws);
    }
    assert!(lessons(&central(&e)).iter().all(|(_, n)| !n.body.contains("DEV-")), "nothing of a blocked row is written");
    assert!(e.app.store.lock().unwrap().brain_converted["dev_lessons"].starts_with("blocked:"));
    let heads = e.app.store.lock().unwrap().needs.iter().filter(|n| n.title.contains("Couldn't move \"Dev lessons\"")).count();
    assert_eq!(heads, 1);
    assert!(text(&e.app.notes_sections(&e.ws)).contains("DEV-FIRST fine line"), "the row keeps working the old way");
}

#[tokio::test]
async fn mirror_archived_not_deleted() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env_pre("mirrorarch", json!({}), |r| {
        let b = Brain::open(&Scope::Central(r.to_path_buf())).unwrap();
        let mut n = mirror_084("Dev lessons", Kind::Gotcha, "DEV-LESSON run tests");
        n.source = format!("import:{}", hash("DEV-LESSON run tests"));
        b.write(&n).unwrap();
    });
    let c = central(&e);
    assert!(c.read("gotchas/dev-lessons.md").is_err());
    let a = archived(&c);
    assert!(a.iter().any(|(f, t)| f == "dev-lessons.md" && t.contains("DEV-LESSON run tests")), "{a:?}");
}

/// F: every visible lesson is in the prompt in full, however many there are.
#[tokio::test]
async fn every_visible_lesson_in_prompt_in_full() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let line = |p: &str, i: usize| format!("{p}-{i:03}: {}", format!("detail{i} ").repeat(60).trim_end());
    let user: Vec<String> = (0..40).map(|i| line("USER", i)).collect();
    let dev: Vec<String> = (0..40).map(|i| line("DEVL", i)).collect();
    let e = env("full", json!({"lessons": user.join("\n"), "dev_lessons": dev.join("\n")}));
    let (c, w) = (central(&e), ws_brain(&e));
    let mut written = Vec::new();
    for i in 0..20 {
        let body = line("NOTE", i);
        c.write(&Note { title: format!("NOTE-{i:03}"), kind: Kind::Gotcha, tags: vec!["lesson".into(), "lesson-dev".into()], visibility: Visibility::Shared, pinned: i % 3 == 0, body: body.clone(), source: "t".into(), ..Default::default() }).unwrap();
        written.push(body);
        let body = line("PROJ", i);
        w.write(&Note { title: format!("PROJ-{i:03}"), kind: Kind::Gotcha, tags: vec!["lesson".into()], body: body.clone(), source: "t".into(), ..Default::default() }).unwrap();
        written.push(body);
    }
    let all: Vec<String> = user.iter().chain(&dev).cloned().chain(written).collect();
    let total: usize = all.iter().map(|l| crate::brain::tokens(l)).sum();
    assert!(total > 3 * crate::brain::LESSON_TOKENS, "the test seeds well over the trigger: {total}");
    let t = text(&e.app.notes_sections(&e.ws));
    for l in &all {
        assert_eq!(t.matches(l.as_str()).count(), 1, "missing or cut: {}", &l[..20]);
    }
}

/// F: lessons are outside every budget, pinned or not; they never make a pinned note over.
#[tokio::test]
async fn lessons_never_cut_by_budget() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("lessonbudget", json!({}));
    let w = ws_brain(&e);
    for i in 0..8 {
        w.write(&Note { title: format!("Big lesson {i}"), kind: Kind::Gotcha, tags: vec!["lesson".into()], pinned: true, body: format!("BIGL{i} {}", "x ".repeat(3000)), source: "t".into(), ..Default::default() }).unwrap();
    }
    w.write(&pinned("Deploy gate", Kind::Decision, "PINNED-FACT")).unwrap();
    let b = e.app.brain_build(&e.ws);
    assert!(b.over_ws.is_empty(), "lessons were charged: {:?}", b.over_ws);
    let t = text(&b.sections);
    assert!(t.contains("PINNED-FACT"));
    for i in 0..8 {
        assert!(t.contains(&format!("BIGL{i} {}", "x ".repeat(2999).trim_end())), "lesson {i} cut");
    }
}

#[tokio::test]
async fn pinned_lessons_first_in_section() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("pinfirst", json!({"dev_lessons": "AAA-DEV first line\nBBB-DEV second line\nZZZ-DEV last line"}));
    let c = central(&e);
    let (rel, _) = lessons(&c).into_iter().find(|(_, n)| n.body.starts_with("ZZZ")).unwrap();
    c.set_pinned(&rel, true).unwrap();
    let secs = e.app.notes_sections(&e.ws);
    let (_, t) = secs.iter().find(|(h, _)| h.starts_with("Lessons for development work")).unwrap();
    let first = t.lines().next().unwrap();
    assert!(first.contains("ZZZ-DEV"), "pinned lesson first: {t}");
    assert!(t.contains("AAA-DEV") && t.contains("BBB-DEV"));
}

/// D4: past LESSON_TOKENS one heads-up while it lasts; the prompt keeps every lesson.
#[tokio::test]
async fn lesson_over_threshold_heads_up_once() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let many: Vec<String> = (0..60).map(|i| format!("OVER-{i:02}: {}", "word ".repeat(80).trim_end())).collect();
    let e = env("lessonover", json!({"dev_lessons": many.join("\n")}));
    let count = |e: &Env| e.app.store.lock().unwrap().needs.iter().filter(|n| n.title.starts_with("Lessons are about")).count();
    for _ in 0..3 {
        let _ = e.app.housekeeping_text(&e.ws);
    }
    assert_eq!(count(&e), 1);
    let t = text(&e.app.notes_sections(&e.ws));
    assert!(many.iter().all(|l| t.contains(l.as_str())), "nothing cut after the heads-up");
}

/// A business workspace's prompt has no development lessons (field or note) and vice versa.
#[tokio::test]
async fn dev_lessons_absent_in_business_prompt() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("orch-brainc2-biz-{}", std::process::id()));
    let ws = root.join("ws").to_string_lossy().to_string();
    let e = env("biz", json!({"projects": {ws: {"kind": "business", "brief": "B"}}}));
    central(&e).write(&Note { title: "DEV-NOTE lesson".into(), kind: Kind::Gotcha, tags: vec!["lesson".into(), "lesson-dev".into()], body: "DEV-NOTE body".into(), source: "t".into(), ..Default::default() }).unwrap();
    let t = text(&e.app.notes_sections(&e.ws));
    assert!(t.contains("BIZ-LESSON") && t.contains("LESSON-ONE"), "{t}");
    assert!(!t.contains("DEV-LESSON") && !t.contains("DEV-NOTE"), "{t}");
}

/// #3: the budget charges only what this prompt carries: no lessons, no list mirrors.
#[tokio::test]
async fn budget_charges_only_rendered() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("charge", json!({}));
    let c = central(&e);
    // An older app's business-lessons mirror (never rendered in a dev workspace) and big lessons.
    let big = "BIZ old list ".repeat(900);
    let mut m = mirror_084("Business lessons", Kind::Gotcha, &big);
    m.visibility = Visibility::Shared;
    let notes = vec![
        ("gotchas/business-lessons.md".to_string(), m),
        ("gotchas/l.md".to_string(), Note { title: "L".into(), kind: Kind::Gotcha, tags: vec!["lesson-business".into()], pinned: true, body: "y ".repeat(6000), ..Default::default() }),
        ("decisions/keep.md".to_string(), pinned("Keep me", Kind::Decision, "KEEP-ME")),
    ];
    let b = crate::brain::budget(&notes, crate::brain::Audience::Orchestrator, crate::brain::CORE_TOKENS_CENTRAL, true);
    assert_eq!((b.kept.as_slice(), b.over.len()), (["decisions/keep.md".to_string()].as_slice(), 0), "{b:?}");
    // Live: a pinned central note stays in a dev workspace's prompt next to a big business list.
    e.app.store.lock().unwrap().business_lessons = "BIZ ".repeat(4000);
    c.write(&pinned("Central fact", Kind::Fact, "CENTRAL-FACT")).unwrap();
    let built = e.app.brain_build(&e.ws);
    assert!(built.over_central.is_empty() && text(&built.sections).contains("CENTRAL-FACT"));
    // Rules audience: only rule notes are charged.
    let r = crate::brain::budget(&notes, crate::brain::Audience::Rules, 10, false);
    assert!(r.kept.is_empty() && r.over.is_empty());
}

/// D6: the tidy scan and the prompt give one over-budget answer.
#[tokio::test]
async fn tidy_and_prompt_budget_agree() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("agree", json!({}));
    let w = ws_brain(&e);
    let tidy_over = |w: &Brain| crate::brain_tidy::scan(&crate::brain_tidy::Input { notes: &w.list(), other: &[], today: &crate::brain::today(), budget_tokens: crate::brain::CORE_TOKENS_WS, central: false })
        .into_iter().any(|f| f.check == "over_budget");
    for i in 0..3 {
        w.write(&Note { title: format!("Lesson {i}"), kind: Kind::Gotcha, tags: vec!["lesson".into()], pinned: true, body: "z ".repeat(3500), source: "t".into(), ..Default::default() }).unwrap();
    }
    assert!(!tidy_over(&w) && e.app.brain_build(&e.ws).over_ws.is_empty(), "lessons: neither is over");
    for i in 0..5 {
        w.write(&pinned(&format!("Big {i}"), Kind::Fact, &"fill ".repeat(1000))).unwrap();
        assert_eq!(tidy_over(&w), !e.app.brain_build(&e.ws).over_ws.is_empty(), "after {} big notes", i + 1);
    }
    assert!(tidy_over(&w), "five big notes are over");
}

/// D15: the Brain is snapshotted before conversion writes to it.
#[tokio::test]
async fn snapshot_before_convert() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env_pre("snap", json!({}), |r| {
        let b = Brain::open(&Scope::Central(r.to_path_buf())).unwrap();
        b.write(&pinned("Before", Kind::Fact, "BEFORE-CONVERT")).unwrap();
    });
    let dirs: Vec<std::path::PathBuf> = std::fs::read_dir(e.root.join("brain-snapshots")).unwrap().flatten().map(|d| d.path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("central-")).collect();
    assert!(!dirs.is_empty());
    let has = |d: &std::path::Path, f: &str| d.join(f).exists();
    assert!(dirs.iter().all(|d| has(d, "facts/before.md")), "the note that was there is in every snapshot");
    assert!(dirs.iter().any(|d| !std::fs::read_dir(d.join("gotchas")).map(|r| r.flatten().count() > 0).unwrap_or(false)),
        "a snapshot was taken before the lessons were written");
    assert!(lessons(&central(&e)).len() >= 4);
}

/// Review fix 1: a converted store says the Brain is migrated, so a downgrade to 0.8.4 never
/// runs its forced import over notes edited in v2.
#[tokio::test]
async fn converted_store_sets_brain_migrated() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("migflag", json!({}));
    assert_eq!(e.app.store.lock().unwrap().brain_migrated, 1);
    let disk: Value = serde_json::from_str(&std::fs::read_to_string(e.root.join("state.json")).unwrap()).unwrap();
    assert_eq!(disk["brain_migrated"], 1, "saved, so the older app reads it");
}

/// Review fix 2: a mirror that only holds the field redacted (not edited) leaves the field's
/// text alone: a vault secret in the field is not replaced by [secret:NAME].
#[cfg(windows)]
#[tokio::test]
async fn whole_convert_unedited_redacted_mirror_keeps_field_text() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let vroot = std::env::temp_dir().join(format!("orch-brainc2-vault2-{}", std::process::id()));
    std::fs::create_dir_all(&vroot).unwrap();
    let v = crate::vault::Vault::load(vroot.join("vault.json"));
    let value = ["zq9-brainfix2-", "value-7731-unique"].concat();
    v.set("ws", "FIX2_KEY", &value, "approved").unwrap();
    let field = format!("deploy with {value}");
    let ws = std::env::temp_dir().join(format!("orch-brainc2-fix2-{}", std::process::id())).join("ws").to_string_lossy().to_string();
    let f2 = field.clone();
    let e = env_pre("fix2", json!({"projects": {ws.clone(): {"rules": field.clone()}}}), move |r| {
        let b = Brain::open(&Scope::Workspace(r.join("ws"))).unwrap();
        let mut n = mirror_084("Project rules", Kind::Rule, &f2);
        n.source = format!("import:{}", hash(&f2));
        n.body = crate::vault::redact(&f2);
        b.write(&n).unwrap();
    });
    let kept = e.app.store.lock().unwrap().notes(&e.ws).unwrap().rules.clone();
    let note = ws_brain(&e).read(&row("rules").rel()).unwrap().body;
    v.remove("ws", "FIX2_KEY");
    let _ = std::fs::remove_dir_all(&vroot);
    assert_eq!(kept, field, "the field keeps its text");
    assert!(note.contains("[secret:FIX2_KEY]") && !note.contains(&value), "{note}");
}

/// Review fix 4: a pinned central note at a brief/rules/tuning path is charged and shown
/// (central has no Whole rows): never charged while left out of the prompt.
#[tokio::test]
async fn central_note_at_whole_path_is_shown_when_charged() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("centralwhole", json!({}));
    central(&e).write(&pinned("Project rules", Kind::Rule, "CENTRAL-RULES-BODY")).unwrap();
    let b = e.app.brain_build(&e.ws);
    assert!(text(&b.sections).contains("CENTRAL-RULES-BODY"), "charged by budget() but not in the prompt");
}

/// Review LOW (S1): in the central Brain a note at a brief/rules/tuning path is an ordinary
/// note: the central budget charges it (it can be over), where a workspace keeps it always.
#[test]
fn central_whole_path_note_is_charged() {
    let big = pinned("Project rules", Kind::Rule, &"rule ".repeat(4000));
    let notes = vec![(crate::brain::whole_rel(Kind::Rule, "Project rules"), big)];
    let c = crate::brain::budget(&notes, crate::brain::Audience::Orchestrator, crate::brain::CORE_TOKENS_CENTRAL, true);
    assert!(c.kept.is_empty() && c.over.len() == 1, "central: charged and over: {c:?}");
    let w = crate::brain::budget(&notes, crate::brain::Audience::Orchestrator, crate::brain::CORE_TOKENS_CENTRAL, false);
    assert!(w.kept.len() == 1 && w.over.is_empty(), "workspace: always kept: {w:?}");
}

/// Review LOW (S1): an unpinned central note at a brief/rules/tuning path isn't in the prompt
/// whole, so the index lists it.
#[tokio::test]
async fn central_whole_path_note_listed_in_index() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("cwhole-idx", json!({}));
    central(&e).write(&Note { title: "Project rules".into(), kind: Kind::Rule, body: "CENTRAL-RULES-NOTE".into(), source: "t".into(), ..Default::default() }).unwrap();
    let t = text(&e.app.brain_build(&e.ws).sections);
    let shared = t.split("Shared notes:").nth(1).unwrap_or_else(|| panic!("no shared index: {t}"));
    assert!(shared.contains(&format!("[{}]", crate::brain::whole_rel(Kind::Rule, "Project rules"))), "{t}");
}

// ---------------------------------------------------------------- Brain v2 S2: writers and the Brief tab

fn lesson_titled(b: &Brain, t: &str) -> Option<(String, Note)> {
    lessons(b).into_iter().find(|(_, n)| n.title == t)
}

/// D8: after conversion `save_lessons` writes one note per line with no length cap, deletes
/// nothing and leaves the (frozen) field as it was.
#[tokio::test]
async fn save_lessons_after_convert_writes_notes_no_cap() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2nocap", json!({}));
    let ws = e.ws.clone();
    // 90 unrelated lines, well over the old 5000-character cap.
    let long: Vec<String> = (0..90).map(|i| format!("- NOCAP{i}: w{i}a w{i}b w{i}c w{i}d w{i}e w{i}f w{i}g w{i}h w{i}i w{i}j w{i}k w{i}l w{i}m w{i}n w{i}o")).collect();
    let text = long.join("\n");
    assert!(text.chars().count() > LIMIT_LESSONS);
    let before = lessons(&central(&e)).len();
    e.app.save_lessons("", Some(&ws), Lessons { general: Some(&text), ..Default::default() }).unwrap();
    let c = central(&e);
    for i in 0..90 {
        assert!(lesson_titled(&c, &format!("NOCAP{i}")).is_some(), "line {i} has no note");
    }
    assert_eq!(lessons(&c).len(), before + 90);
    assert!(lessons(&c).iter().any(|(_, n)| n.body == "LESSON-ONE about me"), "nothing deleted");
    assert_eq!(e.app.store.lock().unwrap().lessons, "- LESSON-ONE about me\n- LESSON-TWO shorthand", "the converted field stays frozen");
}

/// D17 in save_lessons: a line with an existing lesson's title updates that note (old body to
/// archive/), it never makes a second one.
#[tokio::test]
async fn save_lessons_dedupe_exact_updates_not_creates() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2exact", json!({}));
    let ws = e.ws.clone();
    let before = lessons(&central(&e)).len();
    let out = e.app.save_lessons("", Some(&ws), Lessons { general: Some("- lesson-one, ABOUT me: now says it differently"), ..Default::default() }).unwrap();
    let c = central(&e);
    assert_eq!(lessons(&c).len(), before, "updated, not created: {out}");
    let (_, n) = lesson_titled(&c, "LESSON-ONE about me").expect("the note keeps its title");
    assert_eq!(n.body.trim(), "lesson-one, ABOUT me: now says it differently");
    assert!(archived(&c).iter().any(|(_, t)| t.contains("LESSON-ONE about me")), "the old body is archived");
    assert!(out.contains("LESSON-ONE about me"), "{out}");
}

/// D17 in save_lessons: a close match is skipped and named in the result; the other lines save.
#[tokio::test]
async fn save_lessons_dedupe_near_skipped_and_listed() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2near", json!({}));
    let ws = e.ws.clone();
    let before = lessons(&central(&e)).len();
    let out = e.app.save_lessons("", Some(&ws), Lessons { general: Some("- LESSON TWO shorthand please\n- FRESH-LINE deploys on fridays are fine"), ..Default::default() }).unwrap();
    let c = central(&e);
    assert!(out.contains("similar to \"LESSON-TWO shorthand\""), "{out}");
    assert!(lessons(&c).iter().all(|(_, n)| !n.body.contains("shorthand please")), "no near-duplicate note");
    assert!(lessons(&c).iter().any(|(_, n)| n.body == "FRESH-LINE deploys on fridays are fine"), "the other line still saves");
    assert_eq!(lessons(&c).len(), before + 1);
}

/// D17 in save_lessons: a genuinely new lesson is a new unpinned note of the row.
#[tokio::test]
async fn save_lessons_dedupe_new_created() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2new", json!({}));
    let ws = e.ws.clone();
    e.app.save_lessons("", Some(&ws), Lessons { project: Some((&ws, "- GENUINE-NEW: staging resets every night")), ..Default::default() }).unwrap();
    let (_, n) = lesson_titled(&ws_brain(&e), "GENUINE-NEW").expect("a new note");
    assert!(!n.pinned && n.tags.iter().any(|t| t == "lesson-project"), "{n:?}");
    assert_eq!(e.app.store.lock().unwrap().notes(&ws).unwrap().lessons, "PROJ-LESSON x", "frozen field");
}

/// D7: save_project_notes/save_tuning_notes write the note and the full field copy, with no cap
/// under the note limit; a refused note leaves the field untouched (no drift).
#[tokio::test]
async fn save_notes_writes_note_and_field_copy() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2notes", json!({}));
    let ws = e.ws.clone();
    let big = "BRIEF-BIG ".repeat(700);
    assert!(big.trim().chars().count() > 5000, "over the old 5000-character brief cap");
    e.app.save_notes(&ws, Some(&big), Some("RULE-S2")).unwrap();
    e.app.save_tuning(&ws, "TUNE-S2").unwrap();
    let note = |t: &str| ws_brain(&e).list().into_iter().find(|(_, n)| n.title == t).unwrap().1;
    assert_eq!(note("Project brief").body.trim(), big.trim());
    assert_eq!(note("Project brief").source, format!("wrapper:{}", hash(big.trim())));
    assert_eq!((note("Project rules").body.trim(), note("Tuning notes").body.trim()), ("RULE-S2", "TUNE-S2"));
    {
        let st = e.app.store.lock().unwrap();
        let n = st.notes(&ws).unwrap();
        assert_eq!((n.brief.as_str(), n.rules.as_str(), n.tuning.as_str()), (big.trim(), "RULE-S2", "TUNE-S2"));
    }
    let key = ["sk-", "abcdefghij", "klmnopqrstuv1234"].concat();
    assert!(e.app.save_tuning(&ws, &format!("uses {key}")).is_err(), "a refused note is an error");
    assert_eq!(e.app.store.lock().unwrap().notes(&ws).unwrap().tuning, "TUNE-S2", "the field didn't drift from the note");
    assert!(e.app.save_whole_user(&ws, "lessons", "x").is_err(), "only brief, rules and tuning");
    e.app.save_whole_user(&ws, "brief", "BRIEF-FROM-TAB").unwrap();
    assert_eq!(note("Project brief").body.trim(), "BRIEF-FROM-TAB");
}

/// review MED: the guard compares a line only with the lessons of the list it is saved to. A
/// line about the user that matches a development-only or business-only lesson (same text,
/// same title) becomes the user's own note; the other list's note is untouched.
#[tokio::test]
async fn save_lessons_dedupe_stays_in_its_list() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2scope", json!({}));
    let ws = e.ws.clone();
    let before = lessons(&central(&e)).len();
    e.app.save_lessons("", Some(&ws), Lessons { general: Some("- DEV-LESSON run tests\n- BIZ-LESSON keep costs low: said for every workspace"), ..Default::default() }).unwrap();
    let c = central(&e);
    let tagged = |t: &str, body: &str| lessons(&c).into_iter().filter(|(_, n)| n.tags.iter().any(|x| x == t) && n.body.trim() == body).count();
    assert_eq!(tagged("lesson-dev", "DEV-LESSON run tests"), 1, "the dev-only lesson is untouched");
    assert_eq!(tagged("lesson-business", "BIZ-LESSON keep costs low"), 1, "the business-only lesson is untouched");
    assert_eq!(tagged("lesson-user", "DEV-LESSON run tests"), 1, "the user list got its own note");
    assert_eq!(tagged("lesson-user", "BIZ-LESSON keep costs low: said for every workspace"), 1);
    assert_eq!(lessons(&c).len(), before + 2);
    assert!(archived(&c).is_empty(), "nothing overwritten: {:?}", archived(&c));
}

/// review LOW: a line with the same title as one saved earlier in the same call is listed as
/// not saved, never dropped silently. (The titles differ in their file names: "İ" vs "I".)
#[tokio::test]
async fn save_lessons_same_title_in_one_save_listed() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2twice", json!({}));
    let ws = e.ws.clone();
    let out = e.app.save_lessons("", Some(&ws), Lessons { general: Some("- \u{130}X RULE: first text alpha\n- IX RULE: second text beta"), ..Default::default() }).unwrap();
    assert!(lessons(&central(&e)).iter().any(|(_, n)| n.body == "\u{130}X RULE: first text alpha"));
    assert!(out.contains("\"IX RULE\" is similar to \"\u{130}X RULE\""), "{out}");
}

/// The Brief tab's lesson editor can't write a converted list's field (it no longer reaches
/// the prompt): refused with a pointer to the Brain. An unconverted row still saves.
#[tokio::test]
async fn lessons_user_refuses_converted_row() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let key = ["sk-", "abcdefghij", "klmnopqrstuv1234"].concat();
    let e = env("s2user", json!({"dev_lessons": format!("DEV-SECOND uses {key}")}));
    let ws = e.ws.clone();
    let err = e.app.lessons_user(Lessons { general: Some("- USER-TYPED lesson"), ..Default::default() }).unwrap_err();
    assert!(err.contains("lessons live in the Brain now"), "{err}");
    let err = e.app.lessons_user(Lessons { project: Some((&ws, "- PROJ-TYPED")), ..Default::default() }).unwrap_err();
    assert!(err.starts_with("project_lessons: lessons live in the Brain now"), "{err}");
    assert!(lessons(&central(&e)).iter().all(|(_, n)| !n.body.contains("USER-TYPED")));
    assert_eq!(e.app.store.lock().unwrap().lessons, "- LESSON-ONE about me\n- LESSON-TWO shorthand");
    // dev_lessons is blocked (not converted): it keeps working the old way.
    e.app.lessons_user(Lessons { dev: Some("DEV-FIXED no secret"), ..Default::default() }).unwrap();
    assert_eq!(e.app.store.lock().unwrap().dev_lessons, "DEV-FIXED no secret");
}

/// C: the Brief tab shows the notes (what the prompt carries), not a field that may be stale;
/// a converted lesson list comes as its notes (read-only, opened in the Brain tab).
#[tokio::test]
async fn brief_tab_reads_notes() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("s2view", json!({}));
    let w = ws_brain(&e);
    let mut n = w.list().into_iter().find(|(_, n)| n.title == "Project rules").unwrap().1;
    n.body = "RULES-EDITED-IN-BRAIN".into();
    w.write(&n).unwrap();
    // Read only when the Brief tab asks (IPC brief_view), not on every /api/state.
    assert!(e.app.state_json()["project"].get("lesson_notes").is_none(), "state must not read the Brain");
    let p = e.app.brief_view_json();
    assert_eq!(p["rules"], "RULES-EDITED-IN-BRAIN");
    let user = p["lesson_notes"]["lessons"].as_array().expect("converted: a list of notes").clone();
    assert!(user.iter().any(|l| l["body"] == "LESSON-ONE about me" && l["scope"] == "central" && l["rel"].as_str().is_some_and(|r| r.ends_with(".md"))), "{user:?}");
    let proj = p["lesson_notes"]["project_lessons"].as_array().unwrap();
    assert!(proj.iter().any(|l| l["body"] == "PROJ-LESSON x" && l["scope"] == "ws"), "{proj:?}");
}

/// Every window IPC op the UI calls is handled in main.rs: every ui/*.js file, through each
/// way it sends one (`ipcCall("op"`, the Brain tab's `ipc("op"` and `act("op"`, `op: "op"`).
#[test]
fn brief_tab_ipc_routes() {
    let main = include_str!("../main.rs");
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("ui");
    let mut files: Vec<(String, String)> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "js"))
        .map(|p| (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read_to_string(&p).unwrap())).collect();
    files.sort();
    assert!(files.iter().any(|(n, _)| n == "app.js") && files.iter().any(|(n, _)| n == "brain.js"), "ui/*.js not found: {:?}", files.iter().map(|f| &f.0).collect::<Vec<_>>());
    let mut ops: Vec<(String, String)> = Vec::new();
    for (name, js) in &files {
        // `act("op"` is an IPC call only where `act` wraps `ipc` (the Brain tab); elsewhere it's a card action.
        let act_is_ipc = js.contains("const act = async (op, body) => { try { await ipc(op, body);");
        for pat in ["ipcCall(\"", "ipc(\"", "act(\"", "op: \""] {
            if pat == "act(\"" && !act_is_ipc {
                continue;
            }
            for (i, _) in js.match_indices(pat) {
                // A call, not the end of a longer name (`react("`, `myipc("`).
                if pat != "op: \"" && js[..i].chars().next_back().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.') {
                    continue;
                }
                let rest = &js[i + pat.len()..];
                if let Some(end) = rest.find('"') {
                    ops.push((name.clone(), rest[..end].to_string()));
                }
            }
        }
    }
    let has = |f: &str, op: &str| ops.iter().any(|(n, o)| n == f && o == op);
    assert!(has("app.js", "brief_note_user") && has("app.js", "lessons_user"), "the Brief tab's ops: {ops:?}");
    assert!(has("brain.js", "brain_list") && has("brain.js", "brain_pin"), "the Brain tab's ops: {ops:?}");
    assert!(has("brain.js", "lessons_compress"), "the Brain tab's Compress lessons button: {ops:?}");
    // D4's lessons card sends it through the same helper (brain_tidy.js -> brain.js's compressButton),
    // and Needs you puts that button on the lessons card.
    let file = |n: &str| files.iter().find(|(f, _)| f == n).map(|(_, t)| t.as_str()).unwrap_or("");
    assert!(file("brain_tidy.js").contains("shared().compressButton(env, memo,") && file("brain.js").contains("root.compressButton = compressButton;"), "the card reuses the Brain tab's button");
    assert!(file("app.js").contains("if (v.brain_tidy && v.brain_tidy.lessons_over) acts.append(makeBrainTidy(compressEnv()).compress(v));"), "the lessons card shows it");
    assert!(file("app.js").contains("running: () => S.state?.compress_running || []") && file("app.js").matches("compressRefresh();").count() == 2, "the buttons follow the app state (main window and the Needs pop-out)");
    assert!(!ops.iter().any(|(_, o)| o == "notes_user"), "the old brief op is gone");
    for (file, op) in ops {
        let arm = |sep: &str| main.contains(&format!("\"{op}\"{sep}"));
        assert!(arm(" =>") || arm(" |"), "ui/{file} calls {op}, main.rs has no arm for it");
    }
}

/// S1 review: a slim thread's whole system prompt (worker text, project rules, business note,
/// role block) names no app tool outside `SLIM_TOOLS`, with rules and in a business workspace.
#[tokio::test]
async fn a_slim_threads_full_prompt_names_only_offered_tools() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("slimfull", json!({}));
    for business in [false, true] {
        if business {
            e.app.store.lock().unwrap().notes_mut(&e.ws).kind = "business".into();
        }
        for r in crate::roles::ROLES.iter().filter(|r| r.slim) {
            let row = e.app.create_thread_as(&e.ws, &format!("s-{}-{business}", r.name), None, None, Some(r.model), Some(r.effort), Some(r)).unwrap();
            let p = e.app.thread_prompt(&row);
            assert!(p.contains("RULE-ONE never force push"), "the project rules are in the prompt");
            assert!(p.contains("message_orchestrator with for_user=true"), "{}: the rules line points at an offered tool", r.name);
            for t in crate::mcp_tools::TOOLS.iter().filter(|t| !crate::mcp_tools::SLIM_TOOLS.contains(&t.name)) {
                let named = p.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).any(|w| w == t.name);
                assert!(!named, "{} (business={business}): the prompt names {}, which a slim thread can't call", r.name, t.name);
            }
        }
    }
}
