//! The limits table (docs/phone-client-protocol.md §7; design 0.7.2b "Documented limits and
//! charsets") against the constants in code, the sums that keep a whole entry under the
//! response cap, and every id the server makes against `[A-Za-z0-9_.-]`. Live server over
//! real TCP for the ids; nothing starts a turn or shows on screen.

use super::routes::{body_cap, ROUTES};
use super::v1::{ENVELOPE_RESERVE, MAX_BYTES_MIN, RESPONSE_CAP};
use super::v1_intent_tests::{j, setup};
use super::v1_media as media;
use serde_json::{json, Value};

const DOC: &str = include_str!("../../docs/phone-client-protocol.md");

/// The §7 table row whose first cell is `label`.
fn row(label: &str) -> &'static str {
    let at = DOC.find("## 7. Limits and charsets").expect("phone-client-protocol has §7");
    let end = DOC[at..].find("\n## 8.").map_or(DOC.len(), |e| at + e);
    DOC[at..end].lines().find(|l| l.starts_with(&format!("| {label} |"))).unwrap_or_else(|| panic!("no §7 row {label:?}"))
}

fn kib(n: usize) -> String {
    assert_eq!(n % 1024, 0, "{n} isn't whole KiB");
    format!("{} KiB", n / 1024)
}

fn mib(n: usize) -> String {
    assert_eq!(n % (1024 * 1024), 0, "{n} isn't whole MiB");
    format!("{} MiB", n / (1024 * 1024))
}

