//! The /ws feed holds the shared token's view of every turn: a vault secret split across
//! streamed deltas must not reach it in clear. These tests go through the real route
//! (`router`, the token guard, the upgrade, `pump`) with a small WebSocket client, and
//! drive the hub the way a turn does (`turn_start`, `translate` of stream-json lines,
//! `turn_end`).

use super::tests::{post, serve};
use crate::vault::tests::leak;
use crate::app::App;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

/// The workspace the test secrets are filed under (redaction covers every workspace).
const WS: &str = r"C:\wsredact-test";

struct Client {
    s: TcpStream,
    buf: Vec<u8>,
    /// Every text frame as received, plus each delta's decoded text: what a holder of the
    /// shared token could read.
    seen: String,
}

impl Client {
    async fn connect(app: &App, port: u16) -> Client {
        let before = app.hub.receiver_count();
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!(
            "GET /ws?t={} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n",
            "t".repeat(40)
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut c = Client { s, buf: vec![], seen: String::new() };
        let end = loop {
            if let Some(i) = c.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            c.read_more().await;
        };
        let head = String::from_utf8_lossy(&c.buf[..end]).to_string();
        assert!(head.starts_with("HTTP/1.1 101"), "no upgrade: {head}");
        c.buf.drain(..end);
        // The pump subscribes once the upgrade is done: wait for it.
        let deadline = Instant::now() + Duration::from_secs(10);
        while app.hub.receiver_count() <= before {
            assert!(Instant::now() < deadline, "the feed never subscribed");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        c
    }

    async fn read_more(&mut self) {
        let mut chunk = vec![0u8; 65536];
        let k = tokio::time::timeout(Duration::from_secs(10), self.s.read(&mut chunk)).await.expect("nothing from the feed in 10 s").unwrap();
        assert!(k > 0, "the feed closed");
        self.buf.extend_from_slice(&chunk[..k]);
    }

    async fn fill(&mut self, need: usize) {
        while self.buf.len() < need {
            self.read_more().await;
        }
    }

    /// The next text frame, as JSON (server frames are unmasked and whole).
    async fn next(&mut self) -> Value {
        loop {
            self.fill(2).await;
            let op = self.buf[0] & 0x0f;
            let (len, at) = match self.buf[1] & 0x7f {
                126 => {
                    self.fill(4).await;
                    (u16::from_be_bytes([self.buf[2], self.buf[3]]) as usize, 4)
                }
                127 => {
                    self.fill(10).await;
                    (u64::from_be_bytes(self.buf[2..10].try_into().unwrap()) as usize, 10)
                }
                l => (l as usize, 2),
            };
            self.fill(at + len).await;
            let payload: Vec<u8> = self.buf.drain(..at + len).skip(at).collect();
            match op {
                1 => {
                    let t = String::from_utf8(payload).unwrap();
                    let v: Value = serde_json::from_str(&t).unwrap_or_else(|_| json!({"kind": "unparsed", "raw": t}));
                    self.seen.push_str(&t);
                    self.seen.push('\n');
                    if let Some(x) = v.get("text").and_then(Value::as_str) {
                        self.seen.push_str(x);
                        self.seen.push('\n');
                    }
                    return v;
                }
                8 => panic!("the feed sent close"),
                _ => {}
            }
        }
    }

    /// Frames up to and including the first one `last` accepts.
    async fn until(&mut self, last: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut out = vec![];
        loop {
            let v = self.next().await;
            let end = last(&v);
            out.push(v);
            if end {
                return out;
            }
        }
    }

    /// Frames up to and including `turn_ended` for `turn` on `key`.
    async fn until_end(&mut self, key: &str, turn: &str) -> Vec<Value> {
        self.until(|v| v["kind"] == "v1" && v["event"] == "turn_ended" && v["thread"] == key && v["turn_id"] == turn).await
    }

    /// Frames up to and including the toast `marker`.
    async fn until_toast(&mut self, marker: &str) -> Vec<Value> {
        self.until(|v| v["kind"] == "toast" && v["text"] == marker).await
    }
}

/// One streamed text chunk of the turn running on `key`, as the CLI sends it.
fn delta(app: &App, key: &str, text: &str) {
    let line = json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}});
    assert!(app.hub.translate(key, &line).is_empty());
}

/// The CLI starts a new assistant message: the window drops its draft.
fn new_message(app: &App, key: &str) {
    app.hub.translate(key, &json!({"type": "stream_event", "event": {"type": "message_start"}}));
}

