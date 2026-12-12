//! The tests the Needs you spec asks for, on a real App.

use super::*;
use crate::config::Paths;

/// A real App on a paused temp business workspace (plus a development one): messages
/// to agents wait in app.queues, so no CLI turn starts.
fn app(name: &str) -> (Arc<App>, String, String) {
    let root = std::env::temp_dir().join(format!("orch-needs-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mk = |n: &str| {
        let p = root.join(n);
        std::fs::create_dir_all(&p).unwrap();
        p.to_string_lossy().to_string()
    };
    let (ws, dev) = (mk("biz"), mk("dev"));
    let state = json!({
        "workspace": ws, "open_workspaces": [ws, dev],
        "projects": {ws.clone(): {"kind": "business", "paused": true}, dev.clone(): {}},
    });
    std::fs::write(root.join("state.json"), state.to_string()).unwrap();
    // An installed app has both files (state.json alone is a lost settings.json, a heads-up).
    std::fs::write(root.join("settings.json"), "{}").unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    (app, ws, dev)
}

/// Everything waiting for the agent behind `key` (its queue and its inbox).
fn told(app: &App, key: &str) -> String {
    let q: Vec<String> = app.queues.lock().unwrap().get(key).map(|q| q.iter().map(|m| m.text.clone()).collect()).unwrap_or_default();
    let i: Vec<String> = app.inbox.lock().unwrap().get(key).map(|m| m.iter().map(|(_, t)| t.clone()).collect()).unwrap_or_default();
    format!("{}\n{}", q.join("\n"), i.join("\n"))
}

fn action_args() -> Value {
    json!({"goal": "Make the itch.io account", "tldr": "Make your itch.io account", "why": "the game page needs it",
        "minutes": 10, "priority": "urgent", "done_when": "You see your dashboard",
        "steps": [{"do": "Open itch.io/register", "expect": "A sign-up form"}, {"do": "Pick a username", "expect": "It's accepted", "user_types_this": true}]})
}

fn id_of(out: &str) -> String {
    out.split_whitespace().nth(1).unwrap().to_string()
}

async fn settle() {
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test]
async fn a_timed_out_question_stays_open_with_its_default_and_a_late_answer_reaches_the_agent() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("timeout");
    let k = orch_key(&ws);
    let q = json!([{"question": "Which board?", "options": [{"label": "Cats"}, {"label": "Mugs (Recommended)"}]}]);
    let (a, k2, q2) = (app.clone(), k.clone(), q.clone());
    let h = tokio::spawn(async move { a.ask_user(&k2, q2).await });
    settle().await;
    let open = app.needs_of(&ws).open;
    assert_eq!(open.len(), 1);
    assert!(open[0].waiting && !open[0].timed_out && open[0].kind == "question");
    assert!(open[0].msg_ts > 0.0, "jump to chat");
    // The agent stops waiting (the 1 h tool timeout, or its turn was stopped).
    h.abort();
    settle().await;
    let v = app.needs_of(&ws).open.into_iter().next().expect("still open");
    assert!(v.timed_out && !v.waiting);
    assert_eq!(v.default_answer, "Mugs");
    assert!(std::fs::read_to_string(std::path::Path::new(&ws).join(needs::MIRROR)).unwrap().contains("Went ahead with: Mugs"));
    // Answering it now sends the agent the change.
    app.need_answer(&crate::api::By::window_for_test(), &v.id, json!([{"selected": ["Cats"]}])).unwrap();
    assert!(app.needs_of(&ws).open.is_empty());
    let t = told(&app, &k);
    assert!(t.contains("[late answer from the user]") && t.contains("\"Mugs\"") && t.contains("A: Cats"), "{t}");
    // A permission prompt that expires just closes.
    let (a, k2) = (app.clone(), k.clone());
    let h = tokio::spawn(async move {
        a.ask_user_with(&k2, json!([{"question": "Allow Bash?", "options": [{"label": "Allow"}, {"label": "Deny"}]}]), json!({"permission": {"tool": "Bash"}})).await
    });
    settle().await;
    assert_eq!(app.needs_of(&ws).open.len(), 1);
    h.abort();
    settle().await;
    assert!(app.needs_of(&ws).open.is_empty(), "permission prompts close when they expire");
}