/// `8000` -> `8,000`.
fn thousands(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn cap(method: &str, path: &str) -> usize {
    body_cap(ROUTES.iter().find(|r| r.method == method && r.path == path).unwrap_or_else(|| panic!("no route {method} {path}")))
}

/// Every number in the table is the code's. Mutation-checked: changing a constant (or the
/// row) fails this.
#[test]
fn the_limits_table_matches_the_code() {
    use crate::app::{PHONE_HASHED_MAX, PLAN_ITEMS_MAX, PLAN_ITEM_MAX, STREAMS_PER_CLIENT, STREAMS_TOTAL, V1_INBOX_FILE_MAX};
    use crate::events::{MAX_FIELD, MESSAGE_SERVED_MAX, MESSAGE_TEXT_ESCAPED_MAX, MESSAGE_TEXT_MAX};
    use super::v1_routes::{STATE_LINES_MAX, STATE_NEEDS_MAX, STATE_PENDING_MAX, STATE_THREADS_MAX, TEXT_PIECE_ESCAPED_MAX, TEXT_PIECE_MAX};
    let upload = cap("POST", "/workspaces/{ws}/threads/{t}/media");
    assert_eq!(upload, cap("POST", "/workspaces/{ws}/inbox"), "one row says both");
    let checks: Vec<(&str, Vec<String>)> = vec![
        ("Request body", vec![
            format!("JSON {}", kib(cap("POST", "/workspaces/{ws}/threads/{t}/messages"))),
            format!("manual file {}", mib(cap("POST", "/workspaces/{ws}/queue/{item}/files"))),
            format!("inbox and upload {} ({} as base64)", mib(upload), mib(V1_INBOX_FILE_MAX)),
        ]),
        ("**Response body**", vec![format!("≤ {}, every route", kib(RESPONSE_CAP)), format!("`max_bytes` ({}–{}, default {})", kib(MAX_BYTES_MIN), kib(RESPONSE_CAP), kib(RESPONSE_CAP))]),
        ("Message text", vec![
            format!("served whole up to {} (and {} once JSON-escaped", kib(MESSAGE_TEXT_MAX), kib(MESSAGE_TEXT_ESCAPED_MAX)),
            format!("in ≤ {} pieces (≤ {} escaped)", kib(TEXT_PIECE_MAX), kib(TEXT_PIECE_ESCAPED_MAX)),
        ]),
        ("Other message fields", vec![format!("every string over {} bytes clipped", thousands(MAX_FIELD)), format!("still over {} keeps", kib(MESSAGE_SERVED_MAX))]),
        ("Needs you entry", vec![format!("hashed text over {}, or the entry over {} as JSON", kib(PHONE_HASHED_MAX), kib(PHONE_HASHED_MAX)), format!("over {} bytes clipped", thousands(MAX_FIELD))]),
        ("`/state`, `/snapshot` lists", vec![
            format!("threads {STATE_THREADS_MAX}, pending {STATE_PENDING_MAX}, Needs you {STATE_NEEDS_MAX}"),
            format!("lines {STATE_LINES_MAX};"),
            format!("at most {} bytes", thousands(MAX_FIELD)),
        ]),
        ("Queue item", vec![format!("over {} as JSON", kib(PHONE_HASHED_MAX)), format!("over {} bytes clipped", thousands(MAX_FIELD))]),
        ("Media, attachments (`full`)", vec![format!("files ≤ {}; ranges ≤ {} per response", mib(media::MEDIA_FILE_MAX as usize), kib(media::RANGE_MAX as usize))]),
        ("Thumbnails", vec![format!("JPEG ≤ {} px", media::THUMB_PX)]),
        ("Inbox", vec![format!("{} a file, {} per client per day", mib(V1_INBOX_FILE_MAX), mib(crate::app::V1_INBOX_DAY_MAX))]),
        ("Uploads", vec![format!("{} a file, {} per client per day, {} unattached, kept {} h", mib(media::UPLOAD_MAX), mib(media::UPLOAD_DAY_MAX), media::UPLOADS_UNATTACHED_MAX, media::UPLOAD_TTL_S as usize / 3600)]),
        ("Attachments", vec![format!("{} per message", super::v1_writes::MAX_ATTACHMENTS)]),
        ("Event text", vec![format!("{} bytes per field", thousands(MAX_FIELD)), format!("whole event's `data` ≤ {}", kib(super::v1_events::EVENT_MAX))]),
        ("Task list", vec![format!("{PLAN_ITEMS_MAX} items of {PLAN_ITEM_MAX} bytes")]),
        ("SSE", vec![format!("{STREAMS_PER_CLIENT} streams per client, {STREAMS_TOTAL} in all, {} h each", super::v1_events::MAX_LIFETIME_S as usize / 3600)]),
        ("Nonce caches", vec![format!("{} entries", thousands(super::auth::NONCE_CAP))]),
        ("upload `name`", vec![format!("1–{} of `[A-Za-z0-9._ -]`", media::UPLOAD_NAME_MAX)]),
    ];
    for (label, wants) in checks {
        let r = row(label);
        for w in wants {
            assert!(r.contains(&w), "§7 {label}: the code says {w:?}; the row is: {r}");
        }
    }
}

/// The sums the caps rely on: an entry served whole (a queue item or Needs you entry just
/// under `PHONE_HASHED_MAX`, with its `tainted` lists and served extras) plus the envelope
/// fits the response cap; so do a text piece, a clipped message and a range; an upload's
/// base64 fits its body cap.
#[test]
fn whole_entries_fit_the_response_cap() {
    use crate::app::{PHONE_HASHED_MAX, V1_INBOX_FILE_MAX};
    // Room for `tainted` lists, `payload_hash`, `too_large`/`fields_clipped` and the like
    // on one entry: a few hundred bytes today; 64 KiB is the margin kept.
    const TAINT_MARGIN: usize = 64 * 1024;
    // Checked at compile time: raising a constant past these fails the build.
    const { assert!(PHONE_HASHED_MAX + ENVELOPE_RESERVE + TAINT_MARGIN < RESPONSE_CAP) };
    // A text piece's body is the piece and five small fields (`tainted: ["text"]`).
    const { assert!(super::v1_routes::TEXT_PIECE_ESCAPED_MAX + ENVELOPE_RESERVE <= RESPONSE_CAP) };
    const { assert!(crate::events::MESSAGE_SERVED_MAX + ENVELOPE_RESERVE + TAINT_MARGIN <= RESPONSE_CAP) };
    const { assert!(media::RANGE_MAX as usize <= RESPONSE_CAP && MAX_BYTES_MIN <= RESPONSE_CAP) };
    for path in ["/workspaces/{ws}/inbox", "/workspaces/{ws}/threads/{t}/media"] {
        assert!(V1_INBOX_FILE_MAX.div_ceil(3) * 4 + 1024 <= cap("POST", path), "{path}: 25 MiB as base64 plus its JSON");
    }
    assert_eq!(media::UPLOAD_MAX, V1_INBOX_FILE_MAX);
}

/// Every `[A-Za-z0-9_.-]`, 1 to 128 long.
fn id_ok(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// The one documented exception (the orchestrator's decision, 2026-11-29): a Needs you
/// entry for a queue item is `queue:<item id>` or `manual:<item id>` (released in 0.7.1;
/// `:` needs no percent-encoding in a path segment).
fn need_id_ok(s: &str) -> bool {
    ["queue:", "manual:"].iter().any(|p| s.strip_prefix(p).is_some_and(id_ok))
}

/// The server-made ids in `v`: values of these keys, at any depth.
fn ids(v: &Value, out: &mut Vec<(String, String)>) {
    const KEYS: [&str; 11] = ["id", "ws", "mid", "item_id", "thread_epoch", "rev", "next_cursor", "request_id", "install_id", "client", "latest_mid"];
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                if KEYS.contains(&k.as_str()) {
                    match x {
                        Value::String(s) => out.push((k.clone(), s.clone())),
                        Value::Number(n) => out.push((k.clone(), n.to_string())),
                        _ => {}
                    }
                }
                ids(x, out);
            }
        }
        Value::Array(a) => a.iter().for_each(|x| ids(x, out)),
        _ => {}
    }
}

