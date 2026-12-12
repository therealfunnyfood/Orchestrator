//! End-to-end tests of the `/api/v1/events` stream's split-secret redaction (C5): agent
//! output goes through the real hub (`translate`, `turn_start`, `turn_end`, `broadcast`)
//! and comes out of the real router as SSE, read by a signed client.

use super::clients::tests::sign;
use super::v1_tests::{serve, C, T};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// An open, signed SSE stream.
pub struct Stream {
    s: tokio::net::TcpStream,
    raw: String,
}

/// Opens `target` (may carry `?ws=&types=`) for `c`, and waits for the 200: by then the
/// stream has subscribed to the hub, so nothing broadcast after this is missed.
pub async fn open(t: &T, c: &C, target: &str) -> Stream {
    let ts = crate::store::now() as i64;
    let n = super::v1_tests::nonce();
    let msg = super::clients::req_string(&t.install, &c.id, "GET", target, &crate::phone::sha256_hex(""), &ts.to_string(), &n);
    let mut s = tokio::net::TcpStream::connect(("127.0.0.1", t.port)).await.unwrap();
    let req = format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Orch-Sig v=1,client={},ts={ts},nonce={n},sig={}\r\n\r\n", t.port, c.id, sign(&c.sk, &msg));
    s.write_all(req.as_bytes()).await.unwrap();
    let mut st = Stream { s, raw: String::new() };
    st.read_while(|r| !r.contains("\r\n\r\n")).await;
    assert!(st.raw.starts_with("HTTP/1.1 200"), "{}", st.raw);
    st
}

/// The SSE text in a raw HTTP reply so far (de-chunked).
fn sse_text(raw: &str) -> String {
    super::v1_tests::dechunk(raw.split_once("\r\n\r\n").map_or("", |(_, b)| b))
}

impl Stream {
    /// Reads while `more(raw reply so far)`, until the server closes; 20 s at most.
    async fn read_while(&mut self, more: impl Fn(&str) -> bool) {
        let mut buf = vec![0u8; 65536];
        let end = tokio::time::Instant::now() + std::time::Duration::from_secs(20);
        while more(&self.raw) {
            assert!(tokio::time::Instant::now() < end, "timed out; got: {}", self.raw);
            if let Ok(Ok(k)) = tokio::time::timeout(std::time::Duration::from_millis(500), self.s.read(&mut buf)).await {
                if k == 0 {
                    break;
                }
                self.raw.push_str(&String::from_utf8_lossy(&buf[..k]));
            }
        }
    }

    /// Reads until the SSE text contains `needle` (or the stream closes), then returns
    /// every event so far as (event name, data).
    pub async fn until(&mut self, needle: &str) -> Vec<(String, Value)> {
        self.read_while(|r| !sse_text(r).contains(needle)).await;
        parse(&sse_text(&self.raw))
    }
}

fn parse(sse: &str) -> Vec<(String, Value)> {
    let mut out = vec![];
    for block in sse.replace("\r\n", "\n").split("\n\n") {
        let (mut name, mut data) = (String::new(), String::new());
        for line in block.lines() {
            if let Some(v) = line.strip_prefix("event:") {
                name = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("data:") {
                data.push_str(v.strip_prefix(' ').unwrap_or(v));
            }
        }
        if !name.is_empty() {
            out.push((name, serde_json::from_str(&data).unwrap_or(Value::Null)));
        }
    }
    out
}

/// What the client saw of one turn: its `turn_delta` texts, joined.
fn joined(evs: &[(String, Value)], ws: &str, turn: &str) -> String {
    evs.iter().filter(|(n, d)| n == "turn_delta" && d["ws"] == ws && d["turn_id"] == turn).map(|(_, d)| d["text"].as_str().unwrap_or("").to_string()).collect()
}

/// Agent output for one turn on `key`, through the hub as the CLI reader sends it.
fn agent_turn(t: &T, key: &str, turn: &str, parts: &[&str]) {
    t.app.hub.turn_start(key, turn);
    for p in parts {
        t.app.hub.translate(key, &json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": p}}}));
    }
    t.app.hub.turn_end(key);
}

/// The last event of a test: an item in workspace A.
fn sentinel(t: &T, tag: &str) {
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.a.1, "event": "item_created", "text": tag}));
}