#[tokio::test]
async fn a_live_answer_closes_the_question() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("live");
    let k = orch_key(&ws);
    let (a, k2) = (app.clone(), k.clone());
    let h = tokio::spawn(async move { a.ask_user(&k2, json!([{"question": "Go?", "options": [{"label": "Yes"}, {"label": "No"}]}])).await });
    settle().await;
    let id = app.needs_of(&ws).open[0].id.clone();
    app.need_user(&crate::api::By::window_for_test(), "answer", &id, None, &json!({"answers": [{"selected": ["Yes"]}]})).unwrap();
    let got = h.await.unwrap().unwrap();
    assert_eq!(got[0]["selected"][0], "Yes");
    let n = app.needs_of(&ws);
    assert!(n.open.is_empty());
    assert_eq!(n.done_today[0].answer, "Q: Go?\nA: Yes");
}

#[tokio::test]
async fn a_queue_item_appears_once_and_goes_when_decided() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("queue");
    let k = orch_key(&ws);
    let base = json!({"type": "post_pin", "line": "C", "summary": "Pin the cat mug", "payload": "board: cats", "risk": "low"});
    let mut missing = base.clone();
    missing["tldr"] = json!("Pin it");
    assert!(app.queue_add(&k, &missing, vec![]).unwrap_err().contains("required"));
    let mut ok = base.clone();
    ok["tldr"] = json!("Pin the cat mug to Cats");
    ok["recommend"] = json!("approve");
    ok["why"] = json!("cats pins sold 3 mugs last week");
    let qid = id_of(&app.queue_add(&k, &ok, vec![]).unwrap());
    let item = app.store.lock().unwrap().queue.iter().find(|i| i.id == qid).cloned().unwrap();
    assert_eq!(item.hash_v, 4);
    let open = app.needs_of(&ws).open;
    assert_eq!(open.iter().filter(|v| v.queue_item == qid).count(), 1, "once");
    assert_eq!(open[0].id, format!("queue:{qid}"));
    assert_eq!(open[0].queue["payload_hash"], json!(crate::queue::content_hash(&item)));
    assert!(app.need_user(&crate::api::By::window_for_test(), "dismiss", &open[0].id, None, &json!({})).is_err(), "decisions are decided, not dismissed");
    // Decided in the Queue tab (or from Needs you: both go through queue_decide).
    app.queue_decide(&qid, "reject", "off-brand", None, false, &crate::api::By::window_for_test(), None).unwrap();
    let n = app.needs_of(&ws);
    assert!(n.open.is_empty(), "gone once decided");
    assert_eq!(n.done_today[0].note, "rejected");
    // A manual task: a decision first, then (approved) a task the user marks done here.
    let mut manual = ok.clone();
    manual["who_executes"] = json!("user");
    assert!(app.queue_add(&k, &manual, vec![]).unwrap_err().contains("step-by-step plan"));
    manual["steps"] = json!([{"do": "Open Pinterest", "expect": "Your boards"}]);
    manual["done_when"] = json!("The pin is on Cats");
    let mid = id_of(&app.queue_add(&k, &manual, vec![]).unwrap());
    let h = app.store.lock().unwrap().queue.iter().find(|i| i.id == mid).map(crate::queue::content_hash).unwrap();
    app.queue_decide(&mid, "approve", "", None, false, &crate::api::By::window_for_test(), Some(&h)).unwrap();
    let open = app.needs_of(&ws).open;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, format!("manual:{mid}"));
    assert_eq!(open[0].kind, "manual");
    assert_eq!(open[0].plan.as_ref().unwrap().steps.len(), 1);
    app.need_user(&crate::api::By::window_for_test(), "done", &format!("manual:{mid}"), Some(&ws), &json!({})).unwrap();
    assert!(app.needs_of(&ws).open.is_empty());
    assert_eq!(app.store.lock().unwrap().queue.iter().find(|i| i.id == mid).unwrap().status, "done");
}