/// Every id the server makes, on every route that lists one, is from `[A-Za-z0-9_.-]`:
/// workspace, client, install, item, need, question, queued message, media and upload ids,
/// mids, epochs, revs, cursors and request ids. Mutation-checked: an upload id with a
/// character outside the set fails this.
#[tokio::test]
async fn every_id_the_server_makes_is_from_the_safe_charset() {
    let (t, c) = setup("b2-limits-ids").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    t.app.store.lock().unwrap().notes_mut(&t.a.0).paused = false;
    t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": "s", "payload": "p", "risk": "low", "tldr": "s", "recommend": "approve", "why": "w"}), vec![]).unwrap();
    for i in 0..3 {
        t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": format!("s{i}"), "payload": "p", "risk": "low", "tldr": "s", "recommend": "approve", "why": "w"}), vec![]).unwrap();
    }
    t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "A need".into(), tldr: "t".into(), why: "w".into(),
        priority: "today".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    let pic = std::env::temp_dir().join(format!("orch-limits-{}.png", std::process::id()));
    image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])).save(&pic).unwrap();
    t.app.hub.emit(&key, json!({"kind": "media", "path": pic.to_string_lossy(), "ext": "png", "size": 1, "caption": "c"}));
    t.app.hub.emit(&key, json!({"kind": "text", "text": "a reply"}));
    let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, b"hello");
    let (code, _, b) = t.req(&c, "POST", &format!("/api/v1/workspaces/{ws}/threads/orchestrator/media"), &json!({"name": "a b.txt", "data": b64}).to_string(), "").await;
    assert_eq!(code, 200, "{b}");
    let mut bodies = vec![j(&b)];
    let w = |p: &str| format!("/api/v1/workspaces/{ws}{p}");
    for path in [
        "/api/v1".to_string(), "/api/v1/me".into(), "/api/v1/workspaces".into(), "/api/v1/needs".into(),
        w("/state"), w("/snapshot"), w("/status"), w("/threads"), w("/threads/orchestrator"),
        w("/threads/orchestrator/messages"), w("/queue?limit=2"), w("/needs"), w("/questions"),
        w("/threads/orchestrator/queued"), w("/pauses"), w("/no-such-route"),
    ] {
        let (code, _, b) = t.req(&c, "GET", &path, "", "").await;
        assert!(code == 200 || code == 404, "{path}: {code} {b}");
        bodies.push(j(&b));
    }
    let mut found = vec![];
    for b in &bodies {
        ids(b, &mut found);
    }
    let kinds: std::collections::BTreeSet<&str> = found.iter().map(|(k, _)| k.as_str()).collect();
    for k in ["id", "ws", "mid", "thread_epoch", "rev", "next_cursor", "request_id", "install_id"] {
        assert!(kinds.contains(k), "no {k} was seen: the test lost its coverage ({kinds:?})");
    }
    assert!(found.iter().any(|(k, v)| k == "id" && media::is_upload_id(v)), "the upload id was seen");
    assert!(found.iter().any(|(k, v)| k == "id" && v.contains('.') || k == "id" && v.chars().all(|c| c.is_ascii_digit())), "a media id was seen");
    let bad: Vec<String> = found.iter().filter(|(k, v)| !id_ok(v) && !(k == "id" && need_id_ok(v))).map(|(k, v)| format!("{k} = {v:?}")).collect();
    assert!(bad.is_empty(), "ids outside [A-Za-z0-9_.-]: {bad:?}");
    let colon: Vec<&String> = found.iter().filter(|(_, v)| v.contains(':')).map(|(_, v)| v).collect();
    assert!(!colon.is_empty() && colon.iter().all(|v| need_id_ok(v)), "the queue Needs you ids were seen, and only they have ':': {colon:?}");
    // A `:` id in a path: plain and percent-encoded reach the same entry (params are
    // decoded; the signature covers the bytes as sent).
    let need = colon.iter().find(|v| v.starts_with("queue:")).unwrap().to_string();
    let mut answers = vec![];
    for seg in [need.clone(), need.replace(':', "%3A"), need.replace(':', "%3a")] {
        let (code, _, b) = t.req(&c, "POST", &w(&format!("/needs/{seg}/pin")), "{}", "").await;
        let v = j(&b);
        assert_ne!(v["error"].as_str(), Some("no_need"), "{seg}: {b}");
        answers.push((code, v["error"].clone()));
    }
    assert!(answers.windows(2).all(|p| p[0] == p[1]), "{answers:?}");
    let (code, _, b) = t.req(&c, "POST", &w("/needs/queue:nope/pin"), "{}", "").await;
    assert_eq!((code, j(&b)["error"].as_str()), (404, Some("no_need")), "an unknown queue: id is still unknown: {b}");
    let _ = std::fs::remove_file(&pic);
}
