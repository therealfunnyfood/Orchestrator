use super::*;
use crate::brain::{Kind, Note};

fn setup() -> (Arc<App>, String, String) {
    crate::app::v1_test_app()
}

fn brain(ws: &str) -> Brain {
    Brain::open(&Scope::Workspace(PathBuf::from(ws))).unwrap()
}

fn put(ws: &str, title: &str, body: &str) -> String {
    brain(ws).write(&Note { title: title.into(), kind: Kind::Fact, body: body.into(), source: "test".into(), ..Default::default() }).unwrap()
}

fn body(ws: &str, rel: &str) -> String {
    brain(ws).read(rel).unwrap().body
}

fn edit(rel: &str, to: &str) -> Value {
    json!({"op": "edit", "notes": [rel], "new_body": to, "reason": "tidier"})
}

fn propose(app: &App, orch: &str, items: Vec<Value>) -> Result<String, String> {
    app.brain_tidy_propose(orch, &json!({"items": items}))
}

fn card(app: &App) -> Need {
    app.store.lock().unwrap().needs.iter().find(|n| n.kind == "brain_tidy").cloned().expect("a tidy card")
}

fn hash_of(app: &App, i: usize) -> String {
    let h = card(app).brain_tidy["items"][i]["hash"].as_str().unwrap().to_string();
    h
}

/// What waits for the orchestrator (the test workspace is paused, so nothing starts a turn).
fn queued(app: &App, key: &str) -> Vec<String> {
    app.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| m.text.clone()).collect()).unwrap_or_default()
}

fn seal() -> crate::WindowSeal {
    crate::test_seal()
}

fn by() -> crate::api::By {
    crate::api::By::Window(seal())
}

#[tokio::test]
async fn nothing_changes_until_approve() {
    let (app, ws, orch) = setup();
    let a = put(&ws, "Alpha", "old a");
    propose(&app, &orch, vec![edit(&a, "new a")]).unwrap();
    assert_eq!(body(&ws, &a), "old a", "a proposal changes no note");
    let n = card(&app);
    assert_eq!((n.status.as_str(), n.kind.as_str()), ("open", "brain_tidy"));
    assert_eq!(n.brain_tidy["items"][0]["old"][0]["body"], "old a");
    assert_eq!(n.brain_tidy["items"][0]["new_body"], "new a");
}

#[tokio::test]
async fn only_ticked_items_are_applied_and_the_rest_are_remembered_as_declined() {
    let (app, ws, orch) = setup();
    let (a, b) = (put(&ws, "Alpha", "old a"), put(&ws, "Beta", "old b"));
    propose(&app, &orch, vec![edit(&a, "new a"), edit(&b, "new b")]).unwrap();
    let (ha, hb) = (hash_of(&app, 0), hash_of(&app, 1));
    app.brain_tidy_apply(&seal(), &card(&app).id, &[ha.clone()]).unwrap();
    assert_eq!((body(&ws, &a).as_str(), body(&ws, &b).as_str()), ("new a", "old b"));
    let st = app.store.lock().unwrap();
    assert!(st.brain_tidy_rejected.contains(&hb) && !st.brain_tidy_rejected.contains(&ha));
    assert_eq!(st.needs.iter().find(|n| n.kind == "brain_tidy").unwrap().status, "done");
}

#[tokio::test]
async fn a_rejected_item_is_not_proposed_again() {
    let (app, ws, orch) = setup();
    let (a, b) = (put(&ws, "Alpha", "old a"), put(&ws, "Beta", "old b"));
    propose(&app, &orch, vec![edit(&a, "new a"), edit(&b, "new b")]).unwrap();
    app.brain_tidy_apply(&seal(), &card(&app).id, &[hash_of(&app, 0)]).unwrap();
    let e = propose(&app, &orch, vec![edit(&b, "new b")]).unwrap_err();
    assert!(e.contains("already declined"), "{e}");
    // A different proposal for the same note is a new item.
    propose(&app, &orch, vec![edit(&b, "another idea")]).unwrap();
    // And a mixed proposal drops only the declined one.
    let (app, ws, orch) = setup();
    let (a, b) = (put(&ws, "Alpha", "old a"), put(&ws, "Beta", "old b"));
    propose(&app, &orch, vec![edit(&a, "new a")]).unwrap();
    app.brain_tidy_apply(&seal(), &card(&app).id, &[]).unwrap();
    let r = propose(&app, &orch, vec![edit(&a, "new a"), edit(&b, "new b")]).unwrap();
    assert!(r.contains("1 item(s)") && r.contains("1 left out"), "{r}");
}

