//! K2 tests: the bus sink (docs/plan-scrub-sink.md §2.2, §4 K2). The producer (`Hub`)
//! scrubs streamed deltas once; /ws (`web::ws_lines`) and v1 (`v1_events::v1_line`) only
//! apply the gap rule. Goldens compare the new path with 2680a21's consumers (copied below
//! as `old_*`), fed the bus lines 2680a21's producer sent.

use super::*;
use crate::api::clients::Client;
use crate::events::Hub;
use crate::vault::tests::leak;
use serde_json::{json, Value};

fn scratch(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("orch-sink-{tag}-{}", rand::random::<u64>()))
}

fn hub_with(sec: Secrets, tag: &str) -> (Hub, std::path::PathBuf) {
    let d = scratch(tag);
    (Hub::with_secrets(d.join("t"), d.join("m"), Arc::new(sec)), d)
}

fn cli_delta(text: &str) -> Value {
    json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}})
}

fn cli_message_start() -> Value {
    json!({"type": "stream_event", "event": {"type": "message_start"}})
}

fn drain(rx: &mut tokio::sync::broadcast::Receiver<String>) -> Vec<String> {
    let mut out = vec![];
    while let Ok(l) = rx.try_recv() {
        out.push(l);
    }
    out
}

fn parse(l: &str) -> Value {
    serde_json::from_str(l).unwrap()
}

/// The text the bus (or a feed) carried in `turn`'s deltas on `key`, the flush included.
fn delta_text(lines: &[String], key: &str, turn: &str) -> String {
    lines.iter().map(|l| parse(l)).filter(|v| v["kind"] == "delta" && v["thread"] == key && v["turn_id"] == turn)
        .map(|v| v["text"].as_str().unwrap().to_string()).collect()
}

/// The char boundaries strictly inside `s`.
fn cuts(s: &str) -> Vec<usize> {
    s.char_indices().map(|(i, _)| i).filter(|&i| i > 0).collect()
}

/// Run one turn of `parts` on `key` (a `message_start` before part `msg_at`, if any) and
/// return the bus lines.
fn run_turn(hub: &Hub, rx: &mut tokio::sync::broadcast::Receiver<String>, key: &str, turn: &str, parts: &[&str], msg_at: Option<usize>) -> Vec<String> {
    hub.turn_start(key, turn);
    for (i, p) in parts.iter().enumerate() {
        if msg_at == Some(i) {
            hub.translate(key, &cli_message_start());
        }
        assert!(hub.translate(key, &cli_delta(p)).is_empty());
    }
    hub.turn_end(key);
    drain(rx)
}

