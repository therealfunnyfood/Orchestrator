//! K1 tests of the one scrubber (docs/plan-scrub-sink.md §4). Most run on local sets
//! (`Secrets::fixed`); the ones about the global vault or the app hold `vault::tests::SERIAL`.

use super::*;
use crate::vault::tests::{add_secret, leak, SERIAL};
use serde_json::json;

/// `vault::redact` at 2680a21, over an explicit list (sorted longest first, as `VALUES` was).
fn old_vault_redact(values: &[(String, String)], s: &str) -> String {
    let mut values = values.to_vec();
    values.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
    let mut out = s.to_string();
    for (name, value) in values.iter().filter(|(_, v)| v.len() >= 6) {
        let tag = format!("[secret:{name}]");
        if out.contains(value.as_str()) {
            out = out.replace(value.as_str(), &tag);
        }
        let escaped = serde_json::to_string(value).unwrap_or_default();
        let escaped = escaped.trim_matches('"');
        if escaped != value && out.contains(escaped) {
            out = out.replace(escaped, &tag);
        }
    }
    out
}

/// `App::v1_scrub` at 2680a21: the vault, then the MCP secrets and the token (≥ 16 bytes).
fn old_v1_scrub(values: &[(String, String)], mcp: &[String], token: &str, s: &str) -> String {
    let mut out = old_vault_redact(values, s);
    let mut secrets = mcp.to_vec();
    secrets.push(token.to_string());
    for s in secrets.iter().filter(|s| s.len() >= 16) {
        if out.contains(s.as_str()) {
            out = out.replace(s.as_str(), "[redacted]");
        }
    }
    out
}

/// `vault::max_len` at 2680a21.
fn old_max_len(values: &[(String, String)]) -> usize {
    values.iter().filter(|(_, v)| v.len() >= 6)
        .map(|(_, v)| v.len().max(serde_json::to_string(v).map_or(0, |e| e.len().saturating_sub(2)))).max().unwrap_or(0)
}

fn owned(v: &[(&str, &str)]) -> Vec<(String, String)> {
    v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn esc(v: &str) -> String {
    serde_json::to_string(v).unwrap().trim_matches('"').to_string()
}

/// The union redaction gives exactly what v1 gave at 2680a21, on 50 strings mixing vault
/// values (raw, escaped, nested, non-ASCII, too short), the token and two MCP secrets.
#[test]
fn redact_matches_v1_scrub() {
    let vals = [("A_KEY", "alpha_secret_1"), ("LONGER_KEY", "alpha_secret_1_and_more"), ("QUOTED", "q\"uote\\d_val"), ("SHORT", "abc"), ("UNI", "héllo_wörld_9")];
    let token = "TOKEN_abcdefghijklmnopqrstuvwxyz0123";
    let sec = Secrets::fixed(&vals, Some(token));
    let m1 = sec.mcp_set("w1");
    let m2 = sec.mcp_set("w2");
    let mut frags: Vec<String> = vals.iter().map(|(_, v)| v.to_string()).collect();
    frags.extend(vals.iter().map(|(_, v)| esc(v)));
    frags.extend([token.to_string(), m1.clone(), m2.clone(), token[..20].to_string(), m1[10..].to_string(), "plain".into(), "é\n".into(), "\"".into()]);
    frags.push(json!({"kind": "text", "text": format!("{} {token}", vals[2].1)}).to_string());
    let n = frags.len();
    for i in 0..50 {
        let s = format!("<{}|{}{}>", frags[i % n], frags[(i * 7 + 3) % n], frags[(i * 13 + 5) % n]);
        assert_eq!(sec.redact(&s), old_v1_scrub(&owned(&vals), &[m1.clone(), m2.clone()], token, &s), "string {i}: {s}");
    }
}

/// The `vault::redact*` helpers (94 call sites) behave as at 2680a21: vault values only, no
/// token tag, even while a handle with a token exists.
#[test]
fn vault_delegate_unchanged() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let value = "deleg_Secret\"v\\9";
    add_secret("DELEG_KEY", value);
    let token = format!("tok_{:032x}", rand::random::<u128>());
    let app_set = Secrets::new(Source::Global, Some(token.clone()));
    let text = format!("a {value} b {} c {token}", esc(value));
    let values = crate::vault::VALUES.read().unwrap().clone();
    assert_eq!(crate::vault::redact(&text), old_vault_redact(&values, &text));
    assert!(crate::vault::redact(&text).contains(&token), "no token tag from the vault helpers");
    assert_eq!(Secrets::global_vault_only().max_len(), old_max_len(&values));
    assert!(!app_set.redact(&text).contains(&token), "the app's set has the token");
    assert_eq!(leak(&app_set.redact(&text), value), None);
}

