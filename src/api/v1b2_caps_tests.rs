//! Response size caps (0.7.2b "Response size caps", external review C7, and the orchestrator's three
//! decisions of 2026-11-29): no v1 body over `RESPONSE_CAP`; `max_bytes` pages whole
//! entries and always keeps the first; a long message is clipped in the list and served
//! whole by the text route; an oversized body is `500 response_too_large`, never cut
//! short. Live server over real TCP; nothing starts a turn or shows on screen.

use super::routes::ROUTES;
use super::v1::{MAX_BYTES_MIN, RESPONSE_CAP};
use super::v1_intent_tests::{j, setup};
use serde_json::json;

/// Text of `n` bytes that varies (so nothing compresses into one pattern), with newlines.
fn text(n: usize, seed: &str) -> String {
    let mut s = String::with_capacity(n + 64);
    let mut i = 0;
    while s.len() < n {
        s.push_str(&format!("{seed} line {i} é\n"));
        i += 1;
    }
    s.truncate(n);
    s
}

/// `max_bytes` ends a page early at whole entries, keeps the first one even when it alone
/// is over, gives a cursor, and following the cursors returns every entry once, in order.
/// Bad values are 400.
#[tokio::test]
async fn max_bytes_pages_whole_entries_and_always_keeps_the_first() {
    let (t, c) = setup("b2-caps-page").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    for i in 0..12 {
        t.app.hub.emit(&key, json!({"kind": "text", "text": text(5_000, &format!("m{i}"))}));
    }
    t.app.hub.emit(&key, json!({"kind": "text", "text": text(40_000, "big")}));
    let base = format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages");
    // Forward from the start: the oldest that fit, then the next page from the last mid.
    let mut seen = vec![];
    let mut after = 0;
    loop {
        let (code, _, b) = t.req(&c, "GET", &format!("{base}?after={after}&limit=200&max_bytes={MAX_BYTES_MIN}"), "", "").await;
        assert_eq!(code, 200, "{b}");
        assert!(b.len() <= MAX_BYTES_MIN || j(&b)["messages"].as_array().unwrap().len() == 1, "a page of {} bytes holds more than one entry", b.len());
        let v = j(&b);
        let ms = v["messages"].as_array().unwrap();
        assert!(!ms.is_empty(), "an empty page at after={after}");
        seen.extend(ms.iter().map(|m| m["mid"].as_u64().unwrap()));
        after = *seen.last().unwrap();
        if !v["more"].as_bool().unwrap() {
            break;
        }
    }
    assert_eq!(seen, (1..=13).collect::<Vec<u64>>(), "every message once, in order");
    // The newest page keeps the newest: the 40 KB one alone, over max_bytes, still served.
    let (code, _, b) = t.req(&c, "GET", &format!("{base}?max_bytes={MAX_BYTES_MIN}"), "", "").await;
    assert_eq!(code, 200, "{b}");
    let v = j(&b);
    let ms = v["messages"].as_array().unwrap();
    assert_eq!((ms.len(), ms[0]["mid"].as_u64(), v["more"].as_bool()), (1, Some(13), Some(true)), "{}", b.chars().take(200).collect::<String>());
    assert!(b.len() > MAX_BYTES_MIN);
    // An index-paged list: needs, three entries of ~7 KB, two pages at 16 KiB.
    for i in 0..3 {
        t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: format!("N{i}"), tldr: "t".into(),
            why: text(5_000, &format!("w{i}")), priority: "today".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    }
    let (mut ids, mut cursor, mut pages) = (vec![], String::new(), 0);
    loop {
        let q = if cursor.is_empty() { String::new() } else { format!("&cursor={cursor}") };
        let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/needs?max_bytes={MAX_BYTES_MIN}{q}"), "", "").await;
        assert_eq!(code, 200, "{b}");
        assert!(b.len() <= MAX_BYTES_MIN, "{} bytes", b.len());
        let v = j(&b);
        ids.extend(v["data"]["open"].as_array().unwrap().iter().map(|e| e["title"].as_str().unwrap().to_string()));
        pages += 1;
        match v["next_cursor"].as_str() {
            Some(n) => cursor = n.to_string(),
            None => break,
        }
    }
    assert_eq!((ids.len(), pages), (3, 2), "{ids:?}");
    for bad in ["16383", &(RESPONSE_CAP + 1).to_string(), "x", "-1"] {
        let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/queue?max_bytes={bad}"), "", "").await;
        assert_eq!((code, j(&b)["error"].as_str()), (400, Some("bad_request")), "max_bytes={bad}: {b}");
    }
}

