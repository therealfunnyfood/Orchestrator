//! Response size caps (0.7.2b "Response size caps", Atlas C7, and the orchestrator's three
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
    let fill = |p: &str| p.replace("{ws}", &ws).replace("{t}", "big-thread").replace("{mid}", "1").replace("{item}", "none").replace("{id}", "none");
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
    // The list routes page instead of refusing; the notes (1 MB brief) have nothing to page.
    for p in ["/workspaces/{ws}/threads/{t}/messages", "/workspaces/{ws}/needs", "/needs", "/workspaces/{ws}/threads/{t}/messages/{mid}/text"] {
        assert!(paged.contains(&p), "{p} wasn't served: refused {refused:?}");
    }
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
    assert!(refused.contains(&"/workspaces/{ws}/notes"), "the 1 MB notes weren't refused: {refused:?}");
    // /state embeds the 1.2 MB of lines whole (its own caps aren't built yet): refused, not cut.
    assert!(refused.contains(&"/workspaces/{ws}/state"), "{refused:?}");
}