#[tokio::test]
async fn an_action_done_in_the_panel_tells_the_agent_and_the_mirror_follows() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, dev) = app("action");
    let k = orch_key(&ws);
    let mirror = std::path::Path::new(&ws).join(needs::MIRROR);
    let id = id_of(&app.need_action(&k, &action_args()).unwrap());
    let text = std::fs::read_to_string(&mirror).unwrap();
    assert!(text.contains("**Make your itch.io account** (to do, about 10 min)"), "{text}");
    let v = app.needs_of(&ws).open[0].clone();
    assert!(v.msg_ts > 0.0 && v.priority == "urgent" && v.plan.is_some());
    // A stuck note reaches the agent with the step; the entry stays open.
    app.need_user(&crate::api::By::window_for_test(), "stuck", &id, Some(&ws), &json!({"step": 1, "note": "the name is taken"})).unwrap();
    assert_eq!(app.needs_of(&ws).open[0].step, 1);
    let t = told(&app, &k);
    assert!(t.contains("step 2 of 2") && t.contains("the name is taken"), "{t}");
    // A workspace that isn't the entry's is refused.
    assert!(app.need_user(&crate::api::By::window_for_test(), "done", &id, Some(&dev), &json!({})).is_err());
    app.need_user(&crate::api::By::window_for_test(), "done", &id, Some(&ws), &json!({})).unwrap();
    let t = told(&app, &k);
    assert!(t.contains("[done by the user]"), "{t}");
    let text = std::fs::read_to_string(&mirror).unwrap();
    assert!(text.contains("Nothing is waiting on you.") && text.contains("## Done today\n\n- [x] **Make your itch.io account**"), "{text}");
    assert!(std::fs::metadata(&mirror).unwrap().permissions().readonly(), "read-only");
    // Development workspaces get no stray file.
    app.need_action(&orch_key(&dev), &action_args()).unwrap();
    assert!(!std::path::Path::new(&dev).join(needs::MIRROR).exists());
    assert_eq!(app.needs_counts(&dev), (1, 1));
    assert_eq!(app.needs_all_json()["count"], 1);
}

#[tokio::test]
async fn snooze_hides_an_entry_until_its_time() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("snooze");
    let k = orch_key(&ws);
    let id = app.need_heads_up(&k, "Your Etsy shop renews tomorrow", &json!({}), 0.0);
    app.need_user(&crate::api::By::window_for_test(), "snooze", &id, None, &json!({"until": "1h"})).unwrap();
    let n = app.needs_of(&ws);
    assert!(n.open.is_empty() && n.snoozed.len() == 1 && n.snoozed[0].snoozed_until > now() + 3000.0);
    assert!(app.need_user(&crate::api::By::window_for_test(), "snooze", &id, None, &json!({"until": "soon"})).is_err());
    // Time passes.
    app.store.lock().unwrap().need_marks.get_mut(&id).unwrap().snooze_until = now() - 1.0;
    app.needs_tick();
    assert_eq!(app.needs_of(&ws).open.len(), 1);
    assert_eq!(app.store.lock().unwrap().need_marks[&id].snooze_until, 0.0);
    // Pins put an entry in Today first.
    let a2 = app.need_heads_up(&k, "Second", &json!({}), 0.0);
    app.need_user(&crate::api::By::window_for_test(), "pin", &a2, None, &json!({"pin": 1})).unwrap();
    assert_eq!(app.needs_of(&ws).today[0], a2);
}

#[tokio::test]
async fn an_agent_dismissal_records_its_reason() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("dismiss");
    let k = orch_key(&ws);
    let id = id_of(&app.need_action(&k, &action_args()).unwrap());
    assert!(app.need_dismiss_agent("some-thread", &id, "nope").is_err(), "not a thread's to dismiss");
    assert!(app.need_dismiss_agent(&k, &id, " ").is_err(), "a reason is required");
    app.need_dismiss_agent(&k, &id, "the account already exists").unwrap();
    let n = app.needs_of(&ws);
    assert!(n.open.is_empty());
    let d = &n.done_today[0];
    assert_eq!((d.status.as_str(), d.closed_by.as_str(), d.note.as_str()), ("dismissed", "agent", "the account already exists"));
    assert!(std::fs::read_to_string(std::path::Path::new(&ws).join(needs::MIRROR)).unwrap().contains("(the account already exists)"));
    let listed = app.need_list(&k, None).unwrap();
    assert!(listed.contains("the account already exists"), "{listed}");
    // The orchestrator's Today picks; threads can't set them.
    let b = app.need_heads_up(&k, "Read the new terms", &json!({}), 0.0);
    app.need_list(&k, Some(vec![b.clone()])).unwrap();
    assert!(app.needs_of(&ws).open[0].agent_today);
    assert!(app.need_list("some-thread", Some(vec![b])).is_err());
}