/// A 300 KiB message comes back clipped in the list (on a char boundary, no part of a
/// secret the cut runs through) and whole, scrubbed, through the text route; a field other
/// than `text` over 8,000 bytes is clipped with `fields_clipped`; text made of control
/// characters is clipped by its escaped size.
#[tokio::test]
async fn a_long_message_is_clipped_in_the_list_and_whole_through_the_text_route() {
    let (t, c) = setup("b2-caps-text").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    // The shared token sits across the 256 KiB cut.
    let cut = crate::events::MESSAGE_TEXT_MAX;
    let mut long = text(cut - 10, "long");
    long.push_str(&t.app.token);
    long.push_str(&text(300 * 1024 - long.len(), "tail"));
    t.app.hub.emit(&key, json!({"kind": "text", "text": long}));
    t.app.hub.emit(&key, json!({"kind": "tool_use", "name": "Write", "input": {"content": text(50_000, "file")}}));
    t.app.hub.emit(&key, json!({"kind": "text", "text": "\u{1b}[0m".repeat(60_000)}));
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages?after=0"), "", "").await;
    assert_eq!(code, 200, "{}", &b[..300.min(b.len())]);
    assert!(b.len() <= RESPONSE_CAP);
    let v = j(&b);
    let ms = v["messages"].as_array().unwrap();
    let m1 = ms.iter().find(|m| m["mid"] == 1).expect("the long message is on the page");
    let listed = m1["text"].as_str().unwrap();
    assert_eq!(m1["text_clipped"], json!(true));
    assert!(listed.len() <= cut && listed.len() > cut - 64, "{}", listed.len());
    assert!(!listed.contains(&t.app.token[..8]), "part of the token was served");
    let m2 = ms.iter().find(|m| m["mid"] == 2).expect("the tool call is on the page");
    assert_eq!(m2["fields_clipped"], json!(true));
    assert!(m2["input"]["content"].as_str().unwrap().len() < 8_100);
    assert!(m2.get("text_clipped").is_none());
    // 256 KiB + 512 KiB escaped don't fit one page together: the next page has it.
    let (_, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages?after=2"), "", "").await;
    assert!(b.len() <= RESPONSE_CAP);
    let v3 = j(&b);
    let m3 = v3["messages"].as_array().unwrap().iter().find(|m| m["mid"] == 3).expect("the control-character message is on the page");
    assert_eq!(m3["text_clipped"], json!(true), "240 KB raw is over the escaped cap");
    assert!(serde_json::to_string(&m3["text"]).unwrap().len() <= crate::events::MESSAGE_TEXT_ESCAPED_MAX + 2);
    // The text route: pieces joined are the whole scrubbed text; the listed text starts it.
    let want = long.replace(&t.app.token, "[redacted]");
    let (mut got, mut offset, mut n) = (String::new(), 0usize, 0);
    loop {
        let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages/1/text?offset={offset}"), "", "").await;
        assert_eq!(code, 200, "{}", &b[..300.min(b.len())]);
        assert!(b.len() <= RESPONSE_CAP);
        let v = j(&b);
        assert_eq!((v["offset"].as_u64(), v["total"].as_u64()), (Some(offset as u64), Some(want.len() as u64)));
        got.push_str(v["text"].as_str().unwrap());
        n += 1;
        match v["next_offset"].as_u64() {
            Some(o) => offset = o as usize,
            None => break,
        }
        assert!(n < 10);
    }
    assert!(got == want, "the pieces don't join to the scrubbed text ({} vs {} bytes)", got.len(), want.len());
    assert!(want.starts_with(listed));
    // A 600 KiB text takes two pieces; an offset inside a char moves forward; past the end is 400.
    t.app.hub.emit(&key, json!({"kind": "text", "text": text(600 * 1024, "two")}));
    let (_, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages/4/text"), "", "").await;
    assert_eq!(j(&b)["next_offset"].as_u64(), Some(super::v1_routes::TEXT_PIECE_MAX as u64), "{}", b.chars().take(200).collect::<String>());
    let at = want.find('é').unwrap() + 1;
    let (_, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages/1/text?offset={at}"), "", "").await;
    assert_eq!(j(&b)["offset"].as_u64(), Some(at as u64 + 1));
    for (q, code) in [(format!("1/text?offset={}", want.len() + 1), 400), ("1/text?offset=x".to_string(), 400), ("99/text".to_string(), 404), ("0/text".to_string(), 400)] {
        let (got, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/messages/{q}"), "", "").await;
        assert_eq!(got, code, "{q}: {b}");
    }
}

/// Every GET route, filled with oversized data, answers at most `RESPONSE_CAP`: the list
/// routes page (200), and a route with nothing to page answers `500 response_too_large`
/// instead of a body over the cap or cut short.
#[tokio::test]
async fn every_route_answers_at_most_the_response_cap() {
    let (t, c) = setup("b2-caps-all").await;
    let star = t.pair(82, &[(&t.a.1, &["read", "status"]), ("*", &["read", "status"])], false);
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    t.app.create_thread(&t.a.0, "big-thread", None, None, None, None).unwrap();
    for i in 0..12 {
        t.app.hub.emit(&key, json!({"kind": "text", "text": text(100_000, &format!("m{i}"))}));
        t.app.hub.emit("big-thread", json!({"kind": "text", "text": text(100_000, &format!("b{i}"))}));
    }
    for i in 0..4 {
        t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: format!("N{i}"), tldr: "t".into(),
            why: text(300_000, &format!("w{i}")), priority: "today".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    }
    // Hashed text short, but 900 KB of details: too long for the phone by its JSON size.
    t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "Wide".into(), tldr: "t".into(), why: "w".into(),
        details: text(900_000, "d"), priority: "today".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    {
        let mut st = t.app.store.lock().unwrap();
        let n = st.notes_mut(&t.a.0);
        n.brief = text(1_000_000, "brief");
        for i in 0..4 {
            n.lines.push(crate::lines::Line { id: format!("l{i}"), name: format!("L{i}"), status: "active".into(), playbook: text(300_000, "play"), ..Default::default() });
        }
    }
    // A ledger an agent wrote, with thousands of line names: the snapshot's `ledger` is big.
    let mut csv = String::from("date,line,kind,amount_usd
");
    for i in 0..20_000 {
        csv.push_str(&format!(",line-{i}-of-an-agent-written-ledger,revenue,1
"));
    }
    std::fs::create_dir_all(std::path::Path::new(&t.a.0).join("ledger")).unwrap();
    std::fs::write(std::path::Path::new(&t.a.0).join("ledger").join("ledger.csv"), csv).unwrap();
    // A pipeline whose board is over the cap: 300 items, 10 user-gated stages awaiting
    // review, each cell with an agent-named output (its name, view_fp and etag sent).
    let stages: Vec<serde_json::Value> = (0..10).map(|s| json!({"id": format!("s{s}"), "label": text(200, &format!("L{s}")), "gate": "user"})).collect();
    let items: Vec<serde_json::Value> = (0..300).map(|i| {
        let st: serde_json::Map<String, serde_json::Value> = (0..10).map(|s| (format!("s{s}"), json!({"status": "review", "outputs": [format!("out/{}-{i}-{s}.png", "n".repeat(40))]}))).collect();
        json!({"id": format!("i{i}"), "title": text(100, &format!("T{i}")), "stages": st})
    }).collect();
    let dir = std::path::Path::new(&t.a.0).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("big.json"), json!({"schema": "content-pipeline/1", "id": "big", "stages": stages, "items": items}).to_string()).unwrap();
    assert!(crate::pipeline::load(std::path::Path::new(&t.a.0), "big").unwrap().errors.is_empty());
    let fill = |p: &str| p.replace("{ws}", &ws).replace("{t}", "big-thread").replace("{mid}", "1").replace("{item}", "none").replace("{id}", "none").replace("{pid}", "big");
    let mut paged = vec![];
    let mut refused = vec![];
    for r in ROUTES.iter().filter(|r| r.method == "GET") {
        if r.path.contains("/attachments/") || r.path.contains("/media/") || r.path == "/events" || r.path.contains("{item}") {
            continue;
        }
        let target = format!("/api/v1{}{}", fill(r.path), if r.path == "/search" { "?q=line" } else { "" });
        let who = if r.path.starts_with("/workspaces") || r.path == "/" || r.path == "/me" { &c } else { &star };
        let (code, _, b) = t.req(who, "GET", &target, "", "").await;
        assert!(b.len() <= RESPONSE_CAP, "{target}: {code}, {} bytes", b.len());
        match code {
            200 => paged.push(r.path),
            500 => {
                assert_eq!(j(&b)["error"], "response_too_large", "{target}: {b}");
                refused.push(r.path);
            }
            _ => panic!("{target}: {code} {b}"),
        }
    }
    // The list routes page instead of refusing.
    for p in ["/workspaces/{ws}/threads/{t}/messages", "/workspaces/{ws}/needs", "/needs", "/workspaces/{ws}/threads/{t}/messages/{mid}/text"] {
        assert!(paged.contains(&p), "{p} wasn't served: refused {refused:?}");
    }
    // The big pipeline: listed (one short row), its board refused by the cap, not cut.
    assert!(paged.contains(&"/workspaces/{ws}/pipelines"), "refused {refused:?}");
    assert!(refused.contains(&"/workspaces/{ws}/pipelines/{pid}"), "served {paged:?}");
    // GET /needs lists every workspace's open entries (it served none before 0.7.2b caps).
    let (_, _, b) = t.req(&star, "GET", "/api/v1/needs", "", "").await;
    let v = j(&b);
    let all = v["data"].as_array().unwrap();
    assert!(!all.is_empty() && all.iter().all(|e| e["ws"] == ws.as_str()), "{}", b.chars().take(300).collect::<String>());
    // Follow the workspace's cursor to the wide entry: too long by its JSON size, so it's
    // listed clipped (served whole, its page would be over the cap).
    let (mut cursor, mut wide) = (String::new(), None);
    for _ in 0..10 {
        let q = if cursor.is_empty() { String::new() } else { format!("?cursor={cursor}") };
        let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/needs{q}"), "", "").await;
        assert_eq!(code, 200, "{}", b.chars().take(300).collect::<String>());
        let v = j(&b);
        wide = wide.or_else(|| v["data"]["open"].as_array().unwrap().iter().find(|e| e["title"] == "Wide").cloned());
        match v["next_cursor"].as_str() {
            Some(n) => cursor = n.to_string(),
            None => break,
        }
    }
    let wide = wide.expect("the wide entry is listed");
    assert_eq!((&wide["too_long_for_phone"], &wide["fields_clipped"]), (&json!(true), &json!(true)), "{}", wide.to_string().chars().take(300).collect::<String>());
    // Brain v2 D12: the notes route serves no brief text, so the 1 MB brief no longer goes out.
    assert!(paged.contains(&"/workspaces/{ws}/notes"), "the notes (no brief text) weren't served: {refused:?}");
    // /state caps its lists and fields: served. The snapshot's ledger (thousands of line
    // names an agent wrote to ledger.csv) has nothing to page: refused, not cut short.
    assert!(paged.contains(&"/workspaces/{ws}/state"), "{refused:?}");
    assert!(refused.contains(&"/workspaces/{ws}/snapshot"), "{paged:?}");
}

/// `/state` and `/snapshot` keep at most 200 threads, 100 pending items, 100 Needs you and
/// 50 lines, say `"<list>_more": true` on a cut list, clip every string to 8,000 bytes
/// (`fields_clipped` on the entry; the item route still serves it whole), drop entries from
/// the largest list until the body fits, and serve the task list clipped. A small body is
/// unchanged.
#[tokio::test]
async fn state_and_snapshot_cap_their_lists() {
    let (t, c) = setup("b2-caps-state").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    let state = format!("/api/v1/workspaces/{ws}/state");
    let snap = format!("/api/v1/workspaces/{ws}/snapshot");
    for p in [&state, &snap] {
        let (code, _, b) = t.req(&c, "GET", p, "", "").await;
        assert_eq!(code, 200, "{b}");
        assert!(!b.contains("_more\"") && !b.contains("fields_clipped"), "{p}: a small body was marked: {b}");
    }
    {
        let mut st = t.app.store.lock().unwrap();
        for i in 0..205 {
            st.threads.push(crate::store::ThreadRow { name: format!("t{i}"), workspace: t.a.0.clone(), ..Default::default() });
        }
        st.plans.insert("t0".into(), json!((0..60).map(|i| json!({"content": format!("step {i}"), "status": "pending"})).collect::<Vec<_>>()));
        // The orchestrator's task list: ~25 KB of the body that isn't a list (so an
        // estimate that leaves out the rest of the body ends over the cap).
        st.plans.insert(key.clone(), json!((0..50).map(|i| json!({"content": text(500, &format!("o{i}")), "status": "pending"})).collect::<Vec<_>>()));
        let n = st.notes_mut(&t.a.0);
        for i in 0..55 {
            n.lines.push(crate::lines::Line { id: format!("l{i}"), name: format!("L{i}"), status: "active".into(), ..Default::default() });
        }
    }
    for i in 0..104 {
        t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": format!("item {i}"), "payload": "board: tests", "risk": "low",
            "tldr": "t", "recommend": "approve", "why": "tests"}), vec![]).unwrap();
    }
    let big = t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": text(20_000, "sum"), "payload": "board: tests", "risk": "low",
        "tldr": "big", "recommend": "approve", "why": "tests"}), vec![]).unwrap().split_whitespace().nth(1).unwrap().to_string();
    // First on both pending lists: /state's (newest first) and the snapshot's (store order).
    {
        let mut st = t.app.store.lock().unwrap();
        let at = st.queue.iter().position(|i| i.id == big).unwrap();
        let mut i = st.queue.remove(at);
        i.created_at += 1000.0;
        st.queue.insert(0, i);
    }
    // Urgent, so they sort before the queue's decisions; one field of 7.9 KB each (not
    // clipped), so 100 of them can't fit and the byte pass must drop some, ending within
    // about 8 KB of the limit.
    for i in 0..105 {
        t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: format!("N{i}"), tldr: "t".into(),
            why: text(7_900, &format!("w{i}")), priority: "urgent".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    }
    let (code, _, b) = t.req(&c, "GET", &state, "", "").await;
    assert_eq!(code, 200, "{}", b.chars().take(300).collect::<String>());
    assert!(b.len() <= RESPONSE_CAP, "{} bytes", b.len());
    let v = j(&b);
    assert_eq!((v["threads"].as_array().unwrap().len(), &v["threads_more"]), (200, &json!(true)));
    assert_eq!((v["lines"].as_array().unwrap().len(), &v["lines_more"]), (50, &json!(true)));
    assert_eq!((v["queue"]["pending"].as_array().unwrap().len(), &v["queue"]["pending_more"]), (100, &json!(true)));
    // 105 urgent entries of ~8 KB and 105 decisions: the count cap leaves 100, the byte pass fewer.
    let open = v["needs"]["open"].as_array().unwrap();
    assert!(open.len() < 100 && !open.is_empty() && v["needs"]["open_more"] == json!(true), "{} entries", open.len());
    let t0 = v["threads"].as_array().unwrap().iter().find(|r| r["name"] == "t0").unwrap();
    assert_eq!(t0["plan"].as_array().unwrap().len(), crate::app::PLAN_ITEMS_MAX, "the task list is served clipped");
    let item = |v: &serde_json::Value| v["queue"]["pending"].as_array().unwrap().iter().find(|i| i["id"] == big.as_str()).cloned();
    let listed = item(&v).expect("the big item is listed");
    assert_eq!(listed["fields_clipped"], json!(true));
    assert!(listed["summary"].as_str().unwrap().len() < 8_100);
    // The item route serves it whole (the phone signs from there).
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/queue/{big}"), "", "").await;
    assert_eq!(code, 200);
    assert_eq!(j(&b)["summary"].as_str().unwrap().len(), 20_000);
    // The snapshot: its own lists, the same caps.
    let (code, _, b) = t.req(&c, "GET", &snap, "", "").await;
    assert_eq!(code, 200, "{}", b.chars().take(300).collect::<String>());
    assert!(b.len() <= RESPONSE_CAP, "{} bytes", b.len());
    let v = j(&b);
    assert_eq!((v["pending"].as_array().unwrap().len(), &v["pending_more"]), (100, &json!(true)));
    assert_eq!((v["lines"].as_array().unwrap().len(), &v["lines_more"]), (50, &json!(true)));
    let open = v["needs_you"]["open"].as_array().unwrap();
    assert!(open.len() < 100 && !open.is_empty() && v["needs_you"]["open_more"] == json!(true), "{} entries", open.len());
    assert!(v["pending"].as_array().unwrap().iter().any(|i| i["id"] == big.as_str() && i["fields_clipped"] == json!(true)));
}