/// The token and MCP secrets are kept only at 16 bytes and up; vault values at 6.
#[test]
fn extras_floor_16() {
    let sec = Secrets::fixed(&[("V6", "sixsix"), ("V5", "fivee")], Some("fifteen_chars_x"));
    assert_eq!(sec.redact("sixsix fivee fifteen_chars_x"), "[secret:V6] fivee fifteen_chars_x");
    assert_eq!(sec.max_len(), 6);
    let sec = Secrets::fixed(&[], Some("sixteen_chars_xx"));
    assert_eq!(sec.redact("a sixteen_chars_xx b"), "a [redacted] b");
    assert_eq!(sec.max_len(), 16);
}

/// The turn's end drops its MCP secret from the app's set (the snapshot shrinks), so it's
/// neither redacted nor accepted any more.
#[test]
fn mcp_secret_dropped_at_turn_end() {
    let (app, _, _) = crate::app::v1_test_app();
    let s = app.mcp_secret("worker-x");
    let before = app.hub.secrets().snapshot().unwrap().len();
    assert_eq!(app.v1_scrub(&s), "[redacted]");
    assert!(app.mcp_secret_ok("worker-x", &s));
    app.mcp_turn_end("worker-x");
    assert_eq!(app.hub.secrets().snapshot().unwrap().len(), before - 1);
    assert_eq!(app.v1_scrub(&s), s);
    assert!(!app.mcp_secret_ok("worker-x", &s));
}

/// A new secret for the same thread replaces the old one: the old is neither redacted nor
/// accepted.
#[test]
fn replaced_mcp_secret_drops_old() {
    let sec = Secrets::fixed(&[], None);
    let s1 = sec.mcp_set("k");
    let s2 = sec.mcp_set("k");
    assert_ne!(s1, s2);
    assert_eq!(sec.redact(&s1), s1);
    assert_eq!(sec.redact(&s2), "[redacted]");
    assert!(!sec.mcp_ok("k", &s1));
    assert!(sec.mcp_ok("k", &s2));
    assert_eq!(sec.snapshot().unwrap().len(), 1);
}

