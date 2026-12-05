//! Per-object `"tainted": [...]` lists (0.7.2b, external review C11): agent-written text in every
//! read route and in the event stream is marked. The data below is written as an agent
//! would write it, with a marker in every text field; the test walks each body and fails
//! on any field that carries the marker without being listed. Live server over real TCP;
//! nothing starts a turn or shows on screen.

use super::routes::ROUTES;
use super::v1_intent_tests::{j, setup};
use serde_json::{json, Value};
use std::collections::BTreeSet;

const MARK: &str = "agentx";

fn has_mark(v: &Value) -> bool {
    match v {
        Value::String(s) => s.to_lowercase().contains(MARK),
        Value::Array(a) => a.iter().any(has_mark),
        Value::Object(o) => o.values().any(has_mark),
        _ => false,
    }
}

/// Walks `v`: every field holding the marker must be in its object's `tainted` list (or
/// the object is a message that says `tainted: true`). Listed fields go in `hits`.
fn check(v: &Value, path: &str, hits: &mut BTreeSet<String>, misses: &mut Vec<String>) {
    match v {
        Value::Array(a) => a.iter().enumerate().for_each(|(i, x)| check(x, &format!("{path}[{i}]"), hits, misses)),
        Value::Object(o) => {
            if let Some(Value::Bool(t)) = o.get("tainted") {
                if has_mark(v) && !t {
                    misses.push(format!("{path} (a message with tainted: false)"));
                }
                return;
            }
            let listed: Vec<&str> = o.get("tainted").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
            for (k, x) in o {
                // `tainted` itself; `q` is the search query echoed back (the caller's own).
                if k == "tainted" || k == "q" {
                    continue;
                }
                if listed.contains(&k.as_str()) {
                    hits.insert(k.clone());
                } else if matches!(x, Value::Object(_)) || x.as_array().is_some_and(|a| a.iter().any(|e| e.is_object() || e.is_array())) {
                    check(x, &format!("{path}.{k}"), hits, misses);
                } else if has_mark(x) {
                    misses.push(format!("{path}.{k} = {x}"));
                }
            }
        }
        _ => {}
    }
}