/// Every char boundary of `s` strictly inside it.
fn cuts(s: &str) -> Vec<usize> {
    (1..s.len()).filter(|&i| s.is_char_boundary(i)).collect()
}

/// C5 end to end: the shared token split across deltas at every offset (two and three
/// chunks) never goes out in clear, and the joined text is the redacted whole.
/// Mutations killed: no hold, the stream not pushing deltas, no flush at turn_ended.
#[tokio::test]
async fn stream_redacts_a_token_split_across_deltas() {
    let t = serve("sse-split").await;
    let c = t.pair(70, &[(&t.a.1, &["read"])], false);
    let tok = t.app.token.clone();
    let whole = format!("before {tok} after");
    let mut splits: Vec<Vec<&str>> = cuts(&whole).into_iter().map(|i| vec![&whole[..i], &whole[i..]]).collect();
    for i in (7..7 + tok.len()).step_by(5) {
        for j in (i + 1..whole.len()).step_by(7) {
            splits.push(vec![&whole[..i], &whole[i..j], &whole[j..]]);
        }
    }
    let mut st = open(&t, &c, "/api/v1/events").await;
    for (k, parts) in splits.iter().enumerate() {
        agent_turn(&t, &t.a.1, &format!("turn-split-{k:04}"), parts);
    }
    sentinel(&t, "END-split");
    let evs = st.until("END-split").await;
    for (k, parts) in splits.iter().enumerate() {
        let turn = format!("turn-split-{k:04}");
        let got = joined(&evs, &t.a.1, &turn);
        assert_eq!(got, "before [redacted] after", "split {parts:?}");
        assert!(evs.iter().any(|(n, d)| n == "turn_ended" && d["turn_id"] == turn.as_str()), "no turn_ended for {turn}");
    }
    let all: String = evs.iter().map(|(_, d)| d.to_string()).collect();
    for w in tok.as_bytes().windows(8) {
        assert!(!all.contains(std::str::from_utf8(w).unwrap()), "a piece of the token went out");
    }
}

/// MED 1 (review-072-sse): a stream whose `types` leave out `turn_ended` still gets each
/// turn's held tail, and no `turn_ended`.
#[tokio::test]
async fn a_type_filter_without_turn_ended_still_flushes() {
    let t = serve("sse-types").await;
    let c = t.pair(71, &[(&t.a.1, &["read"])], false);
    let tok = t.app.token.clone();
    let mut st = open(&t, &c, "/api/v1/events?types=turn_delta,item_created").await;
    agent_turn(&t, &t.a.1, "turn-short-1", &[&format!("before {}", &tok[..20]), &format!("{} after", &tok[20..])]);
    agent_turn(&t, &t.a.1, "turn-short-2", &["hi"]);
    sentinel(&t, "END-types");
    let evs = st.until("END-types").await;
    assert_eq!(joined(&evs, &t.a.1, "turn-short-1"), "before [redacted] after");
    assert_eq!(joined(&evs, &t.a.1, "turn-short-2"), "hi");
    assert!(evs.iter().all(|(n, _)| n == "turn_delta" || n == "item_created"), "{evs:?}");
}

/// C5 with a vault secret whose JSON-escaped form (which agent output holds when it
/// prints JSON) is longer than the token: split at every offset, raw and escaped, it comes
/// out as `[secret:NAME]`. Mutation killed: the hold ignoring the escaped length.
#[tokio::test]
async fn stream_redacts_a_long_escaped_vault_secret() {
    let t = serve("sse-vault").await;
    let c = t.pair(72, &[(&t.a.1, &["read"])], false);
    let raw = format!("Q{}é{}", "\"\\".repeat(12), "v".repeat(10));
    let esc = serde_json::to_string(&raw).unwrap().trim_matches('"').to_string();
    assert!(raw.len() < t.app.token.len() && esc.len() > t.app.token.len() + 2, "{} {}", raw.len(), esc.len());
    t.app.vault.set(&t.a.0, "STREAM_SPLIT_SECRET", &raw, "approved").unwrap();
    let mut st = open(&t, &c, "/api/v1/events").await;
    let mut turns = vec![];
    for (form, s) in [("raw", &raw), ("esc", &esc)] {
        let whole = format!("x {s} y");
        for i in cuts(&whole) {
            let turn = format!("turn-{form}-{i:03}");
            agent_turn(&t, &t.a.1, &turn, &[&whole[..i], &whole[i..]]);
            turns.push(turn);
        }
    }
    sentinel(&t, "END-vault");
    let evs = st.until("END-vault").await;
    for turn in &turns {
        assert_eq!(joined(&evs, &t.a.1, turn), "x [secret:STREAM_SPLIT_SECRET] y", "{turn}");
    }
}