fn is_delta(v: &Value, key: &str, turn: &str) -> bool {
    v["kind"] == "delta" && v["thread"] == key && v["turn_id"] == turn
}

/// The text of `turn`'s deltas among `frames`, checking they're numbered 1, 2, ... (the
/// last may be the held text, sent just before `turn_ended`).
fn text_of(frames: &[Value], key: &str, turn: &str) -> String {
    let ds: Vec<&Value> = frames.iter().filter(|v| is_delta(v, key, turn)).collect();
    for (i, d) in ds.iter().enumerate() {
        assert_eq!(d["n"].as_u64(), Some(i as u64 + 1), "delta numbers of {turn}: {ds:?}");
    }
    ds.iter().map(|d| d["text"].as_str().unwrap()).collect()
}

/// Run a turn of `parts` on `key` and return the text this feed got for it.
async fn turn(app: &App, c: &mut Client, key: &str, turn: &str, parts: &[&str]) -> String {
    app.hub.turn_start(key, turn);
    for p in parts {
        delta(app, key, p);
    }
    app.hub.turn_end(key);
    text_of(&c.until_end(key, turn).await, key, turn)
}

/// Every split into 2 and into 3 deltas, at every point: the turn's text arrives whole and
/// redacted. Before the fix each delta was redacted alone, and every split inside the
/// secret sent it in clear.
#[tokio::test]
async fn a_secret_split_across_two_or_three_deltas_is_redacted() {
    let (app, port, _) = serve("wsr-split").await;
    let secret = "wsr_live_8f3KqZ2pX9mB4nT7";
    app.vault.set(WS, "WSR_SPLIT", secret, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let whole = format!("before {secret} after");
    let want = "before [secret:WSR_SPLIT] after";
    let mut t = 0;
    for i in 1..whole.len() {
        t += 1;
        let got = turn(&app, &mut c, "wsr-split", &format!("t{t}"), &[&whole[..i], &whole[i..]]).await;
        assert_eq!(got, want, "split at {i}");
    }
    for i in 1..whole.len() {
        for j in i + 1..whole.len() {
            t += 1;
            let got = turn(&app, &mut c, "wsr-split", &format!("t{t}"), &[&whole[..i], &whole[i..j], &whole[j..]]).await;
            assert_eq!(got, want, "split at {i} and {j}");
        }
    }
    assert_eq!(leak(&c.seen, secret), None);
}

/// A secret with characters JSON escapes (quotes, backslashes) and a non-ASCII one, split
/// at every char boundary: both its raw form and its JSON-escaped form in the text are
/// caught. Its escaped form is the longest value in the test vault, so the held tail must
/// be as long as the escaped form, not the raw one.
#[tokio::test]
async fn a_json_escaped_secret_split_across_deltas_is_redacted() {
    let (app, port, _) = serve("wsr-esc").await;
    let secret = r#"wsr"q"u"o"t"e\s\l\a\s\h-é-K7"#;
    app.vault.set(WS, "WSR_ESC", secret, "approved").unwrap();
    let escaped = serde_json::to_string(secret).unwrap().trim_matches('"').to_string();
    assert!(escaped.len() > secret.len() + 8);
    let mut c = Client::connect(&app, port).await;
    let mut t = 0;
    for form in [secret, escaped.as_str()] {
        let whole = format!("x {form} y");
        for i in (1..whole.len()).filter(|&i| whole.is_char_boundary(i)) {
            t += 1;
            let got = turn(&app, &mut c, "wsr-esc", &format!("t{t}"), &[&whole[..i], &whole[i..]]).await;
            assert_eq!(got, "x [secret:WSR_ESC] y", "split at {i} of {whole}");
        }
    }
    assert_eq!(leak(&c.seen, secret), None);
}

/// A turn shorter than the held tail still arrives whole (its text is sent at the turn's
/// end, before `turn_ended`), as do ordinary turns, and a turn with no deltas sends none.
#[tokio::test]
async fn a_short_turn_still_arrives_whole() {
    let (app, port, _) = serve("wsr-short").await;
    app.vault.set(WS, "WSR_SHORT", "wsr_short_Q8vL2mN5xR", "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    assert_eq!(turn(&app, &mut c, "wsr-short", "s1", &["ok"]).await, "ok");
    assert_eq!(turn(&app, &mut c, "wsr-short", "s2", &["Done", "."]).await, "Done.");
    let parts = ["The quick brown fox ", "jumps over ", "the lazy dog, ", "and the dog ", "doesn't mind at all."];
    assert_eq!(turn(&app, &mut c, "wsr-short", "s3", &parts).await, parts.concat());
    app.hub.turn_start("wsr-short", "s4");
    app.hub.turn_end("wsr-short");
    let frames = c.until_end("wsr-short", "s4").await;
    assert!(!frames.iter().any(|v| is_delta(v, "wsr-short", "s4")), "{frames:?}");
    // A delta with no turn running (no turn_id, no n) can't be tracked, so it isn't sent.
    delta(&app, "wsr-short-none", "untracked text");
    app.hub.broadcast(json!({"kind": "toast", "text": "after-untracked"}));
    let frames = c.until_toast("after-untracked").await;
    assert!(!frames.iter().any(|v| v["kind"] == "delta"), "{frames:?}");
}

/// A new assistant message mid-turn (`draft_reset`): the window's new draft doesn't start
/// with the old message's held tail, and a secret spanning the reset is still caught.
#[tokio::test]
async fn a_new_draft_drops_the_old_tail_but_catches_a_secret_across_it() {
    let (app, port, _) = serve("wsr-draft").await;
    let secret = "wsr_nmsg_kTz4Hc9Wq1Ls6";
    app.vault.set(WS, "WSR_DRAFT", secret, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let key = "wsr-draft";
    let split = |frames: &[Value], turn: &str| {
        text_of(frames, key, turn);
        let at = frames.iter().position(|v| v["kind"] == "draft_reset" && v["thread"] == key).expect("draft_reset sent");
        let text = |f: &[Value]| f.iter().filter(|v| is_delta(v, key, turn)).map(|d| d["text"].as_str().unwrap().to_string()).collect::<String>();
        (text(&frames[..at]), text(&frames[at..]))
    };
    app.hub.turn_start(key, "d1");
    delta(&app, key, "first message.");
    new_message(&app, key);
    delta(&app, key, "second message.");
    app.hub.turn_end(key);
    let (before, after) = split(&c.until_end(key, "d1").await, "d1");
    assert!("first message.".starts_with(&before), "{before}");
    assert_eq!(after, "second message.");

    app.hub.turn_start(key, "d2");
    delta(&app, key, &format!("one {}", &secret[..10]));
    new_message(&app, key);
    delta(&app, key, &format!("{} two", &secret[10..]));
    app.hub.turn_end(key);
    let frames = c.until_end(key, "d2").await;
    let ds: Vec<u64> = frames.iter().filter(|v| is_delta(v, key, "d2")).map(|v| v["n"].as_u64().unwrap()).collect();
    assert_eq!(ds, vec![1, 2, 3]);
    let (before, after) = split(&frames, "d2");
    assert!("one ".starts_with(&before), "{before}");
    assert_eq!(after, "[secret:WSR_DRAFT] two");
    assert_eq!(leak(&c.seen, secret), None);
}

/// A real turn ends with the saved text, which replaces the window's draft: the held tail
/// isn't sent after it (it would start a stray draft holding the reply's last bytes), and
/// the saved text has the secret redacted whole.
#[tokio::test]
async fn after_the_saved_text_the_held_tail_is_not_sent() {
    let (app, port, _) = serve("wsr-saved").await;
    let secret = "wsr_saved_Wn6Fp1Zc8Rt3";
    app.vault.set(WS, "WSR_SAVED", secret, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let key = "wsr-saved";
    let whole = format!("the key is {secret}, keep it safe");
    app.hub.turn_start(key, "s1");
    delta(&app, key, &whole[..14]);
    delta(&app, key, &whole[14..]);
    let line = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": whole}]}});
    for ev in app.hub.translate(key, &line) {
        app.hub.emit(key, ev);
    }
    app.hub.turn_end(key);
    let frames = c.until_end(key, "s1").await;
    let at = frames.iter().position(|v| v["kind"] == "text" && v["thread"] == key).expect("saved text sent");
    assert_eq!(frames[at]["text"], "the key is [secret:WSR_SAVED], keep it safe");
    assert!(!frames[at..].iter().any(|v| is_delta(v, key, "s1")), "a delta after the saved text: {frames:?}");
    assert!("the key is [secret:WSR_SAVED], keep it safe".starts_with(&text_of(&frames, key, "s1")));
    assert_eq!(leak(&c.seen, secret), None);
}

/// Past the cap of open turns, the least recently used one is evicted: it sends nothing
/// more (not its held text, not the rest of its secret), while a turn started earlier
/// but used since goes on whole.
#[tokio::test]
async fn past_the_cap_the_least_recently_used_turn_stops_and_leaks_nothing() {
    let (app, port, _) = serve("wsr-evict").await;
    let secret = "wsr_evict_Jm3Rb8Yd5Kp2";
    app.vault.set(WS, "WSR_EVICT", secret, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let max = crate::scrub::SCRUB_TURNS_MAX;
    let fillers: Vec<String> = (0..max - 1).map(|i| format!("wsr-ev-f{i}")).collect();
    // keeper, victim and max - 2 fillers: the feed tracks max turns.
    app.hub.turn_start("wsr-ev-keep", "k");
    delta(&app, "wsr-ev-keep", &format!("k {}", &secret[..12]));
    app.hub.turn_start("wsr-ev-victim", "v");
    delta(&app, "wsr-ev-victim", &format!("v {}", &secret[..10]));
    for f in &fillers[..max - 2] {
        app.hub.turn_start(f, "f");
        delta(&app, f, &format!("text of {f}"));
    }
    // The keeper is used again, so the victim is the least recently used.
    delta(&app, "wsr-ev-keep", &secret[12..]);
    // One more turn: over the cap.
    let last = &fillers[max - 2];
    app.hub.turn_start(last, "f");
    delta(&app, last, &format!("text of {last}"));
    // The victim's secret ends; the keeper's turn goes on.
    delta(&app, "wsr-ev-victim", &format!("{} v", &secret[10..]));
    delta(&app, "wsr-ev-keep", " k");
    app.hub.turn_end("wsr-ev-victim");
    for f in &fillers {
        app.hub.turn_end(f);
    }
    app.hub.turn_end("wsr-ev-keep");
    let frames = c.until_end("wsr-ev-keep", "k").await;
    assert_eq!(text_of(&frames, "wsr-ev-keep", "k"), "k [secret:WSR_EVICT] k");
    for f in &fillers {
        assert_eq!(text_of(&frames, f, "f"), format!("text of {f}"), "filler {f}");
    }
    let victim: Vec<&Value> = frames.iter().filter(|v| is_delta(v, "wsr-ev-victim", "v")).collect();
    assert_eq!(victim.len(), 1, "only the victim's first delta (all held) goes out: {victim:?}");
    assert_eq!(victim[0]["text"], "");
    assert_eq!(leak(&c.seen, secret), None);
    let log = std::fs::read_to_string(app.paths.data_dir.join("orchestrator.log")).unwrap_or_default();
    assert!(log.contains("ws feed: over 64 open turns: turn v sends no more deltas"), "{log}");
}

/// The feed lags (the hub's buffer overflows while the connection is behind) and loses
/// lines, deltas among them. Fails closed: a turn open at the lag doesn't send its held
/// text at its end (the first half of a secret whose second half was lost), and a turn
/// whose first delta was lost doesn't send its later ones (the second half). The page is
/// told to reload. The test runs on one thread, so nothing reads the hub during the burst.
#[tokio::test]
async fn after_a_lag_open_turns_send_nothing_more() {
    let (app, port, _) = serve("wsr-lag").await;
    let secret = "wsr_lagged_Vx7Np2Gh4Dk9";
    app.vault.set(WS, "WSR_LAG", secret, "approved").unwrap();
    let (half1, half2) = secret.split_at(11);
    let mut c = Client::connect(&app, port).await;
    app.hub.turn_start("wsr-lag-a", "a");
    delta(&app, "wsr-lag-a", &format!("x {half1}"));
    app.hub.broadcast(json!({"kind": "toast", "text": "synced"}));
    let first = c.until_toast("synced").await;
    assert_eq!(text_of(&first, "wsr-lag-a", "a"), "", "all of it held");
    // The burst: more lines than the hub keeps (8192), with no await in between.
    delta(&app, "wsr-lag-a", &format!("{half2} y"));
    app.hub.turn_start("wsr-lag-b", "b");
    delta(&app, "wsr-lag-b", &format!("p {half1}"));
    for _ in 0..9000 {
        app.hub.broadcast(json!({"kind": "toast", "text": "burst"}));
    }
    delta(&app, "wsr-lag-b", &format!("{half2} q"));
    app.hub.turn_end("wsr-lag-a");
    app.hub.turn_end("wsr-lag-b");
    let frames = c.until_end("wsr-lag-b", "b").await;
    assert!(frames.iter().any(|v| v["kind"] == "resync"), "the page is told to reload");
    assert!(frames.iter().any(|v| v["event"] == "turn_ended" && v["turn_id"] == "a"), "the lag test lost turn a's end");
    let after: Vec<&Value> = frames.iter().filter(|v| v["kind"] == "delta").collect();
    assert!(after.is_empty(), "no deltas after the lag: {after:?}");
    assert_eq!(leak(&c.seen, secret), None);
    let log = std::fs::read_to_string(app.paths.data_dir.join("orchestrator.log")).unwrap_or_default();
    assert!(log.contains("ws feed: lagged: 1 open turn(s) send no more deltas"), "{log}");
}

/// A connection opened mid-turn never saw the turn's first deltas (the start of a secret,
/// perhaps): it gets none of that turn's deltas, only its end.
#[tokio::test]
async fn a_feed_joined_mid_turn_gets_none_of_that_turns_deltas() {
    let (app, port, _) = serve("wsr-join").await;
    let secret = "wsr_joined_Hq5Ty8Cv3Bn6";
    app.vault.set(WS, "WSR_JOIN", secret, "approved").unwrap();
    app.hub.turn_start("wsr-join", "j");
    delta(&app, "wsr-join", &format!("x {}", &secret[..9]));
    let mut c = Client::connect(&app, port).await;
    delta(&app, "wsr-join", &format!("{} y", &secret[9..]));
    app.hub.turn_end("wsr-join");
    let frames = c.until_end("wsr-join", "j").await;
    assert!(!frames.iter().any(|v| is_delta(v, "wsr-join", "j")), "{frames:?}");
    assert_eq!(leak(&c.seen, secret), None);
    // Its next turn starts at n = 1 and streams as usual.
    assert_eq!(turn(&app, &mut c, "wsr-join", "j2", &["next ", "turn"]).await, "next turn");
}

/// Tool input and tool results are cut at 8000 bytes (`clip`). A secret straddling the cut
/// is redacted before the cut, so no part of it reaches the saved transcript or the feed.
/// Before the fix the cut came first: the secret's first part no longer matched and was
/// saved and sent in clear. Runs the path a turn uses: `translate`, then `emit`.
#[tokio::test]
async fn a_secret_across_the_8000_byte_cut_is_redacted_in_the_transcript_and_feed() {
    let (app, port, _) = serve("wsr-clip").await;
    let plain = "wsr_clipcut_Gd4Js9Lm2Qv7";
    let quoted = r#"wsr"clip\cut"Yh3Nb6"#;
    app.vault.set(WS, "WSR_CLIP", plain, "approved").unwrap();
    app.vault.set(WS, "WSR_CLIPQ", quoted, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let key = "wsr-clip";
    let run = |line: Value| {
        let evs = app.hub.translate(key, &line);
        assert_eq!(evs.len(), 1);
        for ev in evs {
            app.hub.emit(key, ev);
        }
    };
    // Where the command's text starts in the pretty-printed tool input.
    let at = serde_json::to_string_pretty(&json!({"command": "@"})).unwrap().find('@').unwrap();
    let esc = serde_json::to_string(quoted).unwrap().trim_matches('"').to_string();
    for k in [6, 11, plain.len() - 1] {
        // A tool result whose text has the secret's first k bytes before the cut.
        let text = format!("{}{plain} tail", "a".repeat(8000 - k));
        run(json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "r", "content": text}]}}));
    }
    for k in [6, 9, esc.len() - 1] {
        // A tool call whose input (JSON, so the quotes are escaped) is cut k bytes into it.
        let cmd = format!("{}{quoted} tail", "b".repeat(8000 - k - at));
        run(json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "u", "name": "Bash", "input": {"command": cmd}}]}}));
    }
    app.hub.broadcast(json!({"kind": "toast", "text": "clip-done"}));
    let frames = c.until_toast("clip-done").await;
    assert_eq!(frames.iter().filter(|v| v["kind"] == "tool_result" || v["kind"] == "tool_use").count(), 6);
    for kind in ["tool_result", "tool_use"] {
        let field = if kind == "tool_use" { "input" } else { "text" };
        assert!(frames.iter().any(|v| v["kind"] == kind && v[field].as_str().unwrap().contains("more chars]")), "a {kind} was cut");
    }
    let saved = std::fs::read_to_string(app.hub.path(key)).unwrap();
    for s in [plain, quoted] {
        assert_eq!(leak(&saved, s), None, "transcript");
        assert_eq!(leak(&c.seen, s), None, "feed");
    }
}