#[tokio::test]
async fn dismissing_the_card_declines_everything_and_changes_nothing() {
    let (app, ws, orch) = setup();
    let a = put(&ws, "Alpha", "old a");
    propose(&app, &orch, vec![edit(&a, "new a")]).unwrap();
    let (id, h) = (card(&app).id, hash_of(&app, 0));
    app.need_user(&by(), "dismiss", &id, Some(&ws), &json!({})).unwrap();
    assert_eq!(body(&ws, &a), "old a");
    assert!(app.store.lock().unwrap().brain_tidy_rejected.contains(&h));
    assert_eq!(card(&app).status, "dismissed");
}

#[tokio::test]
async fn the_need_routes_never_apply_a_tidy() {
    let (app, ws, orch) = setup();
    let a = put(&ws, "Alpha", "old a");
    propose(&app, &orch, vec![edit(&a, "new a")]).unwrap();
    let id = card(&app).id;
    for action in ["answer", "done"] {
        let e = app.need_user(&by(), action, &id, Some(&ws), &json!({"answers": [{"selected": ["x"]}]})).unwrap_err();
        assert!(!e.is_empty());
    }
    assert!(app.need_answer_in(&by(), &id, Some(&ws), json!([])).unwrap_err().contains("desktop"));
    let view = json!({"id": id, "kind": "brain_tidy", "priority": "week", "source": orch});
    assert!(app.v1_need_check(&view).is_err(), "the phone can't touch a tidy card");
    assert_eq!(body(&ws, &a), "old a");
    assert_eq!(card(&app).status, "open");
}

#[tokio::test]
async fn an_item_that_is_not_on_the_card_is_refused_and_nothing_is_applied() {
    let (app, ws, orch) = setup();
    let a = put(&ws, "Alpha", "old a");
    propose(&app, &orch, vec![edit(&a, "new a")]).unwrap();
    let e = app.brain_tidy_apply(&seal(), &card(&app).id, &[hash_of(&app, 0), "deadbeef".into()]).unwrap_err();
    assert!(e.contains("isn't an item"), "{e}");
    assert_eq!((body(&ws, &a).as_str(), card(&app).status.as_str()), ("old a", "open"));
}

#[tokio::test]
async fn a_note_changed_since_the_proposal_fails_that_item_only() {
    let (app, ws, orch) = setup();
    let (a, b) = (put(&ws, "Alpha", "old a"), put(&ws, "Beta", "old b"));
    propose(&app, &orch, vec![edit(&a, "new a"), edit(&b, "new b")]).unwrap();
    put(&ws, "Alpha", "edited meanwhile");
    let e = app.brain_tidy_apply(&seal(), &card(&app).id, &[hash_of(&app, 0), hash_of(&app, 1)]).unwrap_err();
    assert!(e.contains("changed since") && e.contains("applied 1"), "{e}");
    assert_eq!((body(&ws, &a).as_str(), body(&ws, &b).as_str()), ("edited meanwhile", "new b"));
}

#[tokio::test]
async fn only_orchestrators_propose_and_only_for_a_brain_that_exists() {
    let (app, ws, orch) = setup();
    let a = put(&ws, "Alpha", "x");
    assert!(app.brain_tidy_propose("t1", &json!({"items": [edit(&a, "y")]})).is_err());
    assert!(propose(&app, &orch, vec![edit("facts/missing.md", "y")]).is_err());
    assert!(propose(&app, &orch, vec![edit("../../escape.md", "y")]).is_err());
    assert!(app.brain_tidy_propose(&orch, &json!({"items": [edit(&a, "y")], "extra": 1})).is_err());
    let cmd = app.command_key();
    let e = app.brain_tidy_propose(&cmd, &json!({"scope": "ws", "items": [edit(&a, "y")]}));
    assert!(e.is_err(), "the Command chat tidies the central Brain only");
    assert!(app.store.lock().unwrap().needs.iter().all(|n| n.kind != "brain_tidy"));
}