/// C4 + C5: two workspaces' orchestrators streaming the same turn id at once, interleaved,
/// each get their own text back. Mutations killed: the key without `ws`, no `ws` field.
#[tokio::test]
async fn two_workspaces_with_one_turn_id_stay_apart() {
    let t = serve("sse-2ws").await;
    let c = t.pair(73, &[(&t.a.1, &["read"]), (&t.b.1, &["read"])], false);
    let tok = t.app.token.clone();
    let mut st = open(&t, &c, "/api/v1/events").await;
    let (a, b) = (t.a.1.clone(), t.b.1.clone());
    t.app.hub.turn_start(&a, "turn-same-0001");
    t.app.hub.turn_start(&b, "turn-same-0001");
    let d = |k: &str, s: &str| t.app.hub.translate(k, &json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": s}}}));
    d(&a, &format!("A one {}", &tok[..20]));
    d(&b, "B one ");
    d(&a, &format!("{} A two", &tok[20..]));
    d(&b, "B two");
    t.app.hub.turn_end(&a);
    t.app.hub.turn_end(&b);
    sentinel(&t, "END-2ws");
    let evs = st.until("END-2ws").await;
    assert_eq!(joined(&evs, &a, "turn-same-0001"), "A one [redacted] A two");
    assert_eq!(joined(&evs, &b, "turn-same-0001"), "B one B two");
}

/// Threads `names` in workspace A, so their events reach a v1 stream.
fn threads_in_a(t: &T, names: &[String]) {
    let mut st = t.app.store.lock().unwrap();
    for n in names {
        st.threads.push(crate::store::ThreadRow { name: n.clone(), workspace: t.a.0.clone(), ..Default::default() });
    }
}

/// One streamed text chunk of the turn running on `key`, through the hub's producer.
fn cli_delta(t: &T, key: &str, text: &str) {
    t.app.hub.translate(key, &json!({"type": "stream_event", "event": {"type": "content_block_delta", "delta": {"type": "text_delta", "text": text}}}));
}

/// MED 2 (review-072-sse): over 64 open turns, the least recently used one is evicted and
/// sends no more deltas (its held text, mid-secret, is never sent without its start); a
/// recently used turn keeps streaming. Shown before the fix: 20 of the token's 40 chars.
/// (K2: the turns run through the hub's producer, one thread each, as a CLI's would.)
#[tokio::test]
async fn the_turn_cap_evicts_the_oldest_and_fails_closed() {
    let t = serve("sse-cap").await;
    let c = t.pair(74, &[(&t.a.1, &["read"])], false);
    let tok = t.app.token.clone();
    let ws = t.a.1.clone();
    let fill: Vec<String> = (0..63).map(|i| format!("cap-fill-{i:02}")).collect();
    let (victim, keep) = ("cap-victim".to_string(), "cap-keep".to_string());
    threads_in_a(&t, &[vec![victim.clone(), keep.clone()], fill.clone()].concat());
    let mut st = open(&t, &c, "/api/v1/events?types=turn_delta,item_created").await;
    t.app.hub.turn_start(&victim, "turn-victim");
    cli_delta(&t, &victim, &format!("before {}", &tok[..20]));
    t.app.hub.turn_start(&keep, "turn-keep");
    cli_delta(&t, &keep, "keep one ");
    for f in &fill[..62] {
        t.app.hub.turn_start(f, &format!("turn-{f}"));
        cli_delta(&t, f, "f");
    }
    // 64 open; touch keep, so the victim is the least recently used.
    cli_delta(&t, &keep, "keep two ");
    t.app.hub.turn_start(&fill[62], &format!("turn-{}", fill[62]));
    cli_delta(&t, &fill[62], "f");
    cli_delta(&t, &victim, &format!("{} after {}", &tok[20..], "y".repeat(60)));
    cli_delta(&t, &keep, "keep three");
    t.app.hub.turn_end(&victim);
    t.app.hub.turn_end(&keep);
    sentinel(&t, "END-cap");
    let evs = st.until("END-cap").await;
    let all: String = evs.iter().map(|(_, d)| d.to_string()).collect();
    assert!(!all.contains(&tok[20..30]) && !all.contains(&tok[..10]), "part of the token went out: {}", joined(&evs, &ws, "turn-victim"));
    assert_eq!(joined(&evs, &ws, "turn-victim"), "", "an evicted turn sends nothing more");
    assert_eq!(joined(&evs, &ws, "turn-keep"), "keep one keep two keep three");
}

/// LOW 1 / MED 2: a turn this stream didn't see from `n = 1`, or one with a gap in `n`
/// (deltas lost), sends no more deltas: text from before the gap is never glued to text
/// after it, and a secret's later part never goes out alone. (K2: through the hub's
/// producer; joined = the stream opened after n = 1; the gap = the stream lagged, losing
/// n = 2. The test runs on one thread, so the stream reads nothing during the burst.)
#[tokio::test]
async fn a_turn_joined_midway_or_with_a_gap_sends_nothing_more() {
    let t = serve("sse-gap").await;
    let c = t.pair(75, &[(&t.a.1, &["read"])], false);
    let tok = t.app.token.clone();
    let ws = t.a.1.clone();
    let (gap, late, ok) = ("gap-gap".to_string(), "gap-late".to_string(), "gap-ok".to_string());
    threads_in_a(&t, &[gap.clone(), late.clone(), ok.clone()]);
    let pad = "z".repeat(60);
    // Joined mid-way: n = 1 went out before this stream opened.
    t.app.hub.turn_start(&late, "turn-late");
    cli_delta(&t, &late, &format!("before {}", &tok[..20]));
    let mut st = open(&t, &c, "/api/v1/events").await;
    t.app.hub.turn_start(&gap, "turn-gap");
    cli_delta(&t, &gap, &format!("before {}", &tok[..20]));
    sentinel(&t, "SEEN-1");
    st.until("SEEN-1").await;
    // n = 2 (holding tok[20..30]) is lost: more lines than the hub keeps, no await between.
    cli_delta(&t, &gap, &tok[20..30]);
    for _ in 0..9000 {
        t.app.hub.broadcast(json!({"kind": "toast", "text": "burst"}));
    }
    cli_delta(&t, &gap, &format!("{} after {pad}", &tok[30..]));
    cli_delta(&t, &gap, "more");
    cli_delta(&t, &late, &format!("{} after {pad}", &tok[20..]));
    t.app.hub.turn_start(&ok, "turn-ok");
    cli_delta(&t, &ok, "fine");
    for k in [&gap, &late, &ok] {
        t.app.hub.turn_end(k);
    }
    sentinel(&t, "END-gap");
    let evs = st.until("END-gap").await;
    let all: String = evs.iter().map(|(_, d)| d.to_string()).collect();
    assert!(!all.contains(&tok[..10]) && !all.contains(&tok[30..40]) && !all.contains(&tok[20..30]), "part of the token went out: {all}");
    assert_eq!(joined(&evs, &ws, "turn-gap"), "");
    assert_eq!(joined(&evs, &ws, "turn-late"), "");
    assert_eq!(joined(&evs, &ws, "turn-ok"), "fine");
    assert_eq!(evs.iter().filter(|(n, _)| n == "turn_ended").count(), 3, "turn_ended still goes out");
}

/// review-072b2-s2b MED 3 (probe RP4: a 900 KiB payload gave a 922,211-byte event): no
/// event is over its bound. A queue item too large for the phone, added for real
/// (`queue_add` sends `item_created`), is marked `too_large` with its strings clipped, as
/// the list marks it; an item under the limit with one long field is clipped but not
/// `too_large`; a small one goes out whole (the twin). Any other event's long text is
/// clipped too, and an event still over `EVENT_MAX` once clipped becomes `resync`, never a
/// cut event, and the stream goes on.
#[tokio::test]
async fn no_event_is_over_its_bound() {
    use crate::events::MAX_FIELD;
    let t = serve("sse-size").await;
    let c = t.pair(76, &[(&t.a.1, &["read"])], false);
    let key = crate::app::orch_key(&t.a.0);
    let mut st = open(&t, &c, "/api/v1/events").await;
    let add = |summary: &str, payload: String| {
        let out = t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": summary, "payload": payload, "risk": "low",
            "tldr": summary, "recommend": "approve", "why": "tests"}), vec![]).unwrap();
        out.split_whitespace().nth(1).unwrap().to_string()
    };
    let big = add("Pin the big one", format!("big {}", "b".repeat(900 * 1024)));
    let stored = |id: &str| serde_json::to_vec(t.app.store.lock().unwrap().queue.iter().find(|i| i.id == id).unwrap()).unwrap().len();
    assert!(stored(&big) > crate::app::PHONE_HASHED_MAX);
    let long = add("Pin the long one", format!("long {}", "l".repeat(3 * MAX_FIELD)));
    let small = add("Pin the small one", "board: small".into());
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.a.1, "event": "needs_you", "tldr": "n".repeat(4 * MAX_FIELD)}));
    // An item the store no longer has (removed before the stream got to it): its own copy
    // is measured (fail closed).
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.a.1, "event": "item_created", "item": {"id": "q-gone", "payload": "g".repeat(600 * 1024)}}));
    // Many fields just under the clip: over EVENT_MAX however each is clipped.
    let many: Vec<String> = (0..120).map(|i| format!("{i:03}{}", "m".repeat(MAX_FIELD - 8))).collect();
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.a.1, "event": "digest", "lines": many}));
    sentinel(&t, "END-size");
    let evs = st.until("END-size").await;
    // Every event as sent (the raw `data:` text) is within EVENT_MAX.
    let longest = sse_text(&st.raw).lines().filter_map(|l| l.strip_prefix("data:")).map(str::len).max().unwrap_or(0);
    assert!(longest <= super::v1_events::EVENT_MAX, "an event of {longest} bytes");
    let item = |id: &str| evs.iter().find(|(n, d)| n == "item_created" && d["item"]["id"] == id).map(|(_, d)| d.clone()).unwrap_or_else(|| panic!("no item_created for {id}: {evs:?}"));
    let b = item(&big);
    assert_eq!((&b["item"]["too_large"], &b["item"]["fields_clipped"], &b["fields_clipped"]), (&json!(true), &json!(true), &json!(true)), "{}", b.to_string().len());
    assert!(b.to_string().len() < 64 * 1024, "the big item's event is {} bytes", b.to_string().len());
    let g = item("q-gone");
    assert_eq!((&g["item"]["too_large"], &g["fields_clipped"]), (&json!(true), &json!(true)), "{}", g.to_string().len());
    let l = item(&long);
    assert!(l["item"].get("too_large").is_none() && l["fields_clipped"] == json!(true), "{l}");
    assert!(l["item"]["payload"].as_str().unwrap().len() <= MAX_FIELD + 64, "the long payload is clipped");
    let s = item(&small);
    assert!(s.get("fields_clipped").is_none() && s["item"].get("too_large").is_none() && s["item"]["payload"] == "board: small", "{s}");
    // The queue items above are Needs-you entries too (their own `needs_you` has no `tldr`).
    let n = evs.iter().find(|(n, d)| n == "needs_you" && d.get("tldr").is_some()).map(|(_, d)| d.clone()).expect("needs_you");
    assert!(n["tldr"].as_str().unwrap().len() <= MAX_FIELD + 64 && n["fields_clipped"] == json!(true), "{}", n.to_string().len());
    assert!(evs.iter().all(|(n, _)| n != "digest"), "an event over EVENT_MAX went out");
    assert!(evs.iter().any(|(n, _)| n == "resync"), "no resync in its place: {:?}", evs.iter().map(|(n, _)| n).collect::<Vec<_>>());
    let log = std::fs::read_to_string(t.app.paths.data_dir.join("orchestrator.log")).unwrap_or_default();
    assert!(log.contains("v1 events: a digest event was"), "the resync is this cap's, not a lag's: {log}");
}

