//! Brain part C2: migration, dual-write, injection through the 0.8.3 prompt-stability path.

use super::*;
use crate::brain::{Brain, Kind, Note, Scope, Visibility};
use crate::config::Paths;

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

#[tokio::test]
async fn migration_is_lossless_one_pinned_note_per_field() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("lossless", json!({}));
    let w = ws_brain(&e).list();
    let c = central(&e).list();
    let find = |l: &[(String, Note)], t: &str| l.iter().find(|(_, n)| n.title == t).map(|(_, n)| n.clone()).unwrap_or_else(|| panic!("no note {t}"));
    for (l, title, body) in [(&w, "Project brief", "BRIEF-ONE\nline two"), (&w, "Project rules", "RULE-ONE never force push"),
        (&w, "Tuning notes", "TUNE-ONE"), (&w, "Project lessons", "PROJ-LESSON x"),
        (&c, "Lessons about the user", "- LESSON-ONE about me\n- LESSON-TWO shorthand"), (&c, "Dev lessons", "DEV-LESSON run tests"),
        (&c, "Business lessons", "BIZ-LESSON keep costs low")] {
        let n = find(l, title);
        assert!(n.pinned && n.body.contains(body), "{title}: {n:?}");
        assert!(n.source.starts_with("import:"), "{title} source {}", n.source);
    }
    assert!(find(&c, "Dev lessons").tags.contains(&"dev".to_string()));
    assert_eq!(e.app.store.lock().unwrap().brain_migrated, 1);
    assert_eq!(e.app.store.lock().unwrap().notes(&e.ws).unwrap().rules, "RULE-ONE never force push", "fields untouched");
}

/// M-C6: skipping the brain_migrated check re-imports over a note the user edited.
#[tokio::test]
async fn migration_is_idempotent() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("idem", json!({}));
    let b = ws_brain(&e);
    let (rel, mut n) = b.list().into_iter().find(|(_, n)| n.title == "Project rules").unwrap();
    n.body = "EDITED-IN-OBSIDIAN".into();
    b.write(&n).unwrap();
    e.app.brain_migrate();
    assert_eq!(b.read(&rel).unwrap().body.trim(), "EDITED-IN-OBSIDIAN");
    assert_eq!(e.app.store.lock().unwrap().brain_migrated, 1);
}

/// M-C8: the wrappers write the field (a downgrade to 0.8.2 reads it) and the note.
#[tokio::test]
async fn wrappers_write_both_the_field_and_the_note() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("dual", json!({}));
    let ws = e.ws.clone();
    e.app.save_notes(&ws, Some("BRIEF-NEW"), Some("RULE-NEW"));
    // The note half must already be there, before anything else mirrors it.
    let rules = |e: &Env| ws_brain(e).list().into_iter().find(|(_, n)| n.title == "Project rules").unwrap().1.body;
    assert_eq!(rules(&e).trim(), "RULE-NEW", "save_notes wrote the field but not the note");
    e.app.save_tuning(&ws, "TUNE-NEW");
    let tuning = ws_brain(&e).list().into_iter().find(|(_, n)| n.title == "Tuning notes").unwrap().1.body;
    assert_eq!(tuning.trim(), "TUNE-NEW", "save_tuning wrote the field but not the note");
    e.app.save_lessons("", Some(&ws), Lessons { general: Some("LESSON-NEW"), dev: Some("DEV-NEW"), business: None, project: Some((&ws, "PROJ-NEW")) }).unwrap();
    {
        let st = e.app.store.lock().unwrap();
        let n = st.notes(&ws).unwrap();
        assert_eq!((n.brief.as_str(), n.rules.as_str(), n.tuning.as_str(), n.lessons.as_str()), ("BRIEF-NEW", "RULE-NEW", "TUNE-NEW", "PROJ-NEW"));
        assert_eq!((st.lessons.as_str(), st.dev_lessons.as_str()), ("LESSON-NEW", "DEV-NEW"));
    }
    let body = |b: &Brain, t: &str| b.list().into_iter().find(|(_, n)| n.title == t).unwrap().1.body;
    let (w, c) = (ws_brain(&e), central(&e));
    assert_eq!((body(&w, "Project brief").as_str(), body(&w, "Project rules").as_str()), ("BRIEF-NEW", "RULE-NEW"));
    assert_eq!((body(&w, "Tuning notes").as_str(), body(&w, "Project lessons").as_str()), ("TUNE-NEW", "PROJ-NEW"));
    assert_eq!((body(&c, "Lessons about the user").as_str(), body(&c, "Dev lessons").as_str()), ("LESSON-NEW", "DEV-NEW"));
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
        "Your tuning notes (model/effort lessons for this project)", "Lessons about this user (every workspace; save_lessons lessons)"], "{heads:?}");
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
    assert!(!e.app.brain_over(&e.ws).0.is_empty());
    let _ = e.app.housekeeping_text(&e.ws);
    assert!(e.app.store.lock().unwrap().brain_tidy_due.contains(&format!("ws:{}", e.ws)));
    // The old fields still all arrive.
    let t = text(&e.app.notes_sections(&e.ws));
    // The live prompt path keeps whole notes only: each pinned note is all there or not there at all
    // (the index may preview a left-out note; the pinned sections are what is cut).
    let secs = e.app.notes_sections(&e.ws);
    let pinned_secs: Vec<&(String, String)> = secs.iter().filter(|(h, _)| h.starts_with("Brain note")).collect();
    let kept: Vec<usize> = (0..4).filter(|i| pinned_secs.iter().any(|(h, _)| h.contains(&format!("Big {i} ")))).collect();
    assert!(!kept.is_empty() && kept.len() < 4, "some fit, some are left out: {kept:?}");
    assert_eq!(pinned_secs.len(), kept.len());
    for (h, body) in &pinned_secs {
        assert_eq!(body.matches("fill").count(), 1000, "{h}: kept whole, never cut in half");
    }
    assert_eq!(e.app.brain_over(&e.ws).0.len(), 4 - kept.len(), "the left-out titles are counted");
    assert!(t.contains("BRIEF-ONE") && t.contains("RULE-ONE") && t.contains("TUNE-ONE"));
}