#[tokio::test]
async fn the_tick_starts_the_weekly_cycle_without_a_report_then_reports_when_due() {
    let (app, ws, orch) = setup();
    let gone = Note { title: "Gone".into(), kind: Kind::Fact, body: "x".into(), source: "t".into(), expires: Some("2020-01-01".into()), ..Default::default() };
    brain(&ws).write(&gone).unwrap();
    app.brain_tidy_tick();
    assert!(queued(&app, &orch).is_empty(), "first sight starts the cycle, no report");
    let key = format!("ws:{ws}");
    assert!(app.store.lock().unwrap().brain_tidy_last.contains_key(&key));
    app.store.lock().unwrap().brain_tidy_due.insert(key.clone());
    app.brain_tidy_tick();
    let msgs = queued(&app, &orch);
    assert!(msgs.iter().any(|t| t.contains("expired") && t.contains("brain_tidy_propose")), "{msgs:?}");
    app.brain_tidy_tick();
    assert_eq!(queued(&app, &orch).len(), msgs.len(), "one report, not one per tick");
    assert!(!app.store.lock().unwrap().brain_tidy_due.contains(&key), "due is cleared");
}

#[tokio::test]
async fn lists_and_state_carry_no_note_text_only_the_window_op_serves_the_diff() {
    let (app, ws, orch) = setup();
    let a = put(&ws, "Alpha", "OLDBODY-marker-1");
    propose(&app, &orch, vec![json!({"op": "edit", "notes": [a], "new_body": "NEWBODY-marker-2", "reason": "REASON-marker-3"})]).unwrap();
    let id = card(&app).id;
    let lists = [app.needs_json(&ws).to_string(), app.needs_all_json().to_string(), app.state_json_in(&ws).to_string()];
    for l in &lists {
        assert!(l.contains(&id), "the card is listed");
        for m in ["OLDBODY-marker-1", "NEWBODY-marker-2", "REASON-marker-3"] {
            assert!(!l.contains(m), "{m} leaked into a list that agents and phones can read");
        }
    }
    assert!(lists[0].contains("facts/alpha.md") && lists[0].contains("Alpha"), "paths and titles are listed");
    let d = app.brain_tidy_diff_json(&seal(), &id).unwrap().to_string();
    assert!(d.contains("OLDBODY-marker-1") && d.contains("NEWBODY-marker-2") && d.contains("REASON-marker-3"), "{d}");
    assert!(app.brain_tidy_diff_json(&seal(), "n999").is_err());
}

#[tokio::test]
async fn a_signing_phone_cannot_answer_dismiss_or_finish_a_tidy() {
    let (app, ws, orch) = setup();
    let a = put(&ws, "Alpha", "old a");
    propose(&app, &orch, vec![edit(&a, "new a")]).unwrap();
    let id = card(&app).id;
    // A real signed phone intent: it counts as "user" by name, so only is_window tells it from the window.
    use crate::app::pipeline_app::lock_tests::{consume, grant, pair};
    let ph = pair(&app, &ws, 7);
    let n0 = card(&app);
    let h0 = crate::phone::sha256_hex(&crate::api::intents::entry_text(&n0.title, &n0.tldr, &n0.why));
    let (g, _) = grant(&app, &ph, &ws, "need", crate::api::intents::need_parts(&id, "brain_tidy", &h0, "dismiss", ""));
    let phone = consume(&app, &g).unwrap_or_else(|_| panic!("a verified intent"));
    assert_eq!(phone.name(), "user", "a signed intent counts as the user by name: the check must use is_window");
    for action in ["dismiss", "answer", "done"] {
        assert!(app.need_user(&phone, action, &id, Some(&ws), &json!({})).is_err(), "{action}");
    }
    let (n, h) = (card(&app), hash_of(&app, 0));
    assert_eq!(n.status, "open");
    assert!(!app.store.lock().unwrap().brain_tidy_rejected.contains(&h), "a phone dismiss must not decline the items");
    // The v1 intent route refuses it too, with a correct entry hash (so only the kind refuses it).
    let v1 = app.v1_ws(&crate::app::orch_key(&ws)).expect("a v1 workspace");
    let text = crate::api::intents::entry_text(&n.title, &n.tldr, &n.why);
    for action in ["dismiss", "answer", "done"] {
        let e = app.v1_need_intent_check(&v1, &id, "brain_tidy", &crate::phone::sha256_hex(&text), action, None, None);
        assert!(e.is_err(), "{action}");
    }
}

fn make_over_budget(ws: &str) {
    for i in 0..4 {
        let n = Note { title: format!("Big {i}"), kind: Kind::Fact, pinned: true, body: "word ".repeat(1500), source: "test".into(), ..Default::default() };
        brain(ws).write(&n).unwrap();
    }
}