#[tokio::test]
async fn after_a_restart_open_questions_count_as_timed_out() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("restart");
    let k = orch_key(&ws);
    // An entry whose question id the app doesn't know (as after a restart).
    app.need_question(&k, "q-gone", &json!([{"question": "Price?", "options": [{"label": "$16 (Recommended)"}, {"label": "$18"}]}]), false, 0.0);
    let v = app.needs_of(&ws).open[0].clone();
    assert!(v.timed_out && !v.waiting && v.default_answer == "$16");
    app.need_answer(&crate::api::By::window_for_test(), &v.id, json!([{"selected": ["$18"]}])).unwrap();
    assert!(told(&app, &k).contains("[late answer from the user]"));
}

#[test]
fn money_kinds_commands_and_secrets_are_careful() {
    for k in ["pay", "payment", "buy_domain", "purchase", "ad_spend", "refund", "subscription", "ad", "run ads", "advert-boost", "Pay-Invoice"] {
        assert!(money_kind(k), "{k}");
    }
    for k in ["add", "read", "address", "post", "email", "upload_file", "readme"] {
        assert!(!money_kind(k), "{k}");
    }
    let mut i = crate::queue::QueueItem { kind: "post".into(), risk: "low".into(), ..Default::default() };
    assert!(!careful(&i));
    i.command = "curl https://example.com".into();
    assert!(careful(&i), "a command");
    i.command.clear();
    i.secrets = vec!["SHOP_KEY".into()];
    assert!(careful(&i), "secrets");
}

#[tokio::test]
async fn an_agent_cant_dismiss_a_message_request() {
    let (app, ws, _) = app("nodismissmsg");
    let k = orch_key(&ws);
    let id = app.need_add(Need { workspace: ws.clone(), kind: "message".into(), title: "Send?".into(), source: k.clone(), ..Default::default() });
    let e = app.need_dismiss_agent(&k, &id, "never mind").unwrap_err();
    assert!(e.contains("can't dismiss"), "{e}");
}

// ---- the API's needs_you / needs_you_changed events ----

/// A heads-up in `ws` with this priority and one-line text.
fn heads_up(app: &App, ws: &str, priority: &str, tldr: &str) -> String {
    app.need_add(Need { workspace: ws.into(), kind: "heads_up".into(), title: tldr.into(), tldr: tldr.into(), priority: priority.into(), source: orch_key(ws), ..Default::default() })
}

/// The business-kind hub events for `ws` since the last drain.
fn drain(rx: &mut tokio::sync::broadcast::Receiver<String>, ws: &str) -> Vec<Value> {
    let mut v = vec![];
    while let Ok(l) = rx.try_recv() {
        if let Ok(e) = serde_json::from_str::<Value>(&l) {
            if e["kind"] == "business" && e["ws"] == orch_key(ws).as_str() {
                v.push(e);
            }
        }
    }
    v
}

/// Whether a "Needs you now" notification with this text went out (toast or phone push).
fn notified(text: &str) -> bool {
    crate::notify::recorded().iter().any(|(_, t, b)| t.contains("Needs you now") && b.contains(text))
}