/// The permission prompt (`approve`, called by the CLI over /mcp/{key}) shows the tool's
/// input cut at 8000 bytes, saved and sent as a question. A secret across the cut is
/// redacted before it [review-wsredact MED, app.rs approve].
#[tokio::test]
async fn a_secret_across_the_cut_in_a_permission_prompt_is_redacted() {
    let (app, port, _) = serve("wsr-perm").await;
    let secret = "wsr_permcut_Xc5Bv8Nm2Lq4";
    app.vault.set(WS, "WSR_PERM", secret, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let key = "wsr-perm";
    let auth = format!("{}: {}\r\n", crate::app::MCP_SECRET_HEADER, app.mcp_secret(key));
    let at = serde_json::to_string_pretty(&json!({"command": "@"})).unwrap().find('@').unwrap();
    for k in [6, 12, secret.len() - 1] {
        let cmd = format!("{}{secret} tail", "b".repeat(8000 - k - at));
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "approve", "arguments": {"tool_name": "Bash", "input": {"command": cmd}}}}).to_string();
        let (auth, path) = (auth.clone(), format!("/mcp/{key}"));
        // It waits for the user's answer; the test only needs the question.
        let call = tokio::spawn(async move { post(port, &path, &auth, &body).await });
        let frames = c.until(|v| v["kind"] == "question" && v["thread"] == key).await;
        let input = frames.last().unwrap()["permission"]["input"].as_str().unwrap().to_string();
        assert!(k > 12 || input.contains("more chars]"), "cut {k} bytes in: the input was cut");
        call.abort();
    }
    app.hub.broadcast(json!({"kind": "toast", "text": "perm-done"}));
    c.until_toast("perm-done").await;
    let saved = std::fs::read_to_string(app.hub.path(key)).unwrap();
    assert_eq!(leak(&saved, secret), None, "transcript");
    assert_eq!(leak(&c.seen, secret), None, "feed");
}