/// Each cut and shape, at and around the limit, on multi-byte text; and the secret is
/// redacted before every cut, so no 6 bytes of it are left at any cut point.
#[test]
fn clip_cuts_after_redacting_at_every_point() {
    let secret = "cutscan_Q7wE4rT9yU2i";
    // A two-line secret: picking the first line before redacting would leave half.
    let two = "cutscan_line1_Zx8Kq\ncutscan_line2_Vb5Np";
    let sec = Secrets::fixed(&[("CUT_SCAN", secret), ("CUT_SCAN_TWO", two)], None);
    let plain = Secrets::fixed(&[], None);
    assert_eq!(plain.clip("héllo", Shape::AsIs, Cut::Chars(2)), ("hé".to_string(), 3));
    assert_eq!(plain.clip("héllo", Shape::AsIs, Cut::Chars(5)), ("héllo".to_string(), 0));
    assert_eq!(plain.clip("héllo", Shape::AsIs, Cut::Bytes(2)), ("h".to_string(), 5));
    assert_eq!(plain.clip("héllo", Shape::AsIs, Cut::LastChars(4)), ("éllo".to_string(), 1));
    assert_eq!(plain.clip("héllo", Shape::AsIs, Cut::LastBytes(5)), ("éllo".to_string(), 1));
    assert_eq!(plain.clip("héllo", Shape::AsIs, Cut::LastBytes(4)), ("llo".to_string(), 3));
    assert_eq!(plain.clip("héllo", Shape::AsIs, Cut::LastBytes(9)), ("héllo".to_string(), 0));
    assert_eq!(plain.clip("\n  \n  first  line \nsecond", Shape::FirstLine, Cut::Chars(99)).0, "first  line");
    assert_eq!(plain.clip(" a \n\t b  ", Shape::OneLine, Cut::Chars(99)).0, "a b");
    assert_eq!(plain.line("abcdef", Shape::AsIs, 4), "abc…");
    assert_eq!(plain.line("abcd", Shape::AsIs, 4), "abcd");
    let leaks = |t: &str| leak(t, secret).or(leak(t, "cutscan_line1_Zx8Kq")).or(leak(t, "cutscan_line2_Vb5Np"));
    for pad in 0..30 {
        let s = format!("{}{secret} {two} tail", "é".repeat(pad));
        for n in 0..s.len() + 2 {
            for cut in [Cut::Chars(n), Cut::Bytes(n), Cut::LastChars(n), Cut::LastBytes(n)] {
                for shape in [Shape::AsIs, Shape::OneLine, Shape::FirstLine] {
                    let (t, _) = sec.clip(&s, shape, cut);
                    assert_eq!(leaks(&t), None, "{shape:?} {cut:?} pad {pad}: {t}");
                }
            }
        }
    }
}

/// `max_len` is the longest form of the longest secret (here its escaped form), and holding
/// back `max_len - 1` catches it at every split of a stream; one byte less leaks.
#[test]
fn hold_is_longest_minus_one() {
    let longest = "long\"est_secret\\value";
    let sec = Secrets::fixed(&[("SHORTER", "short_secret"), ("LONGEST", longest)], None);
    let e = esc(longest);
    assert!(e.len() > longest.len());
    assert_eq!(sec.max_len(), e.len());
    let whole = format!("before {e} after");
    let want = "before [secret:LONGEST] after";
    let run = |a: &str, b: &str, hold: usize| {
        let mut sc = StreamScrub::default();
        let mut out = sc.push_part("", "t", "h", 0, 1, a, hold, |s| sec.redact(s)).unwrap();
        out += &sc.push_part("", "t", "h", 0, 2, b, hold, |s| sec.redact(s)).unwrap();
        out + &sc.end("", "t", "h", |s| sec.redact(s)).map(|(_, _, s)| s).unwrap_or_default()
    };
    let mut short_leaks = false;
    for i in 1..whole.len() {
        assert_eq!(run(&whole[..i], &whole[i..], sec.max_len() - 1), want, "split at {i}");
        short_leaks |= run(&whole[..i], &whole[i..], sec.max_len() - 2) != want;
    }
    assert!(short_leaks, "one byte less held must leak at some split");
}

/// Fail closed: a poisoned lock hides the text instead of passing it through.
#[test]
fn poisoned_set_hides_text() {
    let sec = Secrets::fixed(&[("P_KEY", "poison_secret")], None);
    assert_eq!(sec.redact("a poison_secret"), "a [secret:P_KEY]");
    let _ = std::thread::scope(|s| s.spawn(|| {
        let _w = sec.cache.write().unwrap();
        panic!("poison the cache (expected in this test)");
    }).join());
    assert_eq!(sec.redact("a poison_secret"), HIDDEN);
    assert_eq!(sec.clip("a poison_secret", Shape::AsIs, Cut::Chars(99)).0, HIDDEN);
    let sec = Secrets::fixed(&[("P_KEY", "poison_secret")], None);
    let _ = std::thread::scope(|s| s.spawn(|| {
        let _m = sec.mcp.lock().unwrap();
        panic!("poison the MCP map (expected in this test)");
    }).join());
    assert_eq!(sec.redact("a poison_secret"), HIDDEN);
}