/// A development workspace gets both events; a non-urgent entry is announced with its
/// priority; an entry is announced once (not again on the next change); no notification.
/// Mutations killed: the business-only gate back on the events, the urgent-only filter
/// back on needs_you, no dedupe.
#[tokio::test]
async fn every_workspace_kind_gets_the_events_once_per_entry_with_its_priority() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, _, dev) = app("ev-dev");
    let mut rx = app.hub.subscribe_all();
    let first = heads_up(&app, &dev, "week", "EV-DEV-WEEK renew the domain");
    let evs = drain(&mut rx, &dev);
    let changed: Vec<&Value> = evs.iter().filter(|e| e["event"] == "needs_you_changed").collect();
    assert!(!changed.is_empty() && changed.last().unwrap()["count"] == 1 && changed.last().unwrap()["urgent"] == 0, "{evs:?}");
    let ny: Vec<&Value> = evs.iter().filter(|e| e["event"] == "needs_you").collect();
    assert_eq!(ny.len(), 1, "{evs:?}");
    assert_eq!((ny[0]["ref"].as_str(), ny[0]["priority"].as_str(), ny[0]["entry_kind"].as_str(), ny[0]["text"].as_str()),
        (Some(first.as_str()), Some("week"), Some("heads_up"), Some("EV-DEV-WEEK renew the domain")));
    assert_eq!((ny[0]["push"].as_str(), ny[0]["level_hint"].as_str()), (Some("needs_you"), Some("normal")));
    // The next change announces only the new entry.
    let second = heads_up(&app, &dev, "urgent", "EV-DEV-URGENT server down");
    app.needs_changed(&dev);
    let evs = drain(&mut rx, &dev);
    let ny: Vec<&str> = evs.iter().filter(|e| e["event"] == "needs_you").filter_map(|e| e["ref"].as_str()).collect();
    assert_eq!(ny, vec![second.as_str()], "{evs:?}");
    assert!(evs.iter().any(|e| e["event"] == "needs_you_changed" && e["count"] == 2 && e["urgent"] == 1), "{evs:?}");
    // The phone push stays business-only, even for an urgent entry.
    assert!(!notified("EV-DEV-URGENT") && !notified("EV-DEV-WEEK"));
}

/// The phone push (ntfy/Telegram) is as before: business workspaces, urgent entries, once.
/// Mutations killed: the business gate or the urgent filter dropped from the push.
#[tokio::test]
async fn the_phone_push_is_still_business_and_urgent_only() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("ev-push");
    let mut rx = app.hub.subscribe_all();
    heads_up(&app, &ws, "today", "EV-BIZ-TODAY post the pin");
    heads_up(&app, &ws, "urgent", "EV-BIZ-URGENT card declined");
    let evs = drain(&mut rx, &ws);
    let pri: Vec<&str> = evs.iter().filter(|e| e["event"] == "needs_you").filter_map(|e| e["priority"].as_str()).collect();
    assert_eq!(pri, vec!["today", "urgent"], "{evs:?}");
    assert!(notified("EV-BIZ-URGENT") && !notified("EV-BIZ-TODAY"));
    let before = crate::notify::recorded().iter().filter(|(_, _, b)| b.contains("EV-BIZ-URGENT")).count();
    app.needs_changed(&ws);
    assert_eq!(crate::notify::recorded().iter().filter(|(_, _, b)| b.contains("EV-BIZ-URGENT")).count(), before);
}

/// After an upgrade (a saved state from before the event covered every entry), the open
/// entries are not announced and the urgent ones already pushed are not pushed again; a
/// new entry is announced. Mutations killed: no `needs_ev_since` set at load, no
/// `created_at` filter.
#[tokio::test]
async fn an_upgrade_announces_no_old_entries() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, dev) = app("ev-upgrade");
    heads_up(&app, &ws, "urgent", "EV-UP-OLD-URGENT");
    heads_up(&app, &dev, "today", "EV-UP-OLD-DEV");
    let pushed = crate::notify::recorded().iter().filter(|(_, _, b)| b.contains("EV-UP-OLD-URGENT")).count();
    assert_eq!(pushed, 1);
    // The state as an older version saved it: neither field exists.
    let path = std::path::Path::new(&ws).parent().unwrap().join("state.json");
    let mut state: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let m = state.as_object_mut().unwrap();
    assert!(m.remove("needs_ev_since").is_some() && m.remove("needs_ev_sent").is_some());
    std::fs::write(&path, state.to_string()).unwrap();
    drop(app);
    let app = App::new(Paths { config_dir: path.parent().unwrap().into(), data_dir: path.parent().unwrap().into() }, "t".repeat(40));
    assert_eq!(app.needs_of(&ws).open.len() + app.needs_of(&dev).open.len(), 2);
    let mut rx = app.hub.subscribe_all();
    app.needs_changed(&ws);
    let mut evs = drain(&mut rx, &ws);
    app.needs_changed(&dev);
    evs.extend(drain(&mut rx, &dev));
    assert!(!evs.iter().any(|e| e["event"] == "needs_you"), "{evs:?}");
    assert_eq!(evs.iter().filter(|e| e["event"] == "needs_you_changed").count(), 2, "{evs:?}");
    assert_eq!(crate::notify::recorded().iter().filter(|(_, _, b)| b.contains("EV-UP-OLD-URGENT")).count(), pushed);
    let new = heads_up(&app, &dev, "whenever", "EV-UP-NEW");
    let evs = drain(&mut rx, &dev);
    let ny: Vec<&Value> = evs.iter().filter(|e| e["event"] == "needs_you").collect();
    assert!(ny.len() == 1 && ny[0]["ref"] == new.as_str() && ny[0]["priority"] == "whenever" && ny[0]["level_hint"] == "info", "{evs:?}");
}