/// A thread's message_orchestrator (over /mcp/{key}) is shown in its chat as a notice,
/// cut at 8000 bytes. A secret across the cut is redacted before it [review-wsredact MED,
/// app.rs message_orchestrator]. (The thread doesn't exist, so the delivery itself fails
/// after the notice; no orchestrator turn starts.)
#[tokio::test]
async fn a_secret_across_the_cut_in_a_message_to_the_orchestrator_is_redacted() {
    let (app, port, _) = serve("wsr-msgo").await;
    let secret = "wsr_msgocut_Hv3Kp9Ws6Dj1";
    app.vault.set(WS, "WSR_MSGO", secret, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let key = "wsr-msgo";
    let auth = format!("{}: {}\r\n", crate::app::MCP_SECRET_HEADER, app.mcp_secret(key));
    for k in [6, 12, secret.len() - 1] {
        let text = format!("{}{secret} tail", "m".repeat(8000 - k));
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": {"name": "message_orchestrator", "arguments": {"message": text}}}).to_string();
        let (code, _) = post(port, &format!("/mcp/{key}"), &auth, &body).await;
        assert_eq!(code, 200);
        let frames = c.until(|v| v["kind"] == "notice" && v["thread"] == key).await;
        let notice = frames.last().unwrap()["text"].as_str().unwrap().to_string();
        assert!(notice.starts_with("→ messaged the orchestrator: "), "{notice}");
        // Redacted first, the text may be short enough not to be cut at all.
        assert!(k > 12 || notice.contains("more chars]"), "cut {k} bytes in: the text was cut");
    }
    let saved = std::fs::read_to_string(app.hub.path(key)).unwrap();
    assert_eq!(leak(&saved, secret), None, "transcript");
    assert_eq!(leak(&c.seen, secret), None, "feed");
}

/// A hub line that looks like a delta but isn't JSON can't be scrubbed, so it isn't sent.
#[tokio::test]
async fn a_line_that_does_not_parse_is_not_sent() {
    let (app, port, _) = serve("wsr-unparsed").await;
    let mut c = Client::connect(&app, port).await;
    app.hub.inject_raw_for_test(r#"{"kind":"delta","thread":"wsr-unparsed","text":"half of a secr"#.to_string());
    app.hub.broadcast(json!({"kind": "toast", "text": "after-unparsed"}));
    let frames = c.until_toast("after-unparsed").await;
    assert!(!frames.iter().any(|v| v["kind"] == "unparsed"), "{frames:?}");
}

/// The text a turn holds back is scrubbed again at its turn_ended (`ws_lines`): a secret
/// added to the vault while the turn ran, and still in the held tail, goes out redacted
/// [review-wsredact round 2 LOW web.rs turn_ended].
#[tokio::test]
async fn a_secret_added_to_the_vault_mid_turn_is_redacted_in_the_held_tail() {
    let (app, port, _) = serve("wsr-late").await;
    // A long secret already in the vault: the feed holds back at least its length - 1.
    app.vault.set(WS, "WSR_LATE_LONG", "wsr_holdlong_Ry4Tq8Wm2Xc6Vb9Nz3Lk7Hj5Gf1Ds0Pa", "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let key = "wsr-late";
    let late = "wsr_lateadd_Mq5Zt2Kv8Wy4";
    app.hub.turn_start(key, "late1");
    delta(&app, key, &format!("hello {late}"));
    // The feed's pump runs on this test's thread: wait until it has taken the delta (and
    // held it), or it would only see it after the vault has the secret.
    app.hub.broadcast(json!({"kind": "toast", "text": "late-held"}));
    let before = c.until_toast("late-held").await;
    assert!(!before.iter().any(|v| v["kind"] == "delta" && v["text"].as_str().is_some_and(|t| t.contains("hello"))), "{before:?}");
    app.vault.set(WS, "WSR_LATE", late, "approved").unwrap();
    app.hub.turn_end(key);
    let mut frames = before;
    frames.extend(c.until_end(key, "late1").await);
    assert_eq!(text_of(&frames, key, "late1"), "hello [secret:WSR_LATE]");
    assert_eq!(leak(&c.seen, late), None);
}

/// A paused business workspace with phone pushes on (ntfy): no turn but the user's own
/// starts there, so thread news waits in the orchestrator's queue and no CLI runs. The
/// test build records pushes instead of sending them. (app, port, orchestrator key, ws)
async fn serve_paused(name: &str) -> (std::sync::Arc<App>, u16, String, String) {
    let (app, port, orch) = super::tests::serve_with(name, Some(json!({"kind": "business", "paused": true, "notify_phone": "ntfy"}))).await;
    let ws = app.ws_of(&orch);
    assert!(app.is_paused(&ws));
    (app, port, orch, ws)
}

/// An MCP tool call as session `key` (with its own secret); the response body.
async fn call(port: u16, app: &App, key: &str, tool: &str, args: Value) -> String {
    let auth = format!("{}: {}\r\n", crate::app::MCP_SECRET_HEADER, app.mcp_secret(key));
    let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}}).to_string();
    let (code, out) = post(port, &format!("/mcp/{key}"), &auth, &body).await;
    assert_eq!(code, 200, "{tool}: {out}");
    out
}