/// An MCP secret is in every snapshot taken after `mcp_set` returns: sequentially, and
/// while another thread keeps snapshotting (the generation is bumped after the store).
#[test]
fn mcp_gen_after_store() {
    let sec = Secrets::fixed(&[], None);
    assert_eq!(sec.redact("x"), "x");
    let s = sec.mcp_set("k");
    assert_eq!(sec.redact(&s), "[redacted]");
    let sec = Arc::new(Secrets::fixed(&[], None));
    let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    let (ack_tx, ack_rx) = std::sync::mpsc::channel::<()>();
    // Lockstep on one key: each new secret is checked by another thread before the next
    // replaces it, while two threads keep snapshotting. The reader counts misses (no assert
    // inside a thread), and a drop guard sets `done` however the main loop ends (a panic
    // included), so the snapshot threads always stop and the scope joins.
    struct StopOnDrop<'a>(&'a std::sync::atomic::AtomicBool);
    impl Drop for StopOnDrop<'_> {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }
    let missed = std::thread::scope(|sc| {
        for _ in 0..2 {
            sc.spawn(|| {
                while !done.load(Ordering::Relaxed) {
                    let _ = sec.snapshot();
                }
            });
        }
        let _stop = StopOnDrop(&done);
        let shared = &sec;
        let reader = sc.spawn(move || {
            let mut missed = 0;
            for s in rx {
                missed += usize::from(shared.redact(&s) != "[redacted]");
                let _ = ack_tx.send(());
            }
            missed
        });
        for _ in 0..20_000 {
            if tx.send(sec.mcp_set("k")).is_err() || ack_rx.recv().is_err() {
                break;
            }
        }
        drop(tx);
        reader.join()
    });
    assert_eq!(missed.ok(), Some(0), "a secret stored before a snapshot was missing from it");
}

/// review N4: the API token isn't in the MCP map, so a thread named `token` can't replace
/// or drop it: still redacted on the bus, in the transcript and by v1.
#[test]
fn thread_named_token_keeps_api_token() {
    let (app, _, _) = crate::app::v1_test_app();
    let token = app.token.clone();
    assert!(token.len() >= MIN_EXTRA);
    let mut rx = app.hub.subscribe_all();
    let _ = app.mcp_secret("token");
    app.mcp_turn_end("token");
    app.hub.emit("tokthread", json!({"kind": "text", "text": format!("the token {token}")}));
    app.hub.broadcast(json!({"kind": "toast", "text": format!("error: {token}")}));
    let mut sent = String::new();
    while let Ok(m) = rx.try_recv() {
        sent.push_str(&m);
    }
    assert!(!sent.contains(&token) && sent.contains("[redacted]"), "{sent}");
    let saved = std::fs::read_to_string(app.hub.path("tokthread")).unwrap();
    assert!(!saved.contains(&token) && saved.contains("[redacted]"), "{saved}");
    assert_eq!(app.v1_scrub(&token), "[redacted]");
}

/// `mcp_ok` accepts only the stored secret, and the app keeps no second map of them.
#[test]
fn mcp_ok_constant_time_and_one_source() {
    let sec = Secrets::fixed(&[], Some("api_token_api_token_api"));
    assert!(!sec.mcp_ok("k", ""), "no secret yet: refused");
    let s = sec.mcp_set("k");
    assert!(sec.mcp_ok("k", &s));
    assert!(!sec.mcp_ok("k", &s[..39]));
    assert!(!sec.mcp_ok("k", &format!("{s}x")));
    assert!(!sec.mcp_ok("other", &s));
    assert!(!sec.mcp_ok("k", "api_token_api_token_api"));
    assert!(!include_str!("../app.rs").contains("mcp_secrets"), "App keeps its MCP secrets only in `secrets`");
    assert!(!include_str!("../app/v1_app.rs").contains("mcp_secrets"));
}