/// Reports sent so far: waiting in the queue or still in the inbox (a busy orchestrator keeps them there).
fn reports(app: &App, key: &str) -> usize {
    let inbox = app.inbox.lock().unwrap().get(key).map(|m| m.iter().filter(|(_, t)| t.contains("brain_tidy_propose")).count()).unwrap_or(0);
    inbox + queued(app, key).iter().filter(|t| t.contains("brain_tidy_propose")).count()
}

fn run_turn_and_tick(app: &Arc<App>, ws: &str) {
    let _ = app.housekeeping_text(ws);
    app.brain_tidy_tick();
}

/// Over budget with no proposal ever coming: one report, not one per turn (the 30 s tick used to
/// start a new turn forever). Same state after a turn stays quiet; a changed state reports again.
#[tokio::test]
async fn over_budget_reports_once_per_distinct_state_not_every_turn() {
    let (app, ws, orch) = setup();
    app.brain_tidy_tick(); // first sight: the weekly cycle starts
    make_over_budget(&ws);
    run_turn_and_tick(&app, &ws);
    let first = reports(&app, &orch);
    assert_eq!(first, 1, "the over-budget state reports once: {:?}", queued(&app, &orch));
    for _ in 0..3 {
        run_turn_and_tick(&app, &ws); // the orchestrator proposed nothing; another turn, another tick
    }
    assert_eq!(reports(&app, &orch), first, "no second report for the same over-budget state");
    // A changed state (one more pinned note too big to fit) is a new state.
    let n = Note { title: "Big 9".into(), kind: Kind::Fact, pinned: true, body: "word ".repeat(1500), source: "test".into(), ..Default::default() };
    brain(&ws).write(&n).unwrap();
    run_turn_and_tick(&app, &ws);
    assert_eq!(reports(&app, &orch), first + 1, "a new over-budget state reports again");
}

// ---------------------------------------------------------------- Brain v2 S5: pin card, lessons card, compress, gists, memory card

struct Env5 {
    app: Arc<App>,
    ws: String,
    root: PathBuf,
}