/// A thread's message_orchestrator becomes the reason the orchestrator's wait_for_threads
/// refuses to wait ("thread X says the user needs to act: ...", or "... reported news ..."),
/// cut at 600 chars, and after two refusals a notice in its chat. A secret across that cut
/// is redacted before it [review-wsredact round 2 MED app.rs drain_inbox].
#[tokio::test]
async fn a_secret_across_the_cut_of_a_nudge_reason_is_redacted() {
    let (app, port, orch, ws) = serve_paused("wsr-nudge").await;
    let secret = "wsr_nudgecut_Pf6Hs3Jd9Kw2";
    app.vault.set(&ws, "WSR_NUDGE", secret, "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let thread = "wsr-nudge-t";
    app.create_thread(&ws, thread, None, None, None, None).unwrap();
    let mut refusals = vec![];
    for (for_user, says) in [(true, "says the user needs to act"), (false, "reported news the user hasn't heard")] {
        for k in [6, 12, secret.len() - 1] {
            let text = format!("{}{secret} tail", "n".repeat(600 - k));
            call(port, &app, thread, "message_orchestrator", json!({"message": text, "for_user": for_user})).await;
            let mut refused = 0;
            for _ in 0..4 {
                let out = call(port, &app, &orch, "wait_for_threads", json!({"timeout_seconds": 1})).await;
                if out.contains("Not waiting yet: thread") {
                    assert!(out.contains(says), "{out}");
                    refused += 1;
                    refusals.push(out);
                }
            }
            assert_eq!(refused, 2, "for_user {for_user}, cut {k} bytes in: two refusals, then the notice");
        }
    }
    for r in &refusals {
        assert_eq!(leak(r, secret), None, "refusal: {r}");
    }
    let saved = std::fs::read_to_string(app.hub.path(&orch)).unwrap();
    assert_eq!(saved.matches("went back to waiting without telling you").count(), 6, "{saved}");
    assert_eq!(leak(&saved, secret), None, "the orchestrator's transcript");
    app.hub.broadcast(json!({"kind": "toast", "text": "after-nudges"}));
    c.until_toast("after-nudges").await;
    assert_eq!(leak(&c.seen, secret), None, "feed");
}

/// tell_user important adds a Needs-you entry titled with the text's first line, cut at
/// 140 chars; an urgent one is also pushed to the phone (ntfy). A secret across that cut
/// is redacted before it: in the push, list_needs_you, store.json and the feed
/// [review-wsredact round 2 MED needs_app.rs first_line].
#[tokio::test]
async fn a_secret_across_the_cut_of_a_needs_you_title_is_redacted() {
    let (app, port, orch, ws) = serve_paused("wsr-needs").await;
    let secret = "wsr_needscut_Lc8Bv5Xn1Qm7";
    app.vault.set(&ws, "WSR_NEEDS", secret, "approved").unwrap();
    app.vault.set(&ws, "NTFY_TOPIC", "wsr-needs-topic-0000", "approved").unwrap();
    let mut c = Client::connect(&app, port).await;
    let ks = [7, 12, secret.len() - 1];
    for k in ks {
        let marker = format!("needsmark{k:02}");
        let text = format!("{marker}{}{secret} tail\nsecond line", "y".repeat(140 - marker.len() - k));
        let out = call(port, &app, &orch, "tell_user", json!({"text": text, "important": true, "priority": "urgent"})).await;
        assert!(out.contains("added to Needs you"), "{out}");
        assert_eq!(leak(&out, secret), None, "tell_user's result");
    }
    let pushes: Vec<(String, String, String)> = crate::notify::recorded().into_iter().filter(|(_, _, b)| b.contains("needsmark")).collect();
    for k in ks {
        let marker = format!("needsmark{k:02}");
        assert!(pushes.iter().any(|(kind, _, b)| kind == "push:ntfy" && b.starts_with(&marker)), "no push for {marker}: {pushes:?}");
    }
    for (kind, title, body) in &pushes {
        assert_eq!(leak(&format!("{title} {body}"), secret), None, "{kind}: {body}");
    }
    let list = call(port, &app, &orch, "list_needs_you", json!({})).await;
    assert!(list.contains("needsmark07"), "{list}");
    assert_eq!(leak(&list, secret), None, "list_needs_you");
    let store = std::fs::read_to_string(app.paths.data_dir.join("state.json")).unwrap();
    assert!(store.contains("needsmark07"), "the entry is saved");
    assert_eq!(leak(&store, secret), None, "store.json");
    app.hub.broadcast(json!({"kind": "toast", "text": "after-needs"}));
    c.until_toast("after-needs").await;
    assert_eq!(leak(&c.seen, secret), None, "feed");
}

/// SW2 A4: the window's /ws output is unchanged by the scope stamp (golden). With a
/// workspace subscriber open (so the scoped bus runs), an orchestrator's event reaches the
/// window exactly as the transcript saved it: the same keys, no stamp or scope field, and
/// the workspace receiver gets the identical line.
#[tokio::test]
async fn window_ws_output_unchanged_by_the_scope_stamp() {
    let (app, port, _) = serve("wsr-golden").await;
    let ws = app.workspace();
    let id = {
        let mut st = app.store.lock().unwrap();
        let id = st.notes_mut(&ws).id.clone().unwrap();
        st.save();
        id
    };
    let mut scoped = app.hub.subscribe_ws(&id);
    let mut c = Client::connect(&app, port).await;
    let key = crate::app::orch_key(&ws);
    let ts = app.hub.emit(&key, json!({"kind": "notice", "text": "WSR-GOLDEN"}));
    app.hub.broadcast(json!({"kind": "toast", "text": "WSR-GOLDEN-END"}));
    let frames = c.until_toast("WSR-GOLDEN-END").await;
    let got: Vec<&Value> = frames.iter().filter(|f| f["text"] == "WSR-GOLDEN").collect();
    assert_eq!(got.len(), 1, "{frames:#?}");
    // `epoch_seed` is on a transcript's first line only (the app may have written one before).
    // `ts` is compared as a number: a JSON float read back can differ in its last digit.
    assert!((got[0]["ts"].as_f64().unwrap() - ts).abs() < 1e-6, "{}", got[0]);
    let mut want = json!({"kind": "notice", "text": "WSR-GOLDEN", "ts": got[0]["ts"], "thread": key});
    if let Some(seed) = got[0].get("epoch_seed") {
        want["epoch_seed"] = seed.clone();
    }
    assert_eq!(*got[0], want);
    let saved = std::fs::read_to_string(app.hub.path(&key)).unwrap();
    let line = saved.lines().find(|l| l.contains("WSR-GOLDEN")).unwrap();
    assert_eq!(serde_json::from_str::<Value>(line).unwrap(), *got[0], "the window frame is the saved line");
    assert_eq!(scoped.try_recv().unwrap(), line, "the workspace receiver gets the same bytes");
}