/// Snoozing and unsnoozing an entry doesn't announce it again. Mutation killed: the
/// snoozed entries left out of the kept keys.
#[tokio::test]
async fn unsnoozing_an_entry_does_not_announce_it_again() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, _, dev) = app("ev-snooze");
    let mut rx = app.hub.subscribe_all();
    let id = heads_up(&app, &dev, "today", "EV-SNOOZE");
    assert_eq!(drain(&mut rx, &dev).iter().filter(|e| e["event"] == "needs_you").count(), 1);
    app.need_user(&crate::api::By::window_for_test(), "snooze", &id, None, &json!({"until": "1h"})).unwrap();
    app.needs_changed(&dev);
    app.store.lock().unwrap().need_marks.get_mut(&id).unwrap().snooze_until = now() - 1.0;
    app.needs_tick();
    app.needs_changed(&dev);
    assert_eq!(app.needs_of(&dev).open.len(), 1);
    let evs = drain(&mut rx, &dev);
    assert!(!evs.iter().any(|e| e["event"] == "needs_you"), "{evs:?}");
}

/// The sent list forgets a workspace the app no longer knows and is capped, oldest out.
/// Mutations killed: no prune of unknown workspaces, no cap.
#[tokio::test]
async fn the_sent_list_forgets_unknown_workspaces_and_is_capped() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, dev) = app("ev-prune");
    let gone = orch_key("C:/gone/ws");
    app.store.lock().unwrap().needs_ev_sent.push(format!("{gone}|n1"));
    let id = heads_up(&app, &dev, "today", "EV-PRUNE");
    let kept = format!("{}|{id}", orch_key(&dev));
    {
        let st = app.store.lock().unwrap();
        assert!(!st.needs_ev_sent.iter().any(|k| k.starts_with(&gone)) && st.needs_ev_sent.contains(&kept), "{:?}", st.needs_ev_sent);
    }
    // Over the cap: the oldest keys go, the newest stay.
    {
        let mut st = app.store.lock().unwrap();
        let k = orch_key(&ws);
        st.needs_ev_sent = (0..NEEDS_EV_SENT_MAX + 50).map(|i| format!("{k}|old{i}")).collect();
    }
    let id2 = heads_up(&app, &dev, "today", "EV-PRUNE-2");
    let st = app.store.lock().unwrap();
    assert_eq!(st.needs_ev_sent.len(), NEEDS_EV_SENT_MAX);
    assert!(st.needs_ev_sent.contains(&format!("{}|{id2}", orch_key(&dev))));
    // The oldest went, the newest stayed (the 50 over and the entries added since).
    let k = orch_key(&ws);
    assert!(!st.needs_ev_sent.contains(&format!("{k}|old0")) && !st.needs_ev_sent.contains(&format!("{k}|old50")), "the oldest were kept");
    assert!(st.needs_ev_sent.contains(&format!("{k}|old60")) && st.needs_ev_sent.contains(&format!("{k}|old{}", NEEDS_EV_SENT_MAX + 49)));
}