impl Drop for Env5 {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A development workspace whose project lessons are `lessons` (converted at start); the
/// central lesson fields are empty.
fn env5(name: &str, lessons: &str) -> Env5 {
    let root = std::env::temp_dir().join(format!("orch-s5-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "lessons_split": true, "lessons_scoped": true,
        "projects": {ws.clone(): {"lessons": lessons, "paused": true}}});
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    let app = App::new(crate::config::Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    Env5 { app, ws, root }
}

fn cards(app: &App, kind: &str) -> Vec<Need> {
    app.store.lock().unwrap().needs.iter().filter(|n| n.kind == kind && n.status == "open").cloned().collect()
}

fn lesson_rels(e: &Env5) -> Vec<(String, Note)> {
    brain(&e.ws).list().into_iter().filter(|(_, n)| brain::is_lesson(n)).collect()
}

fn rel_with(e: &Env5, body_part: &str) -> String {
    lesson_rels(e).into_iter().find(|(_, n)| n.body.contains(body_part)).map(|(r, _)| r).unwrap_or_else(|| panic!("no lesson with {body_part}"))
}

fn prompt(e: &Env5) -> String {
    e.app.notes_sections(&e.ws).iter().map(|(h, t)| format!("## {h}\n{t}\n")).collect()
}

fn card_items(n: &Need) -> Vec<String> {
    n.brain_tidy["items"].as_array().unwrap().iter().map(|i| i["notes"][0].as_str().unwrap().to_string()).collect()
}

fn hashes(n: &Need) -> Vec<String> {
    n.brain_tidy["items"].as_array().unwrap().iter().map(|i| i["hash"].as_str().unwrap().to_string()).collect()
}

fn serial() -> std::sync::MutexGuard<'static, ()> {
    crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

#[tokio::test]
async fn pin_card_raised_once_after_convert() {
    let _g = serial();
    let e = env5("pinonce", "Never force push to main\nUse tabs for the tables\nAlways run the tests first");
    e.app.brain_tidy_tick();
    e.app.brain_tidy_tick();
    let c = cards(&e.app, KIND);
    assert_eq!(c.len(), 1, "one pin card, raised once");
    assert_eq!((c[0].source.as_str(), card_items(&c[0]).len()), ("app", 2));
    assert!(c[0].brain_tidy["items"].as_array().unwrap().iter().all(|i| i["op"] == "pin"));
}

#[tokio::test]
async fn pin_card_not_raised_again_after_decline_or_reupgrade() {
    let _g = serial();
    let e = env5("pinagain", "Never force push to main\nUse tabs");
    e.app.brain_tidy_tick();
    let id = cards(&e.app, KIND)[0].id.clone();
    e.app.need_user(&by(), "dismiss", &id, None, &json!({})).unwrap();
    e.app.brain_tidy_tick();
    assert!(cards(&e.app, KIND).is_empty(), "declined: not raised again");
    {
        let mut st = e.app.store.lock().unwrap();
        st.notes_mut(&e.ws).lessons = "Never force push to main\nUse tabs\nYou must sign commits".into();
        st.save();
    }
    e.app.brain_convert(Some(&e.ws));
    assert!(lesson_rels(&e).iter().any(|(_, n)| n.body.contains("must sign")), "the re-upgrade converted the new line");
    e.app.brain_tidy_tick();
    assert!(cards(&e.app, KIND).is_empty(), "a re-upgrade raises no second pin card");
}

#[tokio::test]
async fn pin_card_candidates_are_hard_rule_lessons_max_10_per_card() {
    let _g = serial();
    let mut lines: Vec<String> = (0..13).map(|i| format!("Rule {i:02}: never do thing {i}")).collect();
    lines.extend((0..3).map(|i| format!("Plain {i}: tabs are nice {i}")));
    let e = env5("pinmax", &lines.join("\n"));
    e.app.brain_tidy_tick();
    let c = &cards(&e.app, KIND)[0];
    let items = card_items(c);
    assert_eq!(items.len(), tidy::PIN_CARD_MAX);
    assert!(c.tldr.contains("3 more matched"), "{}", c.tldr);
    let all = lesson_rels(&e);
    for r in &items {
        let n = &all.iter().find(|(x, _)| x == r).unwrap().1;
        assert!(n.body.contains("never") && !n.pinned, "{r}: {n:?}");
    }
}

#[tokio::test]
async fn pin_needs_approval() {
    let _g = serial();
    let e = env5("pinappr", "Never force push to main\nAlways run the tests first");
    e.app.brain_tidy_tick();
    assert!(lesson_rels(&e).iter().all(|(_, n)| !n.pinned), "raising the card pins nothing");
    let c = &cards(&e.app, KIND)[0];
    let (h, r) = (hashes(c)[0].clone(), card_items(c)[0].clone());
    e.app.brain_tidy_apply(&seal(), &c.id, &[h]).unwrap();
    let all = lesson_rels(&e);
    assert!(all.iter().find(|(x, _)| *x == r).unwrap().1.pinned, "the ticked one is pinned");
    assert_eq!(all.iter().filter(|(_, n)| n.pinned).count(), 1, "only the ticked one");
}

#[tokio::test]
async fn rule_words_shared_by_pin_and_compress_checks() {
    let _g = serial();
    let e = env5("rulewords", "Force push is banned on main\nDo not commit the env file\nDon't kill by name\nTabs are nice");
    e.app.brain_tidy_tick();
    let picked = card_items(&cards(&e.app, KIND)[0]);
    let all = lesson_rels(&e);
    for w in ["banned", "Do not", "Don't"] {
        let r = rel_with(&e, w);
        assert!(picked.contains(&r), "{w}: the pin card picks it");
        let gist = Item { op: "gist".into(), notes: vec![r.clone()], new_body: Some("short".into()), reason: "r".into(), ..Default::default() };
        assert!(gist.compress_check(&all).is_err(), "{w}: never gisted");
        let tight = Item { op: "tighten".into(), notes: vec![r.clone()], new_body: Some("shorter text".into()), reason: "r".into(), ..Default::default() };
        assert!(tight.compress_check(&all).unwrap_err().contains("drops a rule sentence"), "{w}: a tighten can't drop it");
    }
    assert!(!picked.contains(&rel_with(&e, "Tabs")));
}

#[tokio::test]
async fn over_threshold_raises_merge_card_and_prompt_unchanged() {
    let _g = serial();
    let e = env5("over", "");
    let b = brain(&e.ws);
    let filler = "word ".repeat(220);
    for i in 0..30 {
        b.write(&Note { title: format!("Deploy checklist {i}"), kind: Kind::Gotcha, tags: vec!["lesson".into(), "lesson-project".into()],
            body: format!("BODY-{i:02} {filler}"), source: "t".into(), ..Default::default() }).unwrap();
    }
    let before = e.app.notes_sections(&e.ws);
    e.app.brain_over_check(&e.ws);
    let c = cards(&e.app, "heads_up");
    let card = c.iter().find(|n| n.brain_tidy["lessons_over"] == json!(true)).expect("the lessons card");
    assert!(card.details.contains("look alike") && card.details.contains("deploy-checklist"), "{}", card.details);
    assert!(tidy::view_json(&card.brain_tidy)["lessons_over"] == json!(true), "the window sees it");
    let after = e.app.notes_sections(&e.ws);
    assert_eq!(before, after, "the card changes nothing in the prompt");
    let t = prompt(&e);
    for i in 0..30 {
        assert_eq!(t.matches(&format!("BODY-{i:02} {filler}").trim_end().to_string()).count(), 1, "lesson {i} in full");
    }
    e.app.brain_over_check(&e.ws);
    assert_eq!(cards(&e.app, "heads_up").iter().filter(|n| n.brain_tidy["lessons_over"] == json!(true)).count(), 1, "one per state");
}

/// Approve `items` on a compress card through the real path (run, propose, window apply).
fn compress(e: &Env5, items: Value) -> Need {
    let run = tidy::compress_begin(&tidy_key(&e.ws, "ws")).expect("a run");
    e.app.brain_compress_propose("test", &e.ws, "ws", &json!({"items": items})).unwrap();
    drop(run);
    let c = cards(&e.app, KIND).into_iter().find(|n| n.brain_tidy["compress"] == json!(true)).unwrap();
    e.app.brain_tidy_apply(&seal(), &c.id, &hashes(&c)).unwrap();
    e.app.need_get(&c.id).unwrap()
}

#[tokio::test]
async fn gist_renders_title_and_gist_full_text_found_by_search() {
    let _g = serial();
    let e = env5("gistr", "Colour notes: the palette uses ZEBRAWORD tones and a long story");
    let r = rel_with(&e, "ZEBRAWORD");
    compress(&e, json!([{"op": "gist", "notes": [r], "new_body": "palette tones", "reason": "shorter"}]));
    let t = prompt(&e);
    assert!(t.contains(&format!(": palette tones [{r}]")), "{t}");
    assert!(!t.contains("ZEBRAWORD"), "the prompt shows the gist, not the body");
    assert_eq!(brain(&e.ws).read(&r).unwrap().body.contains("ZEBRAWORD"), true, "the full text stays in the note");
    assert!(brain(&e.ws).search("ZEBRAWORD", 5).iter().any(|h| h.rel == r), "and search finds it");
}

#[tokio::test]
async fn gist_dropped_when_note_edited_after_approval() {
    let _g = serial();
    let e = env5("gistedit", "Colour notes: the palette uses ZEBRAWORD tones");
    let r = rel_with(&e, "ZEBRAWORD");
    compress(&e, json!([{"op": "gist", "notes": [r], "new_body": "palette tones", "reason": "shorter"}]));
    assert!(!prompt(&e).contains("ZEBRAWORD"));
    let b = brain(&e.ws);
    let mut n = b.read(&r).unwrap();
    n.body = format!("{} EDITED", n.body);
    b.write(&n).unwrap();
    let t = prompt(&e);
    assert!(t.contains("ZEBRAWORD tones EDITED") && !t.contains("palette tones ["), "an edit drops the gist: {t}");
}

#[tokio::test]
async fn brain_write_cannot_set_gist() {
    let _g = serial();
    let e = env5("gistfm", "");
    let orch = orch_key(&e.ws);
    let via_tool = e.app.brain_write_agent(&orch, &json!({"scope": "ws", "title": "Tool lesson", "type": "gotcha", "tags": ["lesson-project"],
        "body": "TOOLBODY full text here", "gist": "TOOLGIST"}));
    if via_tool.is_ok() {
        assert!(prompt(&e).contains("TOOLBODY full text here"), "brain_write's gist is ignored");
    }
    let file = brain(&e.ws).root().join("gotchas").join("hand-lesson.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "---\ntitle: Hand lesson\ntype: gotcha\ntags: [\"lesson\", \"lesson-project\"]\ngist: HANDGIST\n---\nHANDBODY full text here").unwrap();
    let t = prompt(&e);
    assert!(t.contains("HANDBODY full text here"), "a hand-edited gist: field never reaches the prompt: {t}");
    assert!(!t.contains("HANDGIST") && !t.contains("TOOLGIST"));
    assert!(e.app.store.lock().unwrap().approved_gists.is_empty(), "only an approved apply writes a gist");
}

#[tokio::test]
async fn compress_undo_restores_originals() {
    let _g = serial();
    let e = env5("cundo", "Alpha lesson: ALPHABODY with a long story\nGamma lesson: GAMMABODY obsolete\nColour lesson: ZEBRAWORD palette");
    let (a, g, z) = (rel_with(&e, "ALPHABODY"), rel_with(&e, "GAMMABODY"), rel_with(&e, "ZEBRAWORD"));
    let n = compress(&e, json!([
        {"op": "tighten", "notes": [a], "new_body": "ALPHA short", "reason": "shorter"},
        {"op": "archive", "notes": [g], "reason": "obsolete"},
        {"op": "gist", "notes": [z], "new_body": "palette", "reason": "shorter"}]));
    assert!(tidy::view_json(&n.brain_tidy)["undo"] == json!(true), "the applied card offers Undo");
    let b = brain(&e.ws);
    assert_eq!(b.read(&a).unwrap().body, "ALPHA short");
    assert!(b.read(&g).is_err() && !prompt(&e).contains("ZEBRAWORD"));
    e.app.brain_tidy_undo(&seal(), &n.id).unwrap();
    assert!(b.read(&a).unwrap().body.contains("ALPHABODY") && b.read(&g).unwrap().body.contains("GAMMABODY"), "the originals are back");
    assert!(prompt(&e).contains("ZEBRAWORD") && e.app.store.lock().unwrap().approved_gists.is_empty(), "the card's gist is cleared");
    assert!(tidy::view_json(&e.app.need_get(&n.id).unwrap().brain_tidy)["undo"] == json!(false));
    assert!(e.app.brain_tidy_undo(&seal(), &n.id).is_ok(), "a second undo finds nothing left (each item once)");
    assert!(std::fs::read_dir(e.root.join("brain-snapshots")).map(|d| d.count()).unwrap_or(0) > 0, "a snapshot before apply and undo");
}

/// A scratch Claude Code config folder for this thread, with `files` in the workspace's memory folder.
fn claude_cfg(e: &Env5, files: &[(&str, &str)]) -> PathBuf {
    let cfg = e.root.join("claude-cfg");
    let name: String = e.ws.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let mem = cfg.join("projects").join(name).join("memory");
    std::fs::create_dir_all(&mem).unwrap();
    for (f, t) in files {
        std::fs::write(mem.join(f), t).unwrap();
    }
    crate::config::TEST_CLAUDE_DIR.with(|d| *d.borrow_mut() = Some(cfg.clone()));
    cfg
}

#[tokio::test]
async fn memory_import_card_reads_nothing_before_import() {
    let _g = serial();
    let e = env5("memcard", "");
    claude_cfg(&e, &[("feedback.md", "---\nname: Feedback rule\n---\nMEMCONTENT-XYZ")]);
    e.app.brain_tidy_tick();
    e.app.brain_tidy_tick();
    let c = cards(&e.app, MEMORY_KIND);
    assert_eq!(c.len(), 1, "one card per start");
    let shown = serde_json::to_string(&c[0]).unwrap();
    assert!(!shown.contains("MEMCONTENT") && !shown.contains("Feedback rule") && !shown.contains("feedback.md"), "the card names no file and no text");
    assert!(brain(&e.ws).list().iter().all(|(_, n)| !n.body.contains("MEMCONTENT")), "nothing imported before the answer");
    assert!(e.app.settings.read().unwrap().claude_memory.is_empty(), "no answer recorded");
    e.app.memory_card(&seal(), &c[0].id, "later").unwrap();
    e.app.brain_tidy_tick();
    assert!(cards(&e.app, MEMORY_KIND).is_empty(), "Not now: back next start, not next tick");
    crate::config::TEST_CLAUDE_DIR.with(|d| *d.borrow_mut() = None);
}

#[tokio::test]
async fn memory_import_goes_through_dedupe() {
    let _g = serial();
    let e = env5("memimp", "");
    // An unpinned lesson: the kind of note an import may update (a pinned or project note isn't: see below).
    brain(&e.ws).write(&Note { title: "Deploy rules".into(), kind: Kind::Gotcha, tags: vec!["lesson".into(), "lesson-project".into()], body: "OLD deploy text".into(), source: "test".into(), ..Default::default() }).unwrap();
    claude_cfg(&e, &[("deploy.md", "---\nname: Deploy rules\ndescription: x\n---\nNEW deploy text"),
        ("style.md", "# Style notes\nUse short words"), ("MEMORY.md", "- [Deploy](deploy.md)")]);
    e.app.brain_tidy_tick();
    let id = cards(&e.app, MEMORY_KIND)[0].id.clone();
    let msg = e.app.memory_card(&seal(), &id, "import").unwrap();
    assert!(msg.contains("1 new") && msg.contains("updated 1"), "{msg}");
    let all = brain(&e.ws).list();
    let deploy: Vec<&Note> = all.iter().map(|(_, n)| n).filter(|n| n.title == "Deploy rules").collect();
    assert_eq!(deploy.len(), 1, "the same title updates the note, no second copy");
    assert!(deploy[0].body == "NEW deploy text" && deploy[0].tags.contains(&IMPORTED_TAG.to_string()));
    let style = all.iter().map(|(_, n)| n).find(|n| n.title == "Style notes").expect("a new note");
    assert!(!style.pinned && style.tags == vec![IMPORTED_TAG.to_string()]);
    assert!(all.iter().all(|(_, n)| !n.body.contains("[Deploy](deploy.md)")), "the MEMORY.md index isn't imported");
    let arch = std::fs::read_dir(brain(&e.ws).root().join("archive")).unwrap().flatten().map(|f| std::fs::read_to_string(f.path()).unwrap()).collect::<String>();
    assert!(arch.contains("OLD deploy text"), "the old body went to archive/");
    assert_eq!(e.app.settings.read().unwrap().claude_memory.get(&e.ws).map(String::as_str), Some("off"), "then auto-memory turns off here");
    crate::config::TEST_CLAUDE_DIR.with(|d| *d.borrow_mut() = None);
}

/// Review MED-1: an import never updates a pinned note or the brief, rules or tuning note (a
/// collision with one is skipped and listed); it updates only unpinned lessons or earlier imports.
#[tokio::test]
async fn memory_import_never_overwrites_pinned_or_whole_notes() {
    let _g = serial();
    let e = env5("memwhole", "");
    let b = brain(&e.ws);
    let rules = b.write(&Note { title: "Project rules".into(), kind: Kind::Rule, pinned: true, body: "RULE-ONE never force push".into(), source: "test".into(), ..Default::default() }).unwrap();
    let pin = b.write(&Note { title: "Deploy pinned".into(), kind: Kind::Fact, pinned: true, body: "PINNED deploy".into(), source: "test".into(), ..Default::default() }).unwrap();
    let plain = put(&e.ws, "Plain fact", "PLAIN fact body");
    // A pinned lesson: a lesson, so only the pinned check keeps it from being updated.
    let pl = b.write(&Note { title: "Pinned lesson".into(), kind: Kind::Gotcha, tags: vec!["lesson".into(), "lesson-project".into()], pinned: true, body: "PINNED lesson body".into(), source: "test".into(), ..Default::default() }).unwrap();
    claude_cfg(&e, &[("rules.md", "---\nname: Project rules\n---\nMEM rules text"), ("pin.md", "---\nname: Deploy pinned\n---\nMEM pinned text"),
        ("plain.md", "---\nname: Plain fact\n---\nMEM plain text"), ("pl.md", "---\nname: Pinned lesson\n---\nMEM pinned lesson text")]);
    e.app.brain_tidy_tick();
    let id = cards(&e.app, MEMORY_KIND)[0].id.clone();
    let msg = e.app.memory_card(&seal(), &id, "import").unwrap();
    let b = brain(&e.ws);
    assert_eq!(b.read(&rules).unwrap().body, "RULE-ONE never force push", "the pinned rules note is untouched: {msg}");
    assert_eq!(b.read(&pin).unwrap().body, "PINNED deploy", "a pinned note is untouched");
    assert_eq!(b.read(&plain).unwrap().body, "PLAIN fact body", "a note that is neither a lesson nor an import is untouched");
    assert_eq!(b.read(&pl).unwrap().body, "PINNED lesson body", "a pinned lesson is untouched");
    assert!(b.list().iter().all(|(_, n)| !n.body.starts_with("MEM ")), "a colliding title is skipped, not written beside it");
    assert!(msg.contains("skipped 4") && msg.contains("rules.md") && msg.contains("pl.md"), "the skips are listed: {msg}");
    crate::config::TEST_CLAUDE_DIR.with(|d| *d.borrow_mut() = None);
}