/// needs_you and needs_you_changed come from every workspace kind, and the stream gives a
/// workspace's ones only to clients with a scope there. Mutation killed: the scope check
/// in `visible` dropped.
#[tokio::test]
async fn needs_events_from_a_development_workspace_reach_only_clients_with_its_scope() {
    let t = serve("sse-needs-dev").await;
    let a_only = t.pair(71, &[(&t.a.1, &["read"])], false);
    let b_read = t.pair(72, &[(&t.b.1, &["read"])], false);
    t.app.store.lock().unwrap().notes_mut(&t.b.0).kind = "development".into();
    assert!(!t.app.is_business(&t.b.0));
    let mut sa = open(&t, &a_only, "/api/v1/events").await;
    let mut sb = open(&t, &b_read, "/api/v1/events").await;
    let id = t.app.need_add(crate::needs::Need { workspace: t.b.0.clone(), kind: "heads_up".into(), title: "NEEDS-DEV-B".into(), tldr: "NEEDS-DEV-B".into(),
        priority: "today".into(), source: t.b.1.clone(), ..Default::default() });
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.b.1, "event": "item_created", "text": "END-needs-b"}));
    sentinel(&t, "END-needs-a");
    let evs = sb.until("END-needs-b").await;
    let ny: Vec<&Value> = evs.iter().filter(|(n, _)| n == "needs_you").map(|(_, d)| d).collect();
    assert!(ny.len() == 1 && ny[0]["ref"] == id.as_str() && ny[0]["priority"] == "today" && ny[0]["text"] == "NEEDS-DEV-B" && ny[0]["ws"] == t.b.1.as_str(), "{evs:?}");
    assert!(evs.iter().any(|(n, d)| n == "needs_you_changed" && d["count"] == 1 && d["ws"] == t.b.1.as_str()), "{evs:?}");
    let evs = sa.until("END-needs-a").await;
    assert!(!evs.iter().any(|(_, d)| d["ws"] == t.b.1.as_str()) && !sse_text(&sa.raw).contains("NEEDS-DEV-B"), "{evs:?}");
}