/// Personal lessons migrate as orchestrator-only, dev and business lessons as shared; the
/// worker filter gives only shared ones (remove the filter and this fails).
#[tokio::test]
async fn personal_lessons_are_orchestrator_only_and_workers_get_shared_only() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let e = env("visibility", json!({}));
    let c = central(&e).list();
    let vis = |t: &str| c.iter().find(|(_, n)| n.title == t).unwrap().1.visibility;
    assert_eq!(vis("Lessons about the user"), Visibility::Orchestrator);
    assert_eq!(vis("Dev lessons"), Visibility::Shared);
    assert_eq!(vis("Business lessons"), Visibility::Shared);
    let w = worker_central(&e);
    let all = text(&w);
    assert!(all.contains("DEV-LESSON") && all.contains("BIZ-LESSON"), "{all}");
    assert!(!all.contains("LESSON-ONE") && !all.contains("LESSON-TWO"), "personal lessons reached workers: {all}");
    // A pinned note with no visibility set is fail-closed.
    let mut n = pinned("Unmarked", Kind::Fact, "UNMARKED-BODY");
    n.visibility = Visibility::default();
    central(&e).write(&n).unwrap();
    assert!(!text(&worker_central(&e)).contains("UNMARKED-BODY"));
    // The worker's system prompt stays at parity.
    assert!(!e.app.worker_prompt(&e.ws).contains("DEV-LESSON"));
}

/// Migration must not recreate the folder of a workspace the user deleted.
#[tokio::test]
async fn migration_does_not_recreate_a_deleted_workspace_folder() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let root = std::env::temp_dir().join(format!("orch-brainc2-gone-{}", std::process::id()));
    let (ws, gone) = (root.join("ws").to_string_lossy().to_string(), root.join("gone").to_string_lossy().to_string());
    let e = env("gone", json!({"projects": {ws: {"rules": "R"}, gone.clone(): {"rules": "RULE-OF-A-DELETED-FOLDER", "brief": "B"}}}));
    assert!(!std::path::Path::new(&gone).exists(), "migration recreated {gone}");
    // Prompt building and the wrappers don't either.
    let _ = e.app.notes_sections(&gone);
    let _ = e.app.worker_prompt(&gone);
    e.app.save_notes(&gone, Some("x"), None);
    assert!(!std::path::Path::new(&gone).exists(), "a prompt or save recreated {gone}");
}

/// A saved secret in an old field migrates redacted, the field keeps its text, and the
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
        b.write(&pinned(&format!("Big {i}"), Kind::Fact, &format!("SECRET-BODY-{i} {}", "word ".repeat(1000)))).unwrap();
    }
    let heads = |e: &Env| e.app.store.lock().unwrap().needs.iter().filter(|n| n.kind == "heads_up" && n.title.contains("left out of the prompt")).cloned().collect::<Vec<_>>();
    for _ in 0..3 {
        let _ = e.app.housekeeping_text(&e.ws);
    }
    let h = heads(&e);
    assert_eq!(h.len(), 1, "one heads-up for the state, not one per turn: {h:?}");
    let all = format!("{} {} {}", h[0].title, h[0].tldr, h[0].details);
    assert!(all.contains("Big ") && !all.contains("SECRET-BODY") && !all.contains("word word"), "titles only: {all}");
    assert!(e.app.needs_json(&e.ws).to_string().contains("left out of the prompt"), "it is on the Needs list");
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
