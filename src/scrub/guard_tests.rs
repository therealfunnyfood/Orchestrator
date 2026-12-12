//! K4 guards (docs/plan-scrub-sink.md §2.3): exact-line scans of the non-test source that
//! keep output on the scrubbed paths. Each scan has a planted-violation self-test. Lines are
//! read with the cut scan's `code_lines` (no `#[cfg(test)]` items, no `//` lines, `.chain`
//! continuations joined), and matched as whole trimmed lines, never as substrings.

use crate::vault::cut_scan_tests::{code_lines, rs_files};
use std::path::{Path, PathBuf};

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// (path under src/ with `/`, file text) of every non-test .rs file.
fn sources() -> Vec<(String, String)> {
    let src = src();
    let mut files = vec![];
    rs_files(&src, &mut files);
    files.iter().map(|f| (f.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/"), std::fs::read_to_string(f).unwrap())).collect()
}

// ---- hub_tx_is_private ----

/// Whether the `Hub` struct in `text` declares its sender `tx:` and not `pub tx:` (any `pub`).
fn hub_tx_private(text: &str) -> bool {
    let lines: Vec<String> = code_lines(text).into_iter().map(|(_, l)| l.trim().to_string()).collect();
    let Some(start) = lines.iter().position(|l| l == "pub struct Hub {") else { return false };
    let body: Vec<&String> = lines[start + 1..].iter().take_while(|l| *l != "}").collect();
    let private = body.iter().filter(|l| l.starts_with("tx:")).count() == 1;
    let public = body.iter().any(|l| l.starts_with("pub") && l.split_once(' ').is_some_and(|(_, rest)| rest.trim_start().starts_with("tx:")));
    private && !public
}

/// Backstop to the compiler: only the Hub's producer sink can send on its channel.
#[test]
fn hub_tx_is_private() {
    assert!(hub_tx_private(&std::fs::read_to_string(src().join("events.rs")).unwrap()), "events.rs: Hub.tx must not be pub");
}

#[test]
fn hub_tx_scan_sees_a_public_sender() {
    assert!(hub_tx_private("pub struct Hub {\n    tx: Sender<String>,\n    n: u64,\n}\n"));
    for planted in ["pub tx: Sender<String>,", "pub(crate) tx: Sender<String>,", "pub(super)  tx: Sender<String>,"] {
        assert!(!hub_tx_private(&format!("pub struct Hub {{\n    {planted}\n}}\n")), "{planted}");
    }
    assert!(!hub_tx_private("pub struct Hub {\n    n: u64,\n}\n"), "no sender found: not proven private");
}

// ---- sse_and_ws_sites_exact ----

/// Every place the app sends an SSE event or a WebSocket text frame. Each sends a line that
/// went through the Hub's producer sink, or a fixed or locally built frame.
/// (file, exact trimmed line, why it's safe).
const SITES: &[(&str, &str, &str)] = &[
    ("api/v1_events.rs", r##"return Event::default().id(n.to_string()).event("resync").data(r#"{"event":"resync"}"#);"##, "fixed resync frame"),
    ("api/v1_events.rs", "Event::default().id(n.to_string()).event(name).data(out)", "v1 frame of a bus line (redacted at the producer, then v1_scrub)"),
    ("api/v1_events.rs", r#"let ev = Event::default().id(n.to_string()).event("client_revoked").data(json!({"client": client.id}).to_string());"#, "a client id, no free text"),
    ("api/v1_events.rs", r##"let ev = Event::default().id(n.to_string()).event("resync").data(r#"{"event":"resync"}"#);"##, "fixed resync frame"),
    ("web.rs", "if socket.send(Message::Text(text.into())).await.is_err() { break 'feed }", "/ws: a bus line (redacted at the producer)"),
    ("web.rs", r#"if socket.send(Message::Text(json!({"kind": "resync"}).to_string().into())).await.is_err() { break }"#, "fixed resync frame"),
    ("web.rs", r##"Event::default().event("resync").data(r#"{"event":"resync"}"#)"##, "legacy feed: fixed resync frame"),
    ("web.rs", "Event::default().event(name).data(data)", "legacy feed: a bus line (redacted at the producer), size-bounded"),
    ("web.rs", r##"let ev = Event::default().event("resync").data(r#"{"event":"resync"}"#);"##, "legacy feed: fixed resync frame"),
    ("web.rs", r#"let _ = tx.send(Event::default().event("message").data(reply.to_string())).await;"#, "out of scope: the MCP reply to the calling agent (plan §2.3)"),
    ("web.rs", r#"if tx.send(Event::default().event("message").data(progress.to_string())).await.is_err() {"#, "out of scope: MCP progress to the calling agent (plan §2.3)"),
];

/// (file, trimmed line) of each SSE / WebSocket send site in `files`.
fn send_sites(files: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = vec![];
    for (rel, text) in files {
        for (_, l) in code_lines(text) {
            if l.contains("Event::default()") || l.contains("Message::Text(") {
                out.push((rel.clone(), l.trim().to_string()));
            }
        }
    }
    out
}

/// Sites not in `list` (new, unreviewed), and list entries no longer found (stale).
fn unlisted_and_stale(found: &[(String, String)], list: &[(&str, &str, &str)]) -> (Vec<String>, Vec<String>) {
    let new = found.iter().filter(|(f, l)| !list.iter().any(|(lf, ll, _)| lf == f && ll == l)).map(|(f, l)| format!("{f}: {l}")).collect();
    let stale = list.iter().filter(|(lf, ll, _)| !found.iter().any(|(f, l)| lf == f && ll == l)).map(|(f, l, _)| format!("{f}: {l}")).collect();
    (new, stale)
}

#[test]
fn sse_and_ws_sites_exact() {
    let (new, stale) = unlisted_and_stale(&send_sites(&sources()), SITES);
    assert!(new.is_empty(), "new SSE/WebSocket send sites: review each, then list it in SITES with why it's safe: {new:#?}");
    assert!(stale.is_empty(), "SITES entries no longer in the source: {stale:#?}");
}

#[test]
fn send_site_scan_sees_new_and_changed_sites() {
    let listed = [("w.rs", "Event::default().event(name).data(data)", "")];
    let text = "fn a() {\n    Event::default().event(name).data(data)\n}\nfn b() {\n    socket.send(Message::Text(raw.into())).await;\n    Event::default()\n        .event(\"x\")\n        .data(raw)\n}\n#[cfg(test)]\nmod tests {\n    fn t() { Event::default().data(raw); }\n}\n";
    let found = send_sites(&[("w.rs".to_string(), text.to_string())]);
    let (new, stale) = unlisted_and_stale(&found, &listed);
    assert_eq!(new, ["w.rs: socket.send(Message::Text(raw.into())).await;", "w.rs: Event::default().event(\"x\").data(raw)"]);
    assert!(stale.is_empty());
    let (_, stale) = unlisted_and_stale(&found, &[("w.rs", "Event::default().event(name)", "")]);
    assert_eq!(stale.len(), 1, "a substring of a line is not a match");
}

// ---- one_mcp_secret_store ----

/// Files outside scrub.rs that name `mcp_secrets` in non-test code.
fn mcp_secret_names(files: &[(String, String)]) -> Vec<String> {
    files.iter().filter(|(rel, _)| rel != "scrub.rs").flat_map(|(rel, text)| code_lines(text).into_iter().filter(|(_, l)| l.contains("mcp_secrets")).map(move |(n, l)| format!("{rel}:{n}: {}", l.trim()))).collect()
}

/// The MCP secrets live only in `scrub::Secrets` (review N4): no second store to drift.
#[test]
fn one_mcp_secret_store() {
    let hits = mcp_secret_names(&sources());
    assert!(hits.is_empty(), "{hits:#?}");
}

#[test]
fn mcp_secret_scan_sees_a_second_store() {
    let planted = [("app.rs".to_string(), "pub struct App {\n    mcp_secrets: Mutex<HashMap<String, String>>,\n}\n".to_string()), ("scrub.rs".to_string(), "fn mcp_secrets() {}\n".to_string())];
    assert_eq!(mcp_secret_names(&planted), ["app.rs:2: mcp_secrets: Mutex<HashMap<String, String>>,"]);
}

// ---- audit_append_callers ----

/// The only callers of `queue::audit_append`, each redacting first: (file, fn).
const AUDIT_CALLERS: &[(&str, &str)] = &[("app.rs", "audit"), ("app/clients_app.rs", "app_audit"), ("app/setreq_app.rs", "setreq_audit")];

/// The name of the fn a trimmed line declares, if it does.
fn fn_name(t: &str) -> Option<&str> {
    let at = t.find("fn ")?;
    if at > 0 && !t[..at].ends_with(' ') {
        return None;
    }
    let rest = &t[at + 3..];
    let end = rest.find(['(', '<'])?;
    Some(rest[..end].trim())
}

/// (file, enclosing fn, whether that fn has a `redact(` call up to and on the call's line) of each
/// `audit_append(` call outside its definition.
fn audit_callers(files: &[(String, String)]) -> Vec<(String, String, bool)> {
    let mut out = vec![];
    for (rel, text) in files {
        let lines = code_lines(text);
        for (i, (_, l)) in lines.iter().enumerate() {
            if !l.contains("audit_append(") || l.trim().starts_with("pub fn audit_append(") {
                continue;
            }
            let start = (0..=i).rev().find(|&j| fn_name(lines[j].1.trim()).is_some());
            let name = start.and_then(|j| fn_name(lines[j].1.trim())).unwrap_or("").to_string();
            let redacted = start.is_some_and(|j| lines[j..=i].iter().any(|(_, b)| b.contains("redact(")));
            out.push((rel.clone(), name, redacted));
        }
    }
    out
}

/// Plan §2.3 / §1 row 8: the hash-chained audit logs are written only from these 3 fns, and
/// each redacts its line before it appends.
#[test]
fn audit_append_callers() {
    let mut found = audit_callers(&sources());
    found.sort();
    let mut want: Vec<(String, String, bool)> = AUDIT_CALLERS.iter().map(|(f, n)| (f.to_string(), n.to_string(), true)).collect();
    want.sort();
    assert_eq!(found, want);
}

#[test]
fn audit_scan_sees_a_new_caller_and_a_missing_redact() {
    let text = "impl App {\n    pub fn audit(&self, line: &str) {\n        let line = crate::vault::redact(line);\n        crate::queue::audit_append(ws, &tip, &line);\n    }\n    fn raw(&self, line: &str) {\n        let _ = crate::queue::audit_append(ws, &tip, line);\n    }\n    fn one(&self) { let _ = crate::queue::audit_append(ws, \"\", \"x\"); }\n    fn after(&self, line: &str) {\n        crate::queue::audit_append(ws, &tip, line);\n        let _ = redact(line);\n    }\n}\n";
    let found = audit_callers(&[("app.rs".to_string(), text.to_string())]);
    let want = [("audit", true), ("raw", false), ("one", false), ("after", false)].map(|(n, r)| ("app.rs".to_string(), n.to_string(), r));
    assert_eq!(found, want, "a one-line fn is its own caller; a redact after the call doesn't count");
    assert_eq!(fn_name("pub(crate) fn app_audit(&self) {"), Some("app_audit"));
    assert_eq!(fn_name("let defn = 1;"), None);
}

/// `App::audit` redacts: a vault value in an audit line reaches the hash-chained log tagged.
#[test]
fn audit_line_redacts() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let value = format!("aud-{:016x}", rand::random::<u64>());
    crate::vault::tests::add_secret("AUDIT_LEAK", &value);
    let (app, ws, _) = crate::app::v1_test_app();
    app.audit(&ws, &format!("EXECUTED q9 said {value}"));
    let text = std::fs::read_to_string(Path::new(&ws).join("queue").join("audit.log")).unwrap();
    assert_eq!(crate::vault::tests::leak(&text, &value), None, "{text}");
    assert!(text.contains("EXECUTED q9 said [secret:AUDIT_LEAK]"), "{text}");
}