/// A workspace that dropped out of the open, recent and notes lists but still has an open
/// entry keeps its sent keys: the entry isn't announced again. Mutation killed: the
/// still-has-needs term left out of the known workspaces.
#[tokio::test]
async fn a_workspace_that_left_every_list_but_has_an_open_entry_is_not_announced_again() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, dev) = app("ev-aged");
    let mut rx = app.hub.subscribe_all();
    heads_up(&app, &dev, "today", "EV-AGED");
    assert_eq!(drain(&mut rx, &dev).iter().filter(|e| e["event"] == "needs_you").count(), 1);
    {
        let mut st = app.store.lock().unwrap();
        st.open_workspaces.retain(|w| w != &dev);
        st.recent_workspaces.retain(|w| w != &dev);
        st.projects.remove(&dev);
        st.orchestrators.retain(|_, o| o.workspace != dev);
        st.workspace = ws.clone();
    }
    app.needs_changed(&dev);
    let evs = drain(&mut rx, &dev);
    assert!(!evs.iter().any(|e| e["event"] == "needs_you"), "{evs:?}");
    assert_eq!(app.needs_of(&dev).open.len(), 1);
}

/// A path with forward slashes and the same one with backslashes are one workspace to the
/// sent list. Mutation killed: the slash normalizing dropped from `sent_key`.
#[tokio::test]
async fn the_sent_list_treats_both_slash_kinds_as_one_workspace() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, _, dev) = app("ev-slash");
    let mut rx = app.hub.subscribe_all();
    heads_up(&app, &dev, "today", "EV-SLASH");
    assert_eq!(drain(&mut rx, &dev).iter().filter(|e| e["event"] == "needs_you").count(), 1);
    let fwd = dev.replace('/', "\\").replace('\\', "/");
    assert_ne!(fwd, dev);
    assert_eq!(sent_key(&fwd), sent_key(&dev));
    assert!(app.store.lock().unwrap().needs_ev_sent.iter().any(|k| k.starts_with(&format!("{}|", sent_key(&fwd)))));
}

/// review-073c LOW: hash_v 4 hashes attachments by file name and v1 serves only the name,
/// so two attachments with one name couldn't be told apart (the phone's recompute fails
/// and the item can't be decided from it). An item with two is refused when it's made;
/// two different names are fine (the twin).
#[test]
fn a_queue_item_with_two_attachments_of_one_name_is_refused() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, ws, _) = app("dup-names");
    let k = orch_key(&ws);
    let dir = std::path::Path::new(&ws).join("files");
    for d in ["a", "b"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
        std::fs::write(dir.join(d).join("pin.png"), d).unwrap();
    }
    std::fs::write(dir.join("a").join("other.png"), b"o").unwrap();
    let p = |d: &str, n: &str| dir.join(d).join(n).to_string_lossy().to_string();
    let args = json!({"type": "post_pin", "line": "C", "summary": "Pin two", "payload": "board: cats", "risk": "low",
        "tldr": "Pin two", "recommend": "approve", "why": "tests"});
    let e = app.queue_add(&k, &args, vec![p("a", "pin.png"), p("b", "pin.png")]).unwrap_err();
    assert!(e.contains("pin.png"), "{e}");
    assert!(app.store.lock().unwrap().queue.is_empty(), "nothing queued");
    app.queue_add(&k, &args, vec![p("a", "pin.png"), p("a", "other.png")]).unwrap();
}