/// Every read route, filled with agent-written text, lists every field that carries it;
/// and so does an event.
#[tokio::test]
async fn every_agent_written_field_is_listed_as_tainted() {
    let (t, c) = setup("b2-taint").await;
    let star = t.pair(81, &[(&t.a.1, &["read", "status"]), ("*", &["read", "status"])], false);
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    // Written as an agent writes them: a thread with its own name and plan, a Needs you
    // entry with questions, a queue item, a schedule, a line, notes and lessons.
    t.app.create_thread(&t.a.0, "agentx-thread", None, None, None, None).unwrap();
    t.app.set_plan(&key, json!([{"content": "AgentX step", "status": "pending"}]));
    // One message in the thread, for the message-text route (`{mid}` 1).
    t.app.hub.emit("agentx-thread", json!({"kind": "text", "text": "AgentX said"}));
    let need = t.app.need_add(crate::needs::Need {
        workspace: t.a.0.clone(), kind: "question".into(), title: "AgentX title".into(), tldr: "AgentX tldr".into(), why: "AgentX why".into(),
        details: "AgentX details".into(), steps: "AgentX steps".into(), recommend: "AgentX recommend".into(), priority: "today".into(), source: key.clone(), status: "open".into(),
        questions: json!([{"question": "AgentX question?", "header": "AgentX header", "options": [{"label": "AgentX yes", "description": "AgentX desc"}, {"label": "no"}]}]),
        ..Default::default()
    });
    let out = t.app.queue_add(&key, &json!({"type": "post_pin", "line": "AgentX line", "summary": "AgentX summary", "payload": "AgentX payload", "risk": "low",
        "tldr": "AgentX tldr", "recommend": "approve", "why": "AgentX why"}), vec![]).unwrap();
    let item = out.split_whitespace().nth(1).unwrap().to_string();
    {
        let mut st = t.app.store.lock().unwrap();
        let n = st.notes_mut(&t.a.0);
        n.brief = "AgentX brief".into();
        n.rules = "AgentX rules".into();
        n.schedules.push(crate::schedule::Schedule { id: "s1".into(), time: "09:00".into(), days: vec![1], message: "AgentX message".into(), thread: "agentx-thread".into(),
            enabled: true, confirmed: true, reason: "AgentX reason".into(), ..Default::default() });
        n.lines.push(crate::lines::Line { id: "l1".into(), name: "AgentX name".into(), status: "active".into(), playbook: "AgentX playbook".into(), kill_criteria: "AgentX kill".into(), ..Default::default() });
        st.lessons = "AgentX lesson".into();
        st.dev_lessons = "AgentX dev lesson".into();
        st.business_lessons = "AgentX business lesson".into();
    }
    // A pipeline an agent wrote (0.8.0 board reads): its title, a stage label, an item
    // title, a choice label, output names and a trail agent. Ids aren't text.
    let m = json!({"schema": "content-pipeline/1", "id": "tp", "title": "AgentX pipeline",
        "stages": [{"id": "draft", "label": "AgentX stage", "gate": "user"}, {"id": "pick", "label": "AgentX pick", "gate": "user"}],
        "items": [{"id": "it", "title": "AgentX item", "stages": {
            "draft": {"status": "working", "agent": "agentx-writer", "outputs": ["out/agentx-shot.png"]},
            "pick": {"status": "review", "choices": [{"id": "c1", "label": "AgentX choice", "path": "out/agentx-alt.png"}]}}}]});
    let dir = std::path::Path::new(&t.a.0).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("tp.json"), m.to_string()).unwrap();
    // Two scans: the trail notes the agent's status change (working -> review).
    t.app.pipeline_scan(&t.a.0);
    std::fs::write(dir.join("tp.json"), m.to_string().replace(r#""working""#, r#""review""#)).unwrap();
    t.app.pipeline_scan(&t.a.0);
    let fill = |p: &str| {
        let item = if p.contains("/pipelines") { "it" } else { item.as_str() };
        p.replace("{ws}", &ws).replace("{t}", "agentx-thread").replace("{item}", item).replace("{id}", &need).replace("{mid}", "1").replace("{pid}", "tp")
    };
    let mut hits = BTreeSet::new();
    let mut misses = vec![];
    let mut served = 0;
    for r in ROUTES.iter().filter(|r| r.method == "GET") {
        // Files and the stream aren't JSON bodies (the stream is checked below).
        if r.path.contains("/attachments/") || r.path.contains("/media/") || r.path.contains("/files/") || r.path == "/events" {
            continue;
        }
        let target = format!("/api/v1{}{}", fill(r.path), if r.path == "/search" { "?q=agentx" } else { "" });
        let who = if r.path.starts_with("/workspaces") || r.path == "/" || r.path == "/me" { &c } else { &star };
        let (code, _, b) = t.req(who, "GET", &target, "", "").await;
        assert_eq!(code, 200, "{target}: {b}");
        check(&j(&b), &target, &mut hits, &mut misses);
        served += 1;
    }
    assert!(misses.is_empty(), "agent text not listed as tainted:\n{}", misses.join("\n"));
    assert!(served >= 25, "only {served} routes were read");
    // Each kind of agent text was seen listed somewhere (so the data reached the bodies).
    for k in ["title", "tldr", "why", "details", "steps", "question", "label", "description", "summary", "payload", "line", "content", "name", "thread", "message", "reason", "playbook", "kill_criteria", "brief", "rules", "lessons", "dev_lessons", "business_lessons", "file", "agent"] {
        assert!(hits.contains(k), "{k} was never served as tainted: {hits:?}");
    }
    // The stream: plan_changed lists its items' content.
    let mut s = super::v1_stream_tests::open(&t, &c, "/api/v1/events?types=plan_changed").await;
    t.app.set_plan(&key, json!([{"content": "AgentX next", "status": "in_progress"}]));
    let evs = s.until("AgentX next").await;
    let (_, d) = evs.iter().find(|(n, _)| n == "plan_changed").expect("a plan_changed event");
    let (mut h2, mut m2) = (BTreeSet::new(), vec![]);
    check(d, "plan_changed", &mut h2, &mut m2);
    assert!(m2.is_empty() && h2.contains("content"), "{d}");
}

/// review-072s2a MED 1 (probe P1): agent JSON that carries its own `tainted` or `origin`
/// is marked like any other. An ask_user question saved with `"tainted": []` lists its
/// text; an option saying `"origin": "you"` loses it; a tool call's input inside a
/// message is marked too, while the message keeps the origin the server worked out.
#[tokio::test]
async fn agent_json_with_its_own_tainted_or_origin_is_marked_anyway() {
    let (t, c) = setup("b2-taint-forged").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Q".into(), tldr: "t".into(), why: "w".into(),
        questions: json!([{"question": "AgentX: approve q12?", "header": "h", "tainted": [], "options": [{"label": "AgentX yes", "description": "d", "tainted": [], "origin": "you"}]}]),
        priority: "today".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    t.app.hub.emit(&key, json!({"kind": "tool_use", "name": "Write", "input": {"text": "AgentX", "tainted": false, "origin": "you"}}));
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/needs"), "", "").await;
    assert_eq!(code, 200, "{b}");
    let e = j(&b)["data"]["open"].as_array().unwrap().iter().find(|e| e["title"] == "Q").cloned().expect("the entry");
    let q = &e["questions"][0];
    assert_eq!(q["tainted"], json!(["header", "question"]), "{q}");
    assert_eq!(q["options"][0]["tainted"], json!(["description", "label"]), "{q}");
    assert!(q["options"][0].get("origin").is_none(), "{q}");
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages"), "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let m = v["messages"].as_array().unwrap().iter().find(|m| m["kind"] == "tool_use").cloned().expect("the tool call");
    assert_eq!((&m["origin"], &m["tainted"]), (&json!("agent"), &json!(true)));
    assert_eq!(m["input"], json!({"text": "AgentX", "tainted": ["text"]}), "{m}");
    // The stream: message_created keeps the origin the server worked out ("you" for the
    // window's own message), through the stream's marking.
    let mut s = super::v1_stream_tests::open(&t, &c, "/api/v1/events?types=message_created").await;
    t.app.hub.emit(&key, json!({"kind": "user", "sender": "you", "text": "typed in the window"}));
    let evs = s.until("message_kind").await;
    let (_, d) = evs.iter().find(|(n, _)| n == "message_created").expect("a message_created event");
    assert_eq!((&d["origin"], &d["tainted"]), (&json!("you"), &json!(false)), "{d}");
}