/// The 6 text writers K3 moves onto `append_text` write exactly these bytes today (time
/// stamps masked): the format each keeps, tabs and the ledger's newline included.
#[test]
fn append_text_writers_golden() {
    let dir = std::env::temp_dir().join(format!("orch-scrub-golden-{}", rand::random::<u64>()));
    std::fs::create_dir_all(&dir).unwrap();
    let read = |p: &std::path::Path| std::fs::read_to_string(p).unwrap();
    // Replace the first `n` bytes of each line (a time stamp of digits, '-', ':', ' ') with <ts>.
    let mask = |text: &str, skip: usize, n: usize| -> String {
        text.split_inclusive('\n').map(|l| {
            let stamp = &l[skip..skip + n];
            assert!(stamp.chars().all(|c| c.is_ascii_digit() || "-: ".contains(c)), "not a stamp: {l:?}");
            format!("{}<ts>{}", &l[..skip], &l[skip + n..])
        }).collect()
    };
    // config::log_line: "{%Y-%m-%d %H:%M:%S} {line}\n".
    crate::config::log_line(&dir, "cfg line\twith tab");
    assert_eq!(mask(&read(&dir.join("orchestrator.log")), 0, 19), "<ts> cfg line\twith tab\n");
    // tasks::log_line (via create): "{%Y-%m-%d %H:%M} {one_line(line)}\n".
    let t = crate::tasks::create(&dir, crate::tasks::Task { title: "Golden title".into(), ..Default::default() }).unwrap();
    let log = read(&dir.join(crate::tasks::DIR).join("log.md"));
    assert_eq!(mask(&log, 0, 16), format!("<ts> {} created: Golden title\n", t.name()));
    // tasks::append_task_log: one stamped line each, each made one line.
    crate::tasks::append_task_log(&dir, t.id, &["a  b\nc".into(), "second".into()]).unwrap();
    let tl = read(&dir.join(crate::tasks::DIR).join(crate::tasks::task_log_rel(t.id)));
    assert_eq!(mask(&tl, 0, 16), "<ts> a b c\n<ts> second\n");
    // Brain::log: "- {%Y-%m-%d %H:%M} {line}\n".
    let b = crate::brain::Brain::open(&crate::brain::Scope::Workspace(dir.clone())).unwrap();
    let rel = b.write(&crate::brain::Note { title: "Golden note".into(), body: "body text".into(), ..Default::default() }).unwrap();
    let bl = read(&dir.join(crate::tasks::DIR).join("brain").join("log.md"));
    assert_eq!(mask(&bl, 2, 16), format!("- <ts> wrote {rel}\n"));
    // The fake notification log: "{%Y-%m-%d %H:%M:%S}\t{kind}\t{title}\t{body}\n".
    let fake = dir.join("notifications-fake.log");
    crate::notify::use_fake(fake.clone());
    let title = format!("golden-{}", rand::random::<u32>());
    crate::notify::toast(&title, "body\there");
    let (t1, b1) = crate::notify::summary_line(&title, "body\there");
    let mine: String = read(&fake).split_inclusive('\n').filter(|l| l.contains(&title)).collect();
    assert_eq!(mask(&mine, 0, 19), format!("<ts>\ttoast\t{t1}\t{b1}\n"));
    // ledger.csv: a row per booking, a newline first when the file doesn't end in one.
    let (app, ws, _) = crate::app::v1_test_app();
    let ledger = std::path::Path::new(&ws).join("ledger").join("ledger.csv");
    std::fs::create_dir_all(ledger.parent().unwrap()).unwrap();
    for (name, cost, start) in [("golden-led", 1.25, "date,line\n"), ("golden-led2", 0.5, "x,y")] {
        std::fs::write(&ledger, start).unwrap();
        app.store.lock().unwrap().threads.push(crate::store::ThreadRow { name: name.into(), workspace: ws.clone(), tag: "line-a".into(), cost_usd: cost, ..Default::default() });
        app.set_resolved(name, true, "", "orchestrator").unwrap();
        let text = read(&ledger);
        let row = &text[start.len() + usize::from(!start.ends_with('\n'))..];
        if !start.ends_with('\n') {
            assert_eq!(&text[..start.len() + 1], format!("{start}\n"));
        }
        assert_eq!(mask(row, 0, 10), format!("<ts>,line-a,tokens,{name},{:.4},paid,\n", -cost));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// The streaming scrubber's own rules (moved from events.rs; the /ws tests in
// web/ws_tests.rs run the rest end to end).

fn scrub_x(s: &str) -> String {
    s.replace("SECRETVALUE", "[x]")
}

/// A turn that starts again at n = 1 (same thread and turn id, its end never seen)
/// drops what it held: the old text isn't sent as part of the new turn.
#[test]
fn stream_scrub_a_turn_restarting_at_one_drops_the_old_held_text() {
    let mut sc = StreamScrub::default();
    assert_eq!(sc.push_part("", "t", "r", 0, 1, "old text", 20, scrub_x).as_deref(), Some(""));
    assert_eq!(sc.push_part("", "t", "r", 0, 1, "new", 20, scrub_x).as_deref(), Some(""));
    assert_eq!(sc.end("", "t", "r", scrub_x), Some((0, 2, "new".to_string())));
    assert_eq!(sc.end("", "t", "r", scrub_x), None, "ended once");
}

/// Turns are told apart by workspace too: the same thread and turn id in another
/// workspace is another turn, so its half of a secret isn't joined to this one's.
#[test]
fn stream_scrub_the_same_turn_id_in_another_workspace_is_another_turn() {
    let mut sc = StreamScrub::default();
    assert_eq!(sc.push_part("w1", "orchestrator", "t-1", 0, 1, "a SECRE", 20, scrub_x).as_deref(), Some(""));
    assert_eq!(sc.push_part("w2", "orchestrator", "t-1", 0, 2, "TVALUE b", 20, scrub_x), None, "w2 never saw n = 1");
    assert_eq!(sc.end("w2", "orchestrator", "t-1", scrub_x), None);
    assert_eq!(sc.end("w1", "orchestrator", "t-1", scrub_x), Some((0, 2, "a SECRE".to_string())));
}

/// A gap forward in `n` (a delta lost) stops the turn: the next deltas and the end
/// send nothing, so the secret's first half held before the gap never goes out.
#[test]
fn stream_scrub_a_forward_gap_in_n_stops_the_turn() {
    let mut sc = StreamScrub::default();
    assert_eq!(sc.push_part("", "t", "g", 0, 1, "x SECRETV", 20, scrub_x).as_deref(), Some(""));
    assert_eq!(sc.push_part("", "t", "g", 0, 3, "ALUE_K7 y", 20, scrub_x), None, "n 2 was lost");
    assert_eq!(sc.push_part("", "t", "g", 0, 4, " more", 20, scrub_x), None);
    assert_eq!(sc.end("", "t", "g", scrub_x), None);
}

/// The hold rule alone, with this test's own redaction (no shared vault): holding
/// back `len - 1` bytes catches the secret at every split into 2 and 3 deltas, and
/// holding back one byte less lets part of it out.
#[test]
fn stream_scrub_holding_back_len_minus_one_catches_every_split_and_one_less_does_not() {
    let whole = "before SECRETVALUE after";
    let hold = "SECRETVALUE".len() - 1;
    let run = |parts: &[&str], hold: usize| {
        let mut sc = StreamScrub::default();
        let mut out = String::new();
        for (i, p) in parts.iter().enumerate() {
            out += &sc.push_part("", "t", "h", 0, i as u64 + 1, p, hold, scrub_x).unwrap();
        }
        out + &sc.end("", "t", "h", scrub_x).map(|(_, _, s)| s).unwrap_or_default()
    };
    let mut short_leaks = false;
    for i in 1..whole.len() {
        assert_eq!(run(&[&whole[..i], &whole[i..]], hold), "before [x] after", "split at {i}");
        short_leaks |= run(&[&whole[..i], &whole[i..]], hold - 1) != "before [x] after";
        for j in i + 1..whole.len() {
            assert_eq!(run(&[&whole[..i], &whole[i..j], &whole[j..]], hold), "before [x] after", "split at {i}, {j}");
        }
    }
    assert!(short_leaks, "with one byte less held, some split must leak");
}

/// The end scrubs the held text again: a secret that only the end's redaction knows
/// (added to the vault since the last delta) is still replaced.
#[test]
fn stream_scrub_the_end_scrubs_the_held_text_again() {
    let mut sc = StreamScrub::default();
    assert_eq!(sc.push_part("", "t", "e", 0, 1, "tail SECRETVALUE", 20, |s: &str| s.to_string()).as_deref(), Some(""));
    assert_eq!(sc.end("", "t", "e", scrub_x), Some((0, 2, "tail [x]".to_string())));
}

/// review-072s2a MED 4: v1's streams use this scrubber with parts (`push_part`). A part
/// change makes what that turn still holds context only (never sent in the new bubble),
/// leaves another turn on the same thread alone, still catches a secret across the
/// change, and `end` names the last part.
#[test]
fn stream_scrub_a_part_change_keeps_the_old_tail_as_context_for_that_turn_only() {
    let mut sc = StreamScrub::default();
    let hold = 10;
    assert_eq!(sc.push_part("w", "t", "a", 1, 1, "first part text", hold, scrub_x).as_deref(), Some("first"));
    assert_eq!(sc.push_part("w", "t", "b", 1, 1, "other turn text!", hold, scrub_x).as_deref(), Some("other "));
    assert_eq!(sc.push_part("w", "t", "a", 2, 2, " second", hold, scrub_x).as_deref(), Some(""));
    assert_eq!(sc.end("w", "t", "a", scrub_x), Some((2, 3, " second".to_string())));
    assert_eq!(sc.push_part("w", "t", "b", 1, 2, " more", hold, scrub_x).as_deref(), Some("turn "));
    assert_eq!(sc.end("w", "t", "b", scrub_x), Some((1, 3, "text! more".to_string())));
    assert_eq!(sc.push_part("w", "t", "c", 1, 1, "aa SECRE", hold, scrub_x).as_deref(), Some(""));
    assert_eq!(sc.push_part("w", "t", "c", 2, 2, "TVALUE bb", hold, scrub_x).as_deref(), Some(""));
    assert_eq!(sc.end("w", "t", "c", scrub_x), Some((2, 3, "[x] bb".to_string())));
}

/// review-scrub-k1 LOW: the set is sorted longest first as a whole, so a vault value
/// inside the API token (or an MCP secret) can't split it and leave the rest in clear.
#[test]
fn vault_value_inside_the_token_is_redacted_whole() {
    let token = "tok_prefix_inner_value_suffix_123";
    let sec = Secrets::fixed(&[("INNER", "inner_value")], Some(token));
    assert_eq!(sec.redact(&format!("a {token} b")), "a [redacted] b");
    assert_eq!(sec.redact("just inner_value"), "just [secret:INNER]");
    let mcp = sec.mcp_set("k");
    let sec2 = Secrets::fixed(&[("MCP_PART", &mcp[5..20])], None);
    sec2.mcp.lock().unwrap().insert("k".into(), mcp.clone());
    sec2.mcp_gen.fetch_add(1, Ordering::Release);
    assert_eq!(sec2.redact(&mcp), "[redacted]");
}