/// 0.7.3 (api-design §8 "No PC paths in queue items"): the `item_created` event's queue
/// item carries its attachments by name and SHA-256, never by PC path, as the GET routes
/// serve them.
#[tokio::test]
async fn item_created_carries_no_attachment_path() {
    let t = serve("sse-paths").await;
    let c = t.pair(77, &[(&t.a.1, &["read"])], false);
    let key = crate::app::orch_key(&t.a.0);
    let mut st = open(&t, &c, "/api/v1/events?types=item_created").await;
    let dir = std::env::temp_dir().join(format!("orch-sse-paths-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let pic = dir.join("chart.png");
    std::fs::write(&pic, b"chart bytes").unwrap();
    let out = t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": "s", "payload": "p", "risk": "low",
        "tldr": "s", "recommend": "approve", "why": "w"}), vec![pic.to_string_lossy().into()]).unwrap();
    let id = out.split_whitespace().nth(1).unwrap().to_string();
    t.app.hub.broadcast(json!({"kind": "business", "ws": t.a.1, "event": "item_created", "text": "END-paths"}));
    let evs = st.until("END-paths").await;
    let _ = std::fs::remove_dir_all(&dir);
    let ev = evs.iter().find(|(n, d)| n == "item_created" && d["item"]["id"] == id.as_str()).map(|(_, d)| d.clone()).expect("item_created");
    let mut found = vec![];
    super::v1b2_paths_tests::paths(&ev, "", &mut found);
    assert!(found.is_empty(), "paths in item_created: {found:?}");
    // The twin: the attachment is still there, by name and hash.
    let a = &ev["item"]["attachments"][0];
    assert_eq!((a["name"].as_str(), a["sha256"].as_str()), (Some("chart.png"), Some(crate::phone::sha256_hex("chart bytes").as_str())), "{ev}");
}