/// 0.7.2b caps: a queue item whose stored object is over `PHONE_HASHED_MAX` as JSON (its
/// payload is hashed, so it can't be cut) is listed and served `too_large` with its long
/// strings clipped, and decide, a batch item, revise and done on it give
/// `409 too_long_for_phone` and change nothing. An item just under the limit is served
/// whole and can be decided.
#[tokio::test]
async fn an_oversized_queue_item_is_too_large_and_refuses_every_intent() {
    use super::intents::{batch_parts, decide_parts, done_parts, revise_parts};
    use super::v1_intent_tests::intent;
    use crate::app::PHONE_HASHED_MAX;
    let (t, c) = setup("b2-too-large").await;
    let ws = t.a.1.clone();
    let add = |summary: &str, payload: String, manual: bool| {
        let out = t.app.queue_add(&crate::app::orch_key(&t.a.0), &json!({"type": "post_pin", "line": "C", "summary": summary, "payload": "board: tests", "risk": "low",
            "tldr": summary, "recommend": "approve", "why": "tests"}), vec![]).unwrap();
        let id = out.split_whitespace().nth(1).unwrap().to_string();
        let mut st = t.app.store.lock().unwrap();
        let i = st.queue.iter_mut().find(|i| i.id == id).unwrap();
        i.payload = payload;
        if manual {
            i.who_executes = "user".into();
            i.status = "approved".into();
        }
        let h = crate::queue::content_hash(i);
        (id, h)
    };
    let size = |id: &str| serde_json::to_vec(t.app.store.lock().unwrap().queue.iter().find(|i| i.id == id).unwrap()).unwrap().len();
    let (big, bh) = add("Pin the big one", format!("big {}", "b".repeat(PHONE_HASHED_MAX)), false);
    assert!(size(&big) > PHONE_HASHED_MAX);
    // Just under: the payload fills the item to PHONE_HASHED_MAX - 100 bytes as JSON.
    let (small, _) = add("Pin the small one", String::new(), false);
    let pad = PHONE_HASHED_MAX - 100 - size(&small);
    t.app.store.lock().unwrap().queue.iter_mut().find(|i| i.id == small).unwrap().payload = "p".repeat(pad);
    let sh = crate::queue::content_hash(t.app.store.lock().unwrap().queue.iter().find(|i| i.id == small).unwrap());
    assert!(size(&small) <= PHONE_HASHED_MAX);
    let (done_id, dh) = add("Do the big one by hand", format!("manual {}", "m".repeat(PHONE_HASHED_MAX)), true);
    // The list and the item route mark the big ones and clip them; the small one is whole.
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/queue?limit=200"), "", "").await;
    assert_eq!(code, 200, "{b}");
    let list = j(&b);
    let find = |id: &str| list["data"].as_array().unwrap().iter().find(|i| i["id"] == id).cloned().unwrap();
    for id in [&big, &done_id] {
        let i = find(id);
        assert_eq!((&i["too_large"], &i["fields_clipped"]), (&json!(true), &json!(true)), "{id}");
        assert!(i["payload"].as_str().unwrap().len() <= crate::events::MAX_FIELD + 64, "the payload is clipped");
    }
    let s = find(&small);
    assert!(s.get("too_large").is_none() && s["payload"].as_str().unwrap().len() == pad, "the small item is whole");
    let (code, _, b) = t.req(&c, "GET", &format!("/api/v1/workspaces/{ws}/queue/{big}"), "", "").await;
    assert_eq!((code, &j(&b)["too_large"]), (200, &json!(true)), "{b}");
    // Every intent on a too-large item: 409 too_long_for_phone, nothing changes.
    let before = t.app.store.lock().unwrap().queue.clone();
    let w = |p: &str| format!("/api/v1/workspaces/{ws}{p}");
    let cases = [
        ("POST", w(&format!("/queue/{big}/decision")), "decide", decide_parts(&big, "approve", "", &bh, ""), json!({"decision": "approve", "payload_hash": bh}).to_string()),
        ("POST", w("/queue/decisions"), "batch", batch_parts(&[(&big, "approve", &bh, "")]), json!({"items": [{"item_id": big, "decision": "approve", "payload_hash": bh}]}).to_string()),
        ("POST", w(&format!("/queue/{big}/revisions")), "revise", revise_parts(&big, &bh, "board: shorter"), json!({"base_hash": bh, "payload": "board: shorter"}).to_string()),
        ("POST", w(&format!("/queue/{done_id}/done")), "done", done_parts(&done_id, &dh), json!({"files_hash": dh}).to_string()),
    ];
    for (method, path, kind, parts, body) in cases {
        let (code, v) = intent(&t, &c, method, &path, kind, Some(&ws), &parts, &body).await;
        assert_eq!((code, v["error"].as_str()), (409, Some("too_long_for_phone")), "{kind}: {v}");
    }
    let after = t.app.store.lock().unwrap().queue.clone();
    assert_eq!(serde_json::to_string(&before).unwrap(), serde_json::to_string(&after).unwrap(), "a refused intent changed the queue");
    // The item just under the limit is decided as usual.
    let (code, v) = intent(&t, &c, "POST", &w(&format!("/queue/{small}/decision")), "decide", Some(&ws), &decide_parts(&small, "approve", "", &sh, ""), &json!({"decision": "approve", "payload_hash": sh}).to_string()).await;
    assert_eq!((code, v["status"].as_str()), (200, Some("approved")), "{v}");
}