/// A crash left state.json and vault.json empty: the app starts from their backups and
/// says so on Needs you (one heads-up each), instead of silently starting blank.
#[test]
fn a_restore_from_backup_is_a_heads_up() {
    let root = std::env::temp_dir().join(format!("orch-needs-recovered-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "need_seq": 5});
    std::fs::write(root.join("state.json.bak"), state.to_string()).unwrap();
    std::fs::write(root.join("state.json"), b"").unwrap();
    std::fs::write(root.join("vault.json.bak"), json!({"workspaces": {}}).to_string()).unwrap();
    std::fs::write(root.join("vault.json"), [0u8; 16]).unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    let st = app.store.lock().unwrap();
    assert_eq!(st.workspace, ws, "the workspace came back from the backup");
    let warned: Vec<&Need> = st.needs.iter().filter(|n| n.kind == "heads_up" && n.status == "open").collect();
    assert!(warned.iter().any(|n| n.details.contains("state.json.bak")), "state warning: {:?}", warned.iter().map(|n| &n.details).collect::<Vec<_>>());
    assert!(warned.iter().any(|n| n.details.contains("vault.json.bak")), "vault warning");
    assert!(warned.iter().all(|n| n.workspace == ws));
    drop(st);
    drop(app);
    let _ = std::fs::remove_dir_all(&root);
}

/// review-durable: a damaged settings.json restored from its backup is a heads-up too, and
/// a missing state.json with no backup while settings.json exists isn't a silent first run.
#[test]
fn restored_settings_and_a_lost_state_are_heads_ups() {
    let root = std::env::temp_dir().join(format!("orch-needs-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("settings.json.bak"), json!({"local_slots": 3}).to_string()).unwrap();
    std::fs::write(root.join("settings.json"), b"").unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    assert_eq!(app.settings().local_slots, 3);
    let details: Vec<String> = app.store.lock().unwrap().needs.iter().filter(|n| n.kind == "heads_up").map(|n| n.details.clone()).collect();
    assert!(details.iter().any(|d| d.contains("settings.json.bak")), "settings warning: {details:?}");
    assert!(details.iter().any(|d| d.contains("state.json")), "state warning: {details:?}");
    drop(app);
    let _ = std::fs::remove_dir_all(&root);
}

/// rereview-durable LOW: settings.json missing (and no backup) while state.json exists
/// isn't a first run: defaults are loaded, and the user is told.
#[test]
fn a_lost_settings_file_is_a_heads_up() {
    let root = std::env::temp_dir().join(format!("orch-needs-nosettings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let ws = root.join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    std::fs::write(root.join("state.json"), json!({"workspace": ws, "open_workspaces": [ws]}).to_string()).unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    let details: Vec<String> = app.store.lock().unwrap().needs.iter().filter(|n| n.kind == "heads_up").map(|n| n.details.clone()).collect();
    assert!(details.iter().any(|d| d.contains("settings.json")), "settings warning: {details:?}");
    drop(app);
    let _ = std::fs::remove_dir_all(&root);
}

/// rereview2-durable LOW: a genuine first run (an empty home folder) starts with no heads-up:
/// no state.json and no settings.json is a first run, not a lost file.
#[test]
fn a_fresh_home_starts_without_a_heads_up() {
    let root = std::env::temp_dir().join(format!("orch-needs-fresh-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let app = App::new(Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
    let ups: Vec<String> = app.store.lock().unwrap().needs.iter().filter(|n| n.kind == "heads_up").map(|n| n.details.clone()).collect();
    assert!(ups.is_empty(), "a first run raised: {ups:?}");
    assert!(root.join("settings.json").exists() && root.join("state.json").exists(), "both files are made");
    drop(app);
    let _ = std::fs::remove_dir_all(&root);
}

/// SW2 A4 (I10): the per-entry announce reaches the workspace's scoped bus stamped with the
/// workspace, carries `audience`, and the guest filter drops it unless that audience is the
/// workspace. Every entry is the host's until V1 gives `Need` an audience, so a guest gets
/// none (mutation: drop the audience check in `guest_events::filter`).
#[tokio::test]
async fn needs_announce_event_host_only_filtered() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (app, _, dev) = app("ev-guest");
    let id = {
        let mut st = app.store.lock().unwrap();
        let id = st.notes_mut(&dev).id.clone().unwrap();
        st.save();
        id
    };
    let mut rx = app.hub.subscribe_ws(&id);
    heads_up(&app, &dev, "today", "EV-GUEST host only card");
    let mut seen = vec![];
    while let Ok(l) = rx.try_recv() {
        seen.push(serde_json::from_str::<Value>(&l).unwrap());
    }
    let ny: Vec<&Value> = seen.iter().filter(|e| e["kind"] == "business" && e["event"] == "needs_you").collect();
    assert_eq!(ny.len(), 1, "the announce is stamped with its workspace: {seen:#?}");
    assert_eq!(ny[0]["audience"], "host");
    assert_eq!(crate::share::guest_events::filter(ny[0]), None, "a host card reached a guest");
    let mut as_ws = ny[0].clone();
    as_ws["audience"] = json!("workspace");
    let out = crate::share::guest_events::filter(&as_ws).expect("a workspace card passes");
    assert_eq!(out["text"], "EV-GUEST host only card");
    assert!(out.get("ws").is_none() && out.get("push").is_none(), "{out}");
}
