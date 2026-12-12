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
        let n = Note { title: format!("Big {i}"), kind: Kind::Fact, pinned: true, body: "word ".repeat(1000), source: "test".into(), ..Default::default() };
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
    let n = Note { title: "Big 9".into(), kind: Kind::Fact, pinned: true, body: "word ".repeat(1000), source: "test".into(), ..Default::default() };
    brain(&ws).write(&n).unwrap();
    run_turn_and_tick(&app, &ws);
    assert_eq!(reports(&app, &orch), first + 1, "a new over-budget state reports again");
}