/// A secret split at every char boundary over 2, 3 and 4 deltas never reaches the bus:
/// plain ASCII, non-ASCII, a quote and a backslash (escaped form longer than raw), the API
/// token, an MCP secret, and a split across a part boundary. Each turn's text on the bus is
/// the redacted whole.
#[test]
fn secret_split_never_on_bus() {
    let (plain, uni, quoted, token) = ("busplain_Q7wE4rT9yU2i", "bus_héllo_wörld_Zx9ü", "bus\"quote\\slash_K3m", "bus_api_token_ABCDEFGHIJKLMNOP0123");
    let (hub, dir) = hub_with(Secrets::fixed(&[("VAULT_A", plain), ("VAULT_U", uni), ("VAULT_Q", quoted)], Some(token)), "split");
    let mcp = hub.secrets().mcp_set("worker");
    let mut rx = hub.subscribe_all();
    let key = "sink-split";
    for (c, secret) in [plain, uni, quoted, token, mcp.as_str()].into_iter().enumerate() {
        let whole = format!("pre {secret} post");
        let want = hub.secrets().redact(&whole);
        assert!(!want.contains(secret));
        let ks = cuts(&whole);
        let mut check = |turn: String, parts: Vec<&str>, msg_at: Option<usize>| {
            let lines = run_turn(&hub, &mut rx, key, &turn, &parts, msg_at);
            assert_eq!(leak(&lines.concat(), secret), None, "{turn} {parts:?}: {lines:?}");
            if msg_at.is_none() {
                assert_eq!(delta_text(&lines, key, &turn), want, "{turn} {parts:?}");
            }
        };
        for &i in &ks {
            check(format!("c{c}-{i}"), vec![&whole[..i], &whole[i..]], None);
            // Across a part boundary: the first part's held tail is context only.
            check(format!("p{c}-{i}"), vec![&whole[..i], &whole[i..]], Some(1));
            for &j in ks.iter().filter(|&&j| j > i) {
                check(format!("c{c}-{i}-{j}"), vec![&whole[..i], &whole[i..j], &whole[j..]], None);
            }
        }
        for &i in ks.iter().step_by(3) {
            for &j in ks.iter().filter(|&&j| j > i).step_by(3) {
                for &k in ks.iter().filter(|&&k| k > j).step_by(3) {
                    check(format!("c{c}-{i}-{j}-{k}"), vec![&whole[..i], &whole[i..j], &whole[j..k], &whole[k..]], None);
                }
            }
        }
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// M16: a delta with no running turn is never broadcast (it couldn't be tracked).
#[test]
fn no_turn_delta_never_broadcast() {
    let (hub, dir) = hub_with(Secrets::fixed(&[("NT", "noturn_secret_77")], None), "noturn");
    let mut rx = hub.subscribe_all();
    hub.translate("sink-nt", &cli_delta("orphan noturn_sec"));
    assert_eq!(drain(&mut rx), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(dir);
}

/// The producer's held text goes on the bus before `turn_ended`.
#[test]
fn flush_before_turn_ended() {
    let (hub, dir) = hub_with(Secrets::fixed(&[("FB", "flushbefore_secret_1")], None), "flush");
    let mut rx = hub.subscribe_all();
    let lines = run_turn(&hub, &mut rx, "sink-fb", "f1", &["abc"], None);
    let vs: Vec<Value> = lines.iter().map(|l| parse(l)).collect();
    let flush = vs.iter().position(|v| v["kind"] == "delta" && v["flush"] == true).expect("a flush");
    let ended = vs.iter().position(|v| v["event"] == "turn_ended").expect("turn_ended");
    assert!(flush < ended, "{vs:?}");
    assert_eq!((vs[flush]["n"].as_u64(), vs[flush]["text"].as_str()), (Some(2), Some("abc")));
    let _ = std::fs::remove_dir_all(dir);
}

/// A subscriber that lags loses lines, never safety: after the lag its open turns send
/// nothing more, and nothing it sends holds the secret.
#[test]
fn lagging_subscriber_gets_gaps_not_secrets() {
    let secret = "lagsub_Mn4Bv7Cx_qrst";
    let (hub, dir) = hub_with(Secrets::fixed(&[("LAG", secret)], None), "lag");
    let mut rx = hub.subscribe_all();
    let key = "sink-lag";
    hub.turn_start(key, "l1");
    hub.translate(key, &cli_delta(&format!("x {}", &secret[..9])));
    for _ in 0..9000 {
        hub.broadcast(json!({"kind": "toast", "text": "burst"}));
    }
    hub.translate(key, &cli_delta(&format!("{} y", &secret[9..])));
    hub.turn_end(key);
    let mut track = GapTrack::default();
    let mut out = vec![];
    let mut lagged = false;
    loop {
        match rx.try_recv() {
            Ok(l) => out.extend(crate::web::ws_lines(&mut track, l)),
            Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {
                lagged = true;
                track.lagged();
            }
            Err(_) => break,
        }
    }
    assert!(lagged);
    assert_eq!(leak(&out.concat(), secret), None);
    assert!(!out.iter().any(|l| parse(l)["kind"] == "delta"), "no delta after the lag");
    let _ = std::fs::remove_dir_all(dir);
}

/// 200 turns that never end leave at most 64 entries in each tracker: the producer's
/// `StreamScrub`, a /ws feed's and a v1 stream's `GapTrack`.
#[test]
fn trackers_bounded() {
    let (app, ws, _) = crate::app::v1_test_app();
    let key = crate::app::orch_key(&ws);
    let client = reader();
    let mut rx = app.hub.subscribe_all();
    let (mut w, mut v) = (GapTrack::default(), GapTrack::default());
    for i in 0..200 {
        app.hub.turn_start(&key, &format!("never-{i}"));
        app.hub.translate(&key, &cli_delta("some text"));
        for l in drain(&mut rx) {
            crate::api::v1_events::v1_line(&app, &client, true, &l, &None, &None, &mut v);
            crate::web::ws_lines(&mut w, l);
        }
    }
    assert!(app.hub.stream_tracked() <= SCRUB_TURNS_MAX, "{}", app.hub.stream_tracked());
    assert_eq!((w.tracked(), v.tracked()), (SCRUB_TURNS_MAX, SCRUB_TURNS_MAX));
}

/// /ws in production gets the union set: only its chunk boundaries move (a larger hold);
/// the text and every frame's shape stay the same.
#[test]
fn union_hold_chunking_only() {
    let vals = [("UH", "unionhold_secret_9")];
    let token = "union_hold_api_token_0123456789abcdefghij";
    let parts = ["one two ", "unionhold_sec", "ret_9 three four five six seven ", "eight nine ten eleven twelve thirteen"];
    let mut runs = vec![];
    for tok in [None, Some(token)] {
        let (hub, dir) = hub_with(Secrets::fixed(&vals, tok), "union");
        let mut rx = hub.subscribe_all();
        let lines = run_turn(&hub, &mut rx, "sink-u", "u1", &parts, None);
        let mut track = GapTrack::default();
        let out: Vec<String> = lines.into_iter().flat_map(|l| crate::web::ws_lines(&mut track, l)).collect();
        let shapes: std::collections::BTreeSet<Vec<String>> = out.iter().map(|l| parse(l).as_object().unwrap().keys().cloned().collect()).collect();
        runs.push((delta_text(&out, "sink-u", "u1"), shapes, out.len()));
        let _ = std::fs::remove_dir_all(dir);
    }
    assert_eq!(runs[0].0, runs[1].0);
    assert_eq!(runs[0].0, "one two [secret:UH] three four five six seven eight nine ten eleven twelve thirteen");
    assert_eq!(runs[0].1, runs[1].1, "frame shapes");
}

// ---- Goldens: the new path against 2680a21's consumers --------------------------------

/// A step of a scenario on one key.
#[derive(Clone, Copy)]
enum Op<'a> {
    Start(&'a str),
    Delta(&'a str),
    MsgStart,
    Saved(&'a str),
    End,
    /// The feed lags here (both feeds).
    Lag,
    /// The feed misses the next delta line (a gap; at a turn's start: joined mid-turn).
    Skip,
}

#[derive(Clone)]
enum Feed {
    Line(String),
    Lag,
}

/// Run `ops` on `hub` (key `key`): the feed the new producer gives, and the one 2680a21's
/// producer gave (`old_redact`: its per-event redaction; deltas raw-ish, no flush).
fn feeds(hub: &Hub, key: &str, ops: &[Op], old_redact: &dyn Fn(&str) -> String) -> (Vec<Feed>, Vec<Feed>) {
    let mut rx = hub.subscribe_all();
    let (mut new, mut old) = (vec![], vec![]);
    let (mut turn, mut n, mut part): (Option<String>, u64, u64) = (None, 0, 0);
    let mut skip = false;
    for op in ops {
        match *op {
            Op::Start(t) => {
                hub.turn_start(key, t);
                (turn, n, part) = (Some(t.to_string()), 0, 0);
            }
            Op::Delta(text) => {
                hub.translate(key, &cli_delta(text));
                let mut d = json!({"kind": "delta", "thread": key, "text": text});
                if let Some(t) = &turn {
                    n += 1;
                    d["turn_id"] = json!(t);
                    d["n"] = json!(n);
                    d["part"] = json!(part.max(1));
                }
                let lines = drain(&mut rx);
                if std::mem::take(&mut skip) {
                    continue;
                }
                old.push(Feed::Line(old_redact(&d.to_string())));
                new.extend(lines.into_iter().map(Feed::Line));
            }
            Op::MsgStart => {
                hub.translate(key, &cli_message_start());
                part += 1;
                for l in drain(&mut rx) {
                    old.push(Feed::Line(l.clone()));
                    new.push(Feed::Line(l));
                }
            }
            Op::Saved(text) => {
                for ev in hub.translate(key, &json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})) {
                    hub.emit(key, ev);
                }
                for l in drain(&mut rx) {
                    old.push(Feed::Line(l.clone()));
                    new.push(Feed::Line(l));
                }
            }
            Op::End => {
                hub.turn_end(key);
                for l in drain(&mut rx) {
                    if parse(&l)["event"] == "turn_ended" {
                        old.push(Feed::Line(l.clone()));
                    }
                    new.push(Feed::Line(l));
                }
                turn = None;
            }
            Op::Lag => {
                old.push(Feed::Lag);
                new.push(Feed::Lag);
            }
            Op::Skip => skip = true,
        }
    }
    (new, old)
}

/// 2680a21's `StreamScrub::draft_reset` (the consumer-side reset, gone with the bus
/// sink): what the feed's open turns on `thread` hold becomes context only.
fn old_draft_reset(scrub: &mut StreamScrub, thread: &str) {
    for ((w, t, _), e) in scrub.open.iter_mut() {
        if w.is_empty() && t == thread {
            e.ctx = e.held.len();
        }
    }
}

/// 2680a21's `StreamScrub::lagged`: the feed lost lines, so no open turn sends more.
fn old_lagged(scrub: &mut StreamScrub) {
    scrub.open.clear();
}

/// /ws at 2680a21 (`web.rs` `ws_lines`, its scrubber over the vault set `sec`).
fn old_ws_lines(scrub: &mut StreamScrub, sec: &Secrets, line: String) -> Vec<String> {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let kinds = ["\"delta\"", "\"draft_reset\"", "\"turn_ended\"", "\"kind\":\"text\""];
    if !kinds.iter().any(|k| line.contains(k)) {
        return vec![line];
    }
    let Ok(mut v) = serde_json::from_str::<Value>(&line) else { return vec![] };
    let thread = s(&v, "thread").unwrap_or_default();
    match (s(&v, "kind").as_deref(), s(&v, "event").as_deref()) {
        (Some("delta"), _) => {
            let (Some(turn), Some(n)) = (s(&v, "turn_id"), v.get("n").and_then(Value::as_u64)) else { return vec![] };
            let hold = sec.max_len().saturating_sub(1);
            match scrub.push_part("", &thread, &turn, 0, n, &s(&v, "text").unwrap_or_default(), hold, |t| sec.redact(t)) {
                Some(text) => {
                    v["text"] = json!(text);
                    vec![v.to_string()]
                }
                None => vec![],
            }
        }
        (Some("draft_reset" | "text"), _) => {
            old_draft_reset(scrub, &thread);
            vec![line]
        }
        (Some("v1"), Some("turn_ended")) => {
            let turn = s(&v, "turn_id").unwrap_or_default();
            let mut out: Vec<String> = scrub.end("", &thread, &turn, |t| sec.redact(t))
                .map(|(_, n, text)| json!({"kind": "delta", "thread": thread, "turn_id": turn, "n": n, "text": text}).to_string())
                .into_iter().collect();
            out.push(line);
            out
        }
        _ => vec![line],
    }
}

fn run_ws(new: Vec<Feed>, old: Vec<Feed>, sec: &Secrets) -> (Vec<String>, Vec<String>) {
    let (mut track, mut scrub) = (GapTrack::default(), StreamScrub::default());
    let mut a = vec![];
    for f in new {
        match f {
            Feed::Line(l) => a.extend(crate::web::ws_lines(&mut track, l)),
            Feed::Lag => {
                track.lagged();
                a.push("resync".into());
            }
        }
    }
    let mut b = vec![];
    for f in old {
        match f {
            Feed::Line(l) => b.extend(old_ws_lines(&mut scrub, sec, l)),
            Feed::Lag => {
                old_lagged(&mut scrub);
                b.push("resync".into());
            }
        }
    }
    (a, b)
}

const WS_SECRET: &str = "gold_Hk3Lm9Qw2_zyxw";

/// A /ws golden: the new path's frames are byte-identical to 2680a21's, with the vault-only
/// set /ws used then, and hold no part of the secret.
fn ws_golden(tag: &str, ops: &[Op]) -> Vec<String> {
    let vals = [("GOLD", WS_SECRET)];
    let (hub, dir) = hub_with(Secrets::fixed(&vals, None), tag);
    let sec = Secrets::fixed(&vals, None);
    let key = format!("ws-gold-{tag}");
    let (new, old) = feeds(&hub, &key, ops, &|l| sec.redact(l));
    let (a, b) = run_ws(new, old, &sec);
    assert_eq!(a, b, "{tag}: /ws frames differ from 2680a21's");
    assert_eq!(leak(&a.concat(), WS_SECRET), None, "{tag}");
    let _ = std::fs::remove_dir_all(dir);
    a
}

fn deltas(out: &[String]) -> Vec<Value> {
    out.iter().filter(|l| l.as_str() != "resync").map(|l| parse(l)).filter(|v| v["kind"] == "delta").collect()
}

#[test]
fn ws_golden_deltas() {
    let out = ws_golden("deltas", &[Op::Start("t1"), Op::Delta("hello "), Op::Delta("gold_Hk3"), Op::Delta("Lm9Qw2_zyxw there"), Op::Delta(" end"), Op::End]);
    assert_eq!(deltas(&out).iter().map(|v| v["text"].as_str().unwrap()).collect::<String>(), "hello [secret:GOLD] there end");
}

#[test]
fn ws_golden_no_turn_delta() {
    let out = ws_golden("noturn", &[Op::Delta("orphan gold_Hk3Lm9Qw2_zyxw"), Op::Start("t1"), Op::Delta("x"), Op::End]);
    assert_eq!(deltas(&out).iter().map(|v| v["text"].as_str().unwrap()).collect::<String>(), "x");
}

#[test]
fn ws_golden_draft_reset_no_ghost() {
    let out = ws_golden("reset", &[Op::Start("t1"), Op::Delta("abc gold_Hk"), Op::MsgStart, Op::End]);
    assert!(deltas(&out).iter().all(|v| v["text"] == ""), "no ghost text after the draft reset: {out:?}");
}

#[test]
fn ws_golden_saved_text_then_end() {
    let text = "the gold_Hk3Lm9Qw2_zyxw is here";
    let out = ws_golden("saved", &[Op::Start("t1"), Op::Delta(text), Op::Saved(text), Op::End]);
    let at = out.iter().position(|l| parse(l)["kind"] == "text").unwrap();
    assert!(deltas(&out[at..]).is_empty(), "no flush after the saved text: {out:?}");
}

#[test]
fn ws_golden_interrupted() {
    let out = ws_golden("interrupted", &[Op::Start("t1"), Op::Delta("cut off gold_Hk3Lm"), Op::Delta("9Qw2_zyxw mid"), Op::End]);
    assert_eq!(deltas(&out).iter().map(|v| v["text"].as_str().unwrap()).collect::<String>(), "cut off [secret:GOLD] mid");
}

#[test]
fn ws_golden_lag() {
    let out = ws_golden("lag", &[Op::Start("t1"), Op::Delta("a gold_Hk3"), Op::Lag, Op::Delta("Lm9Qw2_zyxw b"), Op::End, Op::Start("t2"), Op::Delta("next"), Op::End]);
    assert!(out.contains(&"resync".to_string()));
    assert!(deltas(&out).iter().all(|v| v["turn_id"] == "t2" || v["text"] == ""), "{out:?}");
}

// ---- v1 goldens (the union set v1 has always used) -------------------------------------

fn reader() -> Client {
    Client { id: "gold-reader".into(), grants: [("*".to_string(), vec!["read".to_string()])].into_iter().collect(), ..Default::default() }
}

/// v1 at 2680a21 (the stream loop with its `DeltaScrub`), for one line: the events it
/// framed, before `frame`.
fn old_v1_line(app: &crate::app::App, client: &Client, line: &str, sc: &mut StreamScrub) -> Vec<(String, Value)> {
    let Some((name, mut data)) = crate::api::v1_events::visible(app, client, line, &None) else { return vec![] };
    let f = |k: &str| data.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let (dws, thread, turn) = (f("ws"), f("thread"), f("turn_id"));
    let mut out = vec![];
    if name == "turn_delta" {
        let Some(dn) = data.get("n").and_then(Value::as_u64) else { return vec![] };
        let part = data.get("part").and_then(Value::as_u64).unwrap_or(1);
        // v1_secret_max_len at 2680a21: the union's longest (vault forms, MCP secrets, token).
        let hold = app.hub.secrets().max_len().saturating_sub(1);
        match sc.push_part(&dws, &thread, &turn, part, dn, &f("text"), hold, |s| app.v1_scrub(s)) {
            Some(text) => data["text"] = json!(text),
            None => return vec![],
        }
    }
    if name == "turn_ended" {
        if let Some((lp, ln, text)) = sc.end(&dws, &thread, &turn, |s| app.v1_scrub(s)) {
            out.push(("turn_delta".to_string(), json!({"ws": dws, "thread": thread, "turn_id": turn, "part": lp, "n": ln, "text": text})));
        }
    }
    out.push((name, data));
    out
}

/// What `frame` sends of each event: its name and scrubbed data.
fn framed(app: &crate::app::App, evs: Vec<(String, Value)>) -> Vec<(String, String)> {
    evs.into_iter().map(|(n, d)| (n, app.v1_scrub(&d.to_string()))).collect()
}

/// Framed v1 events: (name, scrubbed data).
type Framed = Vec<(String, String)>;

fn run_v1(app: &crate::app::App, client: &Client, new: Vec<Feed>, old: Vec<Feed>) -> (Framed, Framed) {
    let (mut track, mut sc) = (GapTrack::default(), StreamScrub::default());
    let mut a = vec![];
    for f in new {
        match f {
            Feed::Line(l) => a.extend(framed(app, crate::api::v1_events::v1_line(app, client, true, &l, &None, &None, &mut track))),
            Feed::Lag => {
                track.lagged();
                a.push(("resync".into(), String::new()));
            }
        }
    }
    let mut b = vec![];
    for f in old {
        match f {
            Feed::Line(l) => b.extend(framed(app, old_v1_line(app, client, &l, &mut sc))),
            Feed::Lag => {
                old_lagged(&mut sc);
                b.push(("resync".into(), String::new()));
            }
        }
    }
    (a, b)
}

/// A v1 golden: byte-identical events to 2680a21's, with the app's union set (vault, API
/// token, MCP secrets), and no part of the token or the MCP secret in them.
fn v1_golden(tag: &str, ops: impl Fn(&'static str, &'static str) -> Vec<Op<'static>>) -> Vec<(String, String)> {
    let (app, ws, _) = crate::app::v1_test_app();
    let key = crate::app::orch_key(&ws);
    let mcp = app.mcp_secret(&key);
    let mcp: &'static str = Box::leak(mcp.into_boxed_str());
    let token: &'static str = Box::leak(app.token.clone().into_boxed_str());
    let ops = ops(token, mcp);
    // 2680a21's broadcast redacted with the vault only; v1 then scrubbed with the union.
    let (new, old) = feeds(&app.hub, &key, &ops, &crate::vault::redact);
    let (a, b) = run_v1(&app, &reader(), new, old);
    assert_eq!(a, b, "{tag}: v1 events differ from 2680a21's");
    let all: String = a.iter().map(|(n, d)| format!("{n} {d}")).collect();
    assert_eq!(leak(&all, token).or(leak(&all, mcp)), None, "{tag}: {all}");
    a
}

fn v1_text(evs: &[(String, String)]) -> String {
    evs.iter().filter(|(n, _)| n == "turn_delta").map(|(_, d)| parse(d)["text"].as_str().unwrap().to_string()).collect()
}

fn split(s: &'static str, at: usize) -> (&'static str, &'static str) {
    s.split_at(at)
}

#[test]
fn v1_golden_deltas() {
    let evs = v1_golden("deltas", |tok, _| {
        let (a, b) = split(tok, 17);
        let (p, q): (&'static str, &'static str) = (Box::leak(format!("hello {a}").into_boxed_str()), Box::leak(format!("{b} there").into_boxed_str()));
        vec![Op::Start("t1"), Op::Delta(p), Op::Delta(q), Op::Delta(" end"), Op::End]
    });
    assert_eq!(v1_text(&evs), "hello [redacted] there end");
}

#[test]
fn v1_golden_no_turn_delta() {
    let evs = v1_golden("noturn", |_, mcp| {
        let p: &'static str = Box::leak(format!("orphan {mcp}").into_boxed_str());
        vec![Op::Delta(p), Op::Start("t1"), Op::Delta("x"), Op::End]
    });
    assert_eq!(v1_text(&evs), "x");
}

#[test]
fn v1_golden_draft_reset() {
    let evs = v1_golden("reset", |_, mcp| {
        let p: &'static str = Box::leak(format!("abc {mcp} more").into_boxed_str());
        vec![Op::Start("t1"), Op::Delta(p), Op::MsgStart, Op::End]
    });
    assert!(evs.iter().any(|(n, _)| n == "turn_ended"));
}

#[test]
fn v1_golden_saved_text_then_end() {
    let evs = v1_golden("saved", |tok, _| {
        let p: &'static str = Box::leak(format!("the {tok} is here").into_boxed_str());
        vec![Op::Start("t1"), Op::Delta(p), Op::Saved(p), Op::End]
    });
    // v1 ignores the saved text: the held tail is flushed, as at 2680a21.
    assert_eq!(v1_text(&evs), "the [redacted] is here");
}

#[test]
fn v1_golden_interrupted() {
    let evs = v1_golden("interrupted", |_, mcp| {
        let (a, b) = split(mcp, 20);
        let (p, q): (&'static str, &'static str) = (Box::leak(format!("cut {a}").into_boxed_str()), Box::leak(format!("{b} mid").into_boxed_str()));
        vec![Op::Start("t1"), Op::Delta(p), Op::Delta(q), Op::End]
    });
    assert_eq!(v1_text(&evs), "cut [redacted] mid");
}

#[test]
fn v1_golden_lag() {
    let evs = v1_golden("lag", |tok, _| {
        let (a, b) = split(tok, 9);
        let (p, q): (&'static str, &'static str) = (Box::leak(format!("a {a}").into_boxed_str()), Box::leak(format!("{b} b").into_boxed_str()));
        vec![Op::Start("t1"), Op::Delta(p), Op::Lag, Op::Delta(q), Op::End, Op::Start("t2"), Op::Delta("next"), Op::End]
    });
    assert!(evs.iter().any(|(n, _)| n == "resync"));
    assert_eq!(v1_text(&evs), "next");
}

// ---- Gap rule: no flush where the feed missed something (review N2), on /ws and v1 ----

/// The deltas (`n`, text) a turn got on /ws and on v1 for `ops` (new path only).
/// The (n, text) of a turn's deltas on one feed.
type Sent = Vec<(u64, String)>;

fn gap_run(tag: &str, ops: &[Op]) -> (Sent, Sent) {
    let (app, ws, _) = crate::app::v1_test_app();
    let key = crate::app::orch_key(&ws);
    let (new, _) = feeds(&app.hub, &key, ops, &crate::vault::redact);
    let (mut w, mut v) = (GapTrack::default(), GapTrack::default());
    let (mut wo, mut vo) = (vec![], vec![]);
    for f in new {
        match f {
            Feed::Line(l) => {
                for e in crate::api::v1_events::v1_line(&app, &reader(), true, &l, &None, &None, &mut v) {
                    if e.0 == "turn_delta" {
                        vo.push((e.1["n"].as_u64().unwrap(), e.1["text"].as_str().unwrap().to_string()));
                    }
                }
                for o in crate::web::ws_lines(&mut w, l) {
                    let o = parse(&o);
                    if o["kind"] == "delta" {
                        wo.push((o["n"].as_u64().unwrap(), o["text"].as_str().unwrap().to_string()));
                    }
                }
            }
            Feed::Lag => {
                w.lagged();
                v.lagged();
            }
        }
    }
    let _ = tag;
    (wo, vo)
}

#[test]
fn gap_joined_mid_turn_no_flush() {
    let (w, v) = gap_run("joined", &[Op::Start("t1"), Op::Skip, Op::Delta("first held text"), Op::Delta(" second"), Op::End]);
    assert_eq!((w, v), (vec![], vec![]));
}

#[test]
fn gap_lag_then_end_no_flush() {
    let (w, v) = gap_run("lagend", &[Op::Start("t1"), Op::Delta("held before the lag"), Op::Lag, Op::End]);
    assert_eq!((w, v), (vec![(1, String::new())], vec![(1, String::new())]));
}

#[test]
fn gap_gapped_turn_no_flush() {
    let (w, v) = gap_run("gapped", &[Op::Start("t1"), Op::Delta("one"), Op::Skip, Op::Delta("two"), Op::Delta("three"), Op::End]);
    assert_eq!((w, v), (vec![(1, String::new())], vec![(1, String::new())]));
}

/// 65 open turns: the least recently used is evicted on both feeds, and its flush dropped.
#[test]
fn gap_evicted_turn_no_flush() {
    let (app, ws, _) = crate::app::v1_test_app();
    {
        let mut st = app.store.lock().unwrap();
        for i in 0..=SCRUB_TURNS_MAX {
            st.threads.push(crate::store::ThreadRow { name: format!("gap-ev-{i}"), workspace: ws.clone(), ..Default::default() });
        }
    }
    let mut rx = app.hub.subscribe_all();
    let (mut w, mut v) = (GapTrack::default(), GapTrack::default());
    let feed = |w: &mut GapTrack, v: &mut GapTrack, lines: Vec<String>, wo: &mut Vec<Value>, vo: &mut Vec<Value>| {
        for l in lines {
            vo.extend(crate::api::v1_events::v1_line(&app, &reader(), true, &l, &None, &None, v).into_iter().filter(|e| e.0 == "turn_delta").map(|e| e.1));
            wo.extend(crate::web::ws_lines(w, l).iter().map(|o| parse(o)).filter(|o| o["kind"] == "delta"));
        }
    };
    let (mut wo, mut vo) = (vec![], vec![]);
    for i in 0..=SCRUB_TURNS_MAX {
        let key = format!("gap-ev-{i}");
        app.hub.turn_start(&key, "e");
        app.hub.translate(&key, &cli_delta("held text"));
        feed(&mut w, &mut v, drain(&mut rx), &mut wo, &mut vo);
    }
    for i in 0..=SCRUB_TURNS_MAX {
        app.hub.turn_end(&format!("gap-ev-{i}"));
    }
    feed(&mut w, &mut v, drain(&mut rx), &mut wo, &mut vo);
    let flushed = |o: &[Value], who: &str| o.iter().filter(|d| d["thread"] == who && d["n"] == 2).count();
    // gap-ev-0 was evicted (least recently used) by the producer and on both feeds.
    assert_eq!((flushed(&wo, "gap-ev-0"), flushed(&vo, "gap-ev-0")), (0, 0));
    assert_eq!((flushed(&wo, "gap-ev-1"), flushed(&vo, "gap-ev-1")), (1, 1), "a tracked turn still flushes");
}

/// v1: the grant is lost mid-turn (`visible` hides a delta), so the stream has a gap: the
/// later deltas and the flush are dropped.
#[test]
fn gap_v1_grant_lost_mid_turn_no_flush() {
    let (app, ws, _) = crate::app::v1_test_app();
    let key = crate::app::orch_key(&ws);
    let mut rx = app.hub.subscribe_all();
    let none = Client { id: "no-grant".into(), ..Default::default() };
    let full = reader();
    let mut v = GapTrack::default();
    let mut out = vec![];
    app.hub.turn_start(&key, "g1");
    for (i, text) in ["one ", "two ", "three ", "four"].into_iter().enumerate() {
        app.hub.translate(&key, &cli_delta(text));
        let who = if i == 1 { &none } else { &full };
        for l in drain(&mut rx) {
            out.extend(crate::api::v1_events::v1_line(&app, who, true, &l, &None, &None, &mut v));
        }
    }
    app.hub.turn_end(&key);
    for l in drain(&mut rx) {
        out.extend(crate::api::v1_events::v1_line(&app, &full, true, &l, &None, &None, &mut v));
    }
    let ns: Vec<u64> = out.iter().filter(|e| e.0 == "turn_delta").map(|e| e.1["n"].as_u64().unwrap()).collect();
    assert_eq!(ns, vec![1], "only the delta before the grant was lost: {out:?}");
}

// ---- Requested with the K2 deviations (orchestrator, 2026-12-12) ----------------------

/// A secret split across a draft reset (`message_start`) never reaches the bus, /ws or v1
/// in clear, at every split; and the text held before the reset is never sent (it belongs
/// to the dropped draft). Mutation: `translate` not storing part 1 at the first delta (the
/// next `message_start` then doesn't start a new part).
#[test]
fn secret_across_draft_reset_never_in_clear_and_held_tail_not_sent() {
    let (app, ws, _) = crate::app::v1_test_app();
    let key = crate::app::orch_key(&ws);
    let secret = app.token.clone();
    let client = reader();
    let mut rx = app.hub.subscribe_all();
    for i in 1..secret.len() {
        let turn = format!("dr-{i}");
        app.hub.turn_start(&key, &turn);
        app.hub.translate(&key, &cli_delta(&format!("PREHELD {}", &secret[..i])));
        app.hub.translate(&key, &cli_message_start());
        app.hub.translate(&key, &cli_delta(&format!("{} post", &secret[i..])));
        app.hub.turn_end(&key);
        let lines = drain(&mut rx);
        let (mut w, mut v) = (GapTrack::default(), GapTrack::default());
        let ws_out: Vec<String> = lines.iter().flat_map(|l| crate::web::ws_lines(&mut w, l.clone())).collect();
        let v1_out: Vec<String> = lines.iter().flat_map(|l| crate::api::v1_events::v1_line(&app, &client, true, l, &None, &None, &mut v)).map(|(n, d)| format!("{n} {d}")).collect();
        for (sink, out) in [("bus", lines.concat()), ("ws", ws_out.concat()), ("v1", v1_out.concat())] {
            assert_eq!(leak(&out, &secret), None, "{sink} split {i}: {out}");
        }
        // Each sink: the first delta is at most a prefix of "PREHELD " (the rest was held),
        // and everything after the reset is exactly the secret's tag and the new text.
        let texts = |out: &[String]| -> Vec<String> { out.iter().map(|l| parse(l)).filter(|v| v["kind"] == "delta").map(|v| v["text"].as_str().unwrap().to_string()).collect() };
        let v1_texts: Vec<String> = v1_out.iter().filter_map(|e| e.strip_prefix("turn_delta ")).map(|d| parse(d)["text"].as_str().unwrap().to_string()).collect();
        for (sink, t) in [("bus", texts(&lines)), ("ws", texts(&ws_out)), ("v1", v1_texts)] {
            assert!("PREHELD ".starts_with(t[0].as_str()), "{sink} split {i}: {t:?}");
            assert_eq!(t[1..].concat(), "[redacted] post", "{sink} split {i}: the held tail was sent: {t:?}");
        }
    }
}

/// `Hub::broadcast` refuses a `delta`: streamed text reaches the bus only through the sink.
/// Mutation: the refusal removed.
#[test]
fn broadcast_refuses_a_delta() {
    let (hub, dir) = hub_with(Secrets::fixed(&[], None), "refuse");
    let mut rx = hub.subscribe_all();
    hub.broadcast(json!({"kind": "delta", "thread": "k", "turn_id": "t", "n": 1, "part": 1, "text": "half of a secr"}));
    hub.broadcast(json!({"kind": "toast", "text": "after"}));
    let lines = drain(&mut rx);
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(parse(&lines[0])["kind"], "toast");
    let _ = std::fs::remove_dir_all(dir);
}

/// A feed that starts with a delta (no `message_start` first), then a new message. K2
/// deviation (plan §10): /ws frames are byte-identical to 2680a21 except the `part` value
/// of the new message's deltas (2 now, 1 then; the window doesn't read `part`). The text,
/// the order and every other field are the same.
#[test]
fn ws_golden_delta_first_then_new_message() {
    let ops = [Op::Start("t1"), Op::Delta("first gold_Hk3"), Op::MsgStart, Op::Delta("Lm9Qw2_zyxw second"), Op::End];
    let vals = [("GOLD", WS_SECRET)];
    let (hub, dir) = hub_with(Secrets::fixed(&vals, None), "deltafirst");
    let sec = Secrets::fixed(&vals, None);
    let (new, old) = feeds(&hub, "ws-gold-deltafirst", &ops, &|l| sec.redact(l));
    let (a, b) = run_ws(new, old, &sec);
    let without_part = |out: &[String]| -> Vec<String> {
        out.iter().map(|l| {
            let mut v = parse(l);
            v.as_object_mut().unwrap().remove("part");
            v.to_string()
        }).collect()
    };
    assert_eq!(without_part(&a), without_part(&b));
    let parts = |out: &[String]| -> Vec<Value> { out.iter().map(|l| parse(l)["part"].clone()).filter(|p| !p.is_null()).collect() };
    assert_eq!((parts(&a), parts(&b)), (vec![json!(1), json!(2)], vec![json!(1), json!(1)]));
    assert_eq!(leak(&a.concat(), WS_SECRET), None);
    assert!(!deltas(&a).iter().any(|v| v["text"].as_str().unwrap().contains("first")), "{a:?}");
    let _ = std::fs::remove_dir_all(dir);
}

/// The same feed on v1: K2 deviation (plan §10). At 2680a21 a turn whose first delta came
/// before any `message_start` kept part 1 across the next `message_start`, so the new
/// message's deltas were numbered part 1 and its first delta carried the old message's
/// held tail. Now the new message is part 2 and the old tail is context only (never
/// sent). Pinned here: the new events exactly, and that they differ from 2680a21's.
#[test]
fn v1_delta_first_then_new_message_is_part_2() {
    let (app, ws, _) = crate::app::v1_test_app();
    let key = crate::app::orch_key(&ws);
    let ops = [Op::Start("t1"), Op::Delta("first message text"), Op::MsgStart, Op::Delta("second message"), Op::End];
    let (new, old) = feeds(&app.hub, &key, &ops, &crate::vault::redact);
    let (a, b) = run_v1(&app, &reader(), new, old);
    let parts = |evs: &[(String, String)]| -> Vec<(u64, String)> {
        evs.iter().filter(|(n, _)| n == "turn_delta").map(|(_, d)| parse(d)).map(|d| (d["part"].as_u64().unwrap(), d["text"].as_str().unwrap().to_string())).collect()
    };
    // All of it is held (the union set's hold is over 30 bytes): the flush carries it.
    assert_eq!(parts(&a), vec![(1, String::new()), (2, String::new()), (2, "second message".to_string())]);
    assert_eq!(parts(&b), vec![(1, String::new()), (1, String::new()), (1, "first message textsecond message".to_string())]);
}

// ---- review-scrub-k2 fixes ------------------------------------------------------------

/// `turn_end` scrubs the held text again with the hub's set: a vault secret added after
/// the turn's last delta, split across a `message_start` (its first half is the new part's
/// context, never sent), is still replaced in the flush. `send` alone can't catch it: the
/// flush line carries only the second half. Mutation: `turn_end`'s `end` scrub made the
/// identity (the second half then goes out in clear).
#[test]
fn turn_end_rescrubs_held_text_for_a_secret_added_after_the_last_delta() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    // A long API token, so the hold covers every delta here: all of it is still held at the end.
    let token = format!("tok_{}", "Lp3Nc7Vb2Xm9".repeat(5));
    let (hub, dir) = hub_with(Secrets::new(Source::Global, Some(token)), "lateend");
    let mut rx = hub.subscribe_all();
    for k in 1..19 {
        // A new value at every split: one already in the vault would be caught at the delta.
        let late = format!("late{k:02}_Qz8Rw4Kx2_vbnm");
        let (name, tag) = (format!("LATE_END_{k}"), format!("[secret:LATE_END_{k}] bb"));
        let turn = format!("le-{k}");
        hub.turn_start("k", &turn);
        hub.translate("k", &cli_delta(&format!("aa {}", &late[..k])));
        hub.translate("k", &cli_message_start());
        hub.translate("k", &cli_delta(&format!("{} bb", &late[k..])));
        crate::vault::tests::add_secret(&name, &late);
        hub.turn_end("k");
        let lines = drain(&mut rx);
        assert_eq!(leak(&lines.concat(), &late), None, "split {k}: {lines:?}");
        let texts: Vec<String> = deltas(&lines).iter().map(|v| v["text"].as_str().unwrap().to_string()).collect();
        let flush: Vec<Value> = lines.iter().map(|l| parse(l)).filter(|v| v["flush"] == true).collect();
        assert_eq!(flush.len(), 1, "split {k}: {lines:?}");
        assert_eq!(flush[0]["text"], tag.as_str(), "split {k}: {lines:?}");
        assert_eq!(texts.last().map(String::as_str), Some(tag.as_str()), "split {k}");
        assert!(texts[..texts.len() - 1].iter().all(|t| t.is_empty()), "split {k}: nothing sent before the end: {texts:?}");
    }
    let _ = std::fs::remove_dir_all(dir);
}
