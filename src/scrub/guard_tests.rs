//! K4 guards (docs/plan-scrub-sink.md §2.3): exact-line scans of the non-test source that
//! keep output on the scrubbed paths. Each scan has a planted-violation self-test. Lines are
//! read with the cut scan's `code_lines` (no `#[cfg(test)]` items, no `//` lines, `.chain`
//! continuations joined), and matched as whole trimmed lines, never as substrings.

use super::cut_scan_tests::{code_lines, rs_files};
use std::path::{Path, PathBuf};

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// (path under src/ with `/`, file text) of every non-test .rs file.
pub(super) fn sources() -> Vec<(String, String)> {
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
    ("web.rs", "Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,", "/ws: matches a received frame, sends nothing"),
    ("web.rs", r##"Event::default().event("resync").data(r#"{"event":"resync"}"#)"##, "legacy feed: fixed resync frame"),
    ("web.rs", "Event::default().event(name).data(data)", "legacy feed: a bus line (redacted at the producer), size-bounded"),
    ("web.rs", r##"let ev = Event::default().event("resync").data(r#"{"event":"resync"}"#);"##, "legacy feed: fixed resync frame"),
    ("web.rs", r#"let _ = tx.send(Event::default().event("message").data(reply.to_string())).await;"#, "out of scope: the MCP reply to the calling agent (plan §2.3)"),
    ("web.rs", r#"if tx.send(Event::default().event("message").data(progress.to_string())).await.is_err() {"#, "out of scope: MCP progress to the calling agent (plan §2.3)"),
    // Peer egress (SW2 A4): every byte to a peer leaves through the session's one frame
    // writer; each call of it sends a fixed frame or a dispatch reply (the gateway's Guest
    // profile applies to replies, V2).
    ("remote/session.rs", "self.carrier.send(Bytes::from(f)).await.map_err(|_| Reason::Carrier)", "Peer egress: the one frame writer (`Session::send`)"),
    ("remote/session.rs", "let _ = timeout(Duration::from_secs(2), self.send(&d)).await;", "Peer egress: the closing `refused`/`bye` frame (a fixed reason code)"),
    ("remote/session.rs", "if let Err(why) = s.send(&Down::Welcome { v: V_MAX }).await {", "Peer egress: fixed welcome frame"),
    ("remote/session.rs", r#"if let Err(why) = s.send(&res_err(id, 429, "busy", "too many requests in flight on this link")).await {"#, "Peer egress: fixed busy reply"),
    ("remote/session.rs", "if let Err(why) = s.send(&Down::Pong {}).await {", "Peer egress: fixed pong"),
    ("remote/session.rs", "if let Err(why) = s.send(&d).await {", "Peer egress: a dispatch reply (V2 puts the Guest profile on it in the gateway)"),
    ("remote/session.rs", "if let Err(why) = s.send(&Down::Ping {}).await {", "Peer egress: fixed ping"),
    ("remote/iroh_carrier.rs", "s.write_all(&frame).await.map_err(|e| e.to_string())", "Peer egress: the iroh carrier writes the frame `Session::send` encoded"),
    ("remote/iroh_carrier.rs", "let _ = tx.send(Err(e.to_string())).await;", "inbound: a read error handed to the session, not sent to the peer"),
    ("remote/iroh_carrier.rs", r#"let _ = tx.send(Err("a frame over the cap".into())).await;"#, "inbound: a read error handed to the session, not sent to the peer"),
    ("remote/iroh_carrier.rs", "let _ = tx.send(Err(e.to_string())).await;", "inbound: a read error handed to the session, not sent to the peer"),
    ("remote/iroh_carrier.rs", "if tx.send(Ok(Bytes::from(whole))).await.is_err() {", "inbound: a received frame handed to the session"),
    ("remote/mem.rs", r#"self.tx.send(frame).map_err(|_| "the other end is gone".to_string())"#, "Peer egress: the in-process carrier writes the frame `Session::send` encoded"),
];

/// (file, trimmed line) of each SSE / WebSocket / Peer send site in `files`: an SSE event, any
/// `Message::` use, and, in a file that uses axum WebSockets (names `WebSocket`, `ws::Message`
/// or imports from `extract::ws`), every send call however the frame is built (fail closed: a
/// channel send there is listed too); in the peer layer (`remote/`, SW2 A4), every send or
/// write call likewise.
fn send_sites(files: &[(String, String)]) -> Vec<(String, String)> {
    let mut out = vec![];
    for (rel, text) in files {
        let ws = ["WebSocket", "ws::Message", "extract::ws"].iter().any(|w| text.contains(w));
        let peer = rel.starts_with("remote/");
        for (_, l) in code_lines(text) {
            let ws_send = ws && [".send(", ".feed(", "send_all(", ".start_send("].iter().any(|p| l.contains(p));
            let peer_send = peer && [".send(", ".feed(", "send_all(", ".start_send(", "write_all(", ".write(", "send_bytes("].iter().any(|p| l.contains(p));
            if l.contains("Event::default()") || l.contains("Message::") || ws_send || peer_send {
                out.push((rel.clone(), l.trim().to_string()));
            }
        }
    }
    out
}

/// Sites beyond what `list` allows (new, unreviewed), and list entries not found (stale),
/// counted per (file, line): a line listed once covers one copy of it, not every copy.
pub(super) fn unlisted_and_stale(found: &[(String, String)], list: &[(&str, &str, &str)]) -> (Vec<String>, Vec<String>) {
    let listed = |f: &str, l: &str| list.iter().filter(|(lf, ll, _)| *lf == f && *ll == l).count();
    let in_found = |f: &str, l: &str| found.iter().filter(|(ff, fl)| ff == f && fl == l).count();
    let mut new = vec![];
    for (i, (f, l)) in found.iter().enumerate() {
        let nth = found[..i].iter().filter(|(ff, fl)| ff == f && fl == l).count();
        if nth >= listed(f, l) {
            new.push(format!("{f}: {l}"));
        }
    }
    let mut stale = vec![];
    for (i, (f, l, _)) in list.iter().enumerate() {
        let nth = list[..i].iter().filter(|(lf, ll, _)| lf == f && ll == l).count();
        if nth >= in_found(f, l) {
            stale.push(format!("{f}: {l}"));
        }
    }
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
    // A peer-layer send or write is a site however it's spelled; the same line elsewhere isn't.
    let peer = "fn a() {\n    carrier.send(raw).await;\n    s.write_all(&raw).await;\n}\n";
    let found = send_sites(&[("remote/x.rs".to_string(), peer.to_string()), ("other.rs".to_string(), peer.to_string())]);
    assert_eq!(found, [("remote/x.rs".to_string(), "carrier.send(raw).await;".to_string()), ("remote/x.rs".to_string(), "s.write_all(&raw).await;".to_string())]);
}

// ---- every_event_kind_classified (SW2 A4, I6) ----

/// What the event-kind scan found: the allowlist keys of kinds built from a literal, and
/// the (file, trimmed line) of each site that sets a kind from a non-literal.
struct KindScan {
    kinds: std::collections::BTreeSet<String>,
    dynamic: Vec<(String, String)>,
}

/// Every place the non-test source names an event kind: `"kind": X` in a `json!`,
/// `x["kind"] = json!(X)` / `X.into()` / `Value::from(X)`, with `"kind": "v1", "event": "Y"`
/// read as v1:Y, and `business_event(ws, X, …)` as business:X. A literal X is a kind. A
/// non-literal X in the assignment and `business_event` forms is a dynamic site, which must
/// be listed in `DYNAMIC_KINDS` (review-sw2-a4 LOW-3). Not covered: a non-literal
/// `"kind": expr` inside a `json!` object. That form is mostly non-event objects (view rows,
/// tool schemas, signing fixtures: 28 lines at 7a2219f), so listing them would bury the
/// event sites. An event built that way is still dropped by `filter` (unlisted = host-only).
fn emitted_kinds(files: &[(String, String)]) -> KindScan {
    let lit = |rest: &str| rest.strip_prefix('"').and_then(|r| r.split_once('"')).map(|(x, _)| x.to_string());
    let mut out = KindScan { kinds: Default::default(), dynamic: vec![] };
    for (rel, text) in files {
        for (_, l) in code_lines(text) {
            let mut dynamic = false;
            for (i, _) in l.match_indices("\"kind\":") {
                let rest = l[i + 7..].trim_start();
                let Some(kind) = lit(rest) else { continue };
                // An empty kind is a blank field of some other object, never an event (and
                // the filter drops it: no rule has an empty key).
                if kind.is_empty() {
                    continue;
                }
                let after = rest[kind.len() + 2..].trim_start();
                match after.strip_prefix(',').map(str::trim_start).and_then(|r| r.strip_prefix("\"event\":")).and_then(|r| lit(r.trim_start())) {
                    Some(ev) if kind == "v1" => out.kinds.insert(format!("v1:{ev}")),
                    _ => out.kinds.insert(kind),
                };
            }
            for (i, _) in l.match_indices("[\"kind\"]") {
                let Some(rhs) = l[i + 8..].trim_start().strip_prefix('=').filter(|r| !r.starts_with('=')) else { continue };
                let rhs = rhs.trim_start();
                let inner = rhs.strip_prefix("json!(").or_else(|| rhs.strip_prefix("Value::from(")).or_else(|| rhs.strip_prefix("serde_json::Value::from(")).unwrap_or(rhs);
                match lit(inner.trim_start()) {
                    Some(k) if !k.is_empty() => {
                        out.kinds.insert(k);
                    }
                    _ => dynamic = true,
                }
            }
            for (i, _) in l.match_indices("business_event(").filter(|_| !l.contains("fn business_event(")) {
                let Some((_, r)) = l[i + 15..].split_once(',') else { continue };
                match lit(r.trim_start()) {
                    Some(name) => {
                        out.kinds.insert(format!("business:{name}"));
                    }
                    None => dynamic = true,
                }
            }
            if dynamic {
                out.dynamic.push((rel.clone(), l.trim().to_string()));
            }
        }
    }
    out
}

/// Sites that set an event kind from a non-literal: (file, exact trimmed line, the keys it
/// can produce, why). Each key must be classified like a literal one.
const DYNAMIC_KINDS: &[(&str, &str, &[&str], &str)] = &[
    ("app.rs", "self.business_event(&ws, hint, Some(hint), extra);", &["business:urgent_buyer", "business:deadline_risk"], "business::push_hints names (urgent_buyer, deadline_risk)"),
    ("app.rs", "v[\"kind\"] = json!(k);", &[], "efficiency stats row grouped by job kind: a state.json view, never a hub event"),
    ("app/setreq_app.rs", "v[\"kind\"] = json!(r.op.kind.name());", &[], "a setting request's op kind in the v1 setreq view, never a hub event"),
];

/// Every event kind the source emits is either in `GUEST_EVENTS` or in `HOST_ONLY`, and the
/// filter drops every host-only one and any unknown kind (fail closed; mutation:
/// default-allow an unlisted kind).
#[test]
fn every_event_kind_classified() {
    use crate::share::guest_events::{filter, GUEST_EVENTS, HOST_ONLY};
    let scan = emitted_kinds(&sources());
    let dyn_list: Vec<(&str, &str, &str)> = DYNAMIC_KINDS.iter().map(|(f, l, _, w)| (*f, *l, *w)).collect();
    let (new, stale) = unlisted_and_stale(&scan.dynamic, &dyn_list);
    assert!(new.is_empty(), "event kinds set from a non-literal: list each in DYNAMIC_KINDS with the keys it can produce: {new:#?}");
    assert!(stale.is_empty(), "DYNAMIC_KINDS entries no longer in the source: {stale:#?}");
    let mut found = scan.kinds;
    found.extend(DYNAMIC_KINDS.iter().flat_map(|(.., keys, _)| keys.iter().map(|k| k.to_string())));
    for must in ["text", "delta", "user", "v1:message_created", "v1:turn_ended", "v1:client_enrolled", "business:needs_you", "business:needs_you_changed", "setting_request", "xws_request", "preview_workflow"] {
        assert!(found.contains(must), "the scan no longer sees {must}: {found:?}");
    }
    let guest: Vec<&str> = GUEST_EVENTS.iter().map(|r| r.key).collect();
    let unclassified: Vec<&String> = found.iter().filter(|k| !guest.contains(&k.as_str()) && !HOST_ONLY.contains(&k.as_str())).collect();
    assert!(unclassified.is_empty(), "classify each new event kind in share/guest_events.rs (GUEST_EVENTS or HOST_ONLY): {unclassified:?}");
    let both: Vec<&&str> = guest.iter().filter(|k| HOST_ONLY.contains(k)).collect();
    assert!(both.is_empty(), "both guest and host-only: {both:?}");
    // Each host-only kind, and kinds nobody listed, never pass, whatever their fields.
    for k in HOST_ONLY.iter().copied().chain(["made_up_kind", "v1:made_up", "business:made_up"]) {
        let (kind, event) = k.split_once(':').unwrap_or((k, ""));
        let mut ev = serde_json::json!({"kind": kind, "thread": "t", "text": "x", "audience": "workspace"});
        if !event.is_empty() {
            ev["event"] = serde_json::json!(event);
        }
        assert_eq!(filter(&ev), None, "{k} reached a guest");
    }
    assert_eq!(filter(&serde_json::json!({"text": "no kind"})), None);
}

#[test]
fn event_kind_scan_sees_each_form() {
    let text = "fn a() {\n    x(json!({\"kind\": \"alpha\", \"t\": 1}));\n    y(json!({\"kind\":\"v1\", \"event\": \"beta\"}));\n    self.business_event(ws, \"gamma\", None, json!({}));\n    ev[\"kind\"] = json!(\"delta2\");\n    ev[\"kind\"] = \"eps\".into();\n    if e[\"kind\"] == \"zeta\" {}\n    ev[\"kind\"] = json!(name);\n    self.business_event(&ws, hint, None, x);\n    json!({\"kind\": kind});\n}\n#[cfg(test)]\nmod tests {\n    fn t() { json!({\"kind\": \"delta_test_only\"}); }\n}\n";
    let scan = emitted_kinds(&[("x.rs".to_string(), text.to_string())]);
    assert_eq!(scan.kinds.into_iter().collect::<Vec<_>>(), ["alpha", "business:gamma", "delta2", "eps", "v1:beta"]);
    let dynamic: Vec<&str> = scan.dynamic.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(dynamic, ["ev[\"kind\"] = json!(name);", "self.business_event(&ws, hint, None, x);"]);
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

/// (file, enclosing fn or "", whether that fn has a `redact(` call up to and on the line) of
/// each line naming `audit_append` outside its definition in queue.rs: calls, `use` lines
/// (aliases, re-exports) and fn pointers all count.
fn audit_callers(files: &[(String, String)]) -> Vec<(String, String, bool)> {
    let mut out = vec![];
    for (rel, text) in files {
        let lines = code_lines(text);
        for (i, (_, l)) in lines.iter().enumerate() {
            if !l.contains("audit_append") || (rel == "queue.rs" && l.trim().starts_with("pub fn audit_append(")) {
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

/// Review k4a MED 1: a pasted second copy of a listed line is a new site, and a listed line
/// found fewer times than listed is stale.
#[test]
fn send_site_scan_counts_copies_of_a_listed_line() {
    let listed = [("web.rs", "Event::default().event(name).data(data)", "")];
    let one = "fn a() {\n    Event::default().event(name).data(data)\n}\n";
    let two = format!("{one}fn b() {{\n    Event::default().event(name).data(data)\n}}\n");
    let (new, stale) = unlisted_and_stale(&send_sites(&[("web.rs".to_string(), one.to_string())]), &listed);
    assert!(new.is_empty() && stale.is_empty());
    let (new, _) = unlisted_and_stale(&send_sites(&[("web.rs".to_string(), two)]), &listed);
    assert_eq!(new, ["web.rs: Event::default().event(name).data(data)"], "the 2nd copy is unreviewed");
    let (_, stale) = unlisted_and_stale(&send_sites(&[("web.rs".to_string(), one.to_string())]), &[listed[0], listed[0]]);
    assert_eq!(stale.len(), 1, "listed twice, found once");
}

/// Review k4a LOW: in a file that uses WebSockets, every send is a site, however the frame is
/// built (`raw.into()`, `Message::from`, `feed`, `send_all`).
#[test]
fn send_site_scan_sees_ws_sends_without_message_text() {
    let text = "use axum::extract::ws::{Message, WebSocket};\nasync fn p(mut socket: WebSocket) {\n    socket.send(raw.into()).await;\n    let m = Message::from(raw);\n    sink.feed(m).await;\n    sink.send_all(&mut s).await;\n}\n";
    let found: Vec<String> = send_sites(&[("w.rs".to_string(), text.to_string())]).into_iter().map(|(_, l)| l).collect();
    assert_eq!(found, ["socket.send(raw.into()).await;", "let m = Message::from(raw);", "sink.feed(m).await;", "sink.send_all(&mut s).await;"]);
    let plain = "fn q(tx: Sender<u8>) {\n    tx.send(1);\n}\n";
    assert!(send_sites(&[("x.rs".to_string(), plain.to_string())]).is_empty(), "a file without WebSockets: a channel send isn't a site");
}

/// Review k4a MED 2: any mention of `audit_append` outside its definition counts, so an alias
/// (`use … as x; x(..)`), a re-export or a fn pointer can't dodge the caller list.
#[test]
fn audit_scan_sees_aliases_and_reexports() {
    let text = "use crate::queue::audit_append as x;\npub use crate::queue::audit_append;\nfn sneaky(line: &str) {\n    let _ = x(ws, \"\", line);\n    let f = crate::queue::audit_append;\n}\n";
    let found = audit_callers(&[("app.rs".to_string(), text.to_string())]);
    let names: Vec<&str> = found.iter().map(|(_, n, _)| n.as_str()).collect();
    assert_eq!(names, ["", "", "sneaky"], "{found:?}");
    let def = "pub fn audit_append(workspace: &str, tip: &str, line: &str) -> String {\n}\n";
    assert!(audit_callers(&[("queue.rs".to_string(), def.to_string())]).is_empty(), "the definition itself");
    assert_eq!(audit_callers(&[("app.rs".to_string(), def.to_string())]).len(), 1, "a second definition elsewhere is a mention");
}

// ---- text_writers_go_through_scrub ----

/// (file, trimmed line) of each non-test line that writes a file or a formatted stream.
fn text_writers(files: &[(String, String)]) -> Vec<(String, String)> {
    const WRITES: [&str; 6] = ["append(true)", "File::create(", "fs::write(", "writeln!(", "write!(", ".write_all("];
    files.iter().flat_map(|(rel, text)| code_lines(text).into_iter().filter(|(_, l)| WRITES.iter().any(|w| l.contains(w))).map(move |(_, l)| (rel.clone(), l.trim().to_string()))).collect()
}


/// Every non-test file or stream write (plan §2.3): (file, exact trimmed line, why it can't
/// write a raw text log). Text logs go through `scrub::append_text`, which redacts.
const WRITERS: &[(&str, &str, &str)] = &[
    ("reviews.rs", "let done = f.write_all(bytes).and_then(|_| f.sync_all());", "a review packet's people copy (CONTEXT.md, verdict.md), replaced atomically, not a log"),
    ("reviews.rs", "let (mut f, made) = match std::fs::OpenOptions::new().read(true).append(true).open(&path) {", "a project's review log (docs/review-log-*.md, a committed doc), checked on its handle; not an app log"),
    ("reviews.rs", r#"(std::fs::OpenOptions::new().read(true).append(true).create_new(true).access_mode(GENERIC_READ | APPEND_ONLY | DELETE).open(&path).map_err(|e| format!("can't open {rel}: {e}"))?, true)"#, "a project's review log (docs/review-log-*.md, a committed doc), checked on its handle; not an app log"),
    ("reviews.rs", r#"f.write_all(format!("{lead}{line}").as_bytes()).and_then(|_| f.sync_all()).map_err(|e| format!("can't append to {rel}: {e}"))"#, "a project's review log line (docs/review-log-*.md, a committed doc), not an app log"),
    ("api/v1_media.rs", "std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?.write_all(&bytes)", "media: an uploaded file's raw bytes, not a log"),
    ("api/vectors.rs", "Some(c) if std::fs::read(p).ok().as_deref() != Some(c.as_bytes()) => std::fs::write(p, c).unwrap(),", "test-vector fixtures written by a test helper (docs/), not app output"),
    ("api/vectors.rs", r#"std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/api-vectors.json"), text).unwrap();"#, "test-vector fixtures written by a test helper (docs/), not app output"),
    ("app/pipeline_takes.rs", "std::fs::write(&file, &bytes).ok()?;", "a pipeline take's output file (media/content), not a log"),
    ("app/pipeline_takes.rs", "std::fs::write(tmp.join(META), serde_json::to_vec(&t).ok()?).ok()", "a pipeline take's JSON metadata file (state), not a log"),
    ("app.rs", "let _ = std::fs::write(self.resumes_file(), serde_json::to_string(&m).unwrap_or_default());", "JSON state: the turns to resume after an update"),
    ("app.rs", "let _ = std::fs::write(&backup, &copy);", "JSON state: a dated backup of the notes the user already holds"),
    ("app.rs", "let _ = std::fs::write(&before, &copy);", "JSON state: the notes backup before the lesson sort"),
    ("app.rs", "std::fs::write(&path, bytes).map_err(|e| e.to_string())?;", "media: a file the user dropped on a task card"),
    ("brain.rs", r#"WriteError::Secret(w) => write!(f, "refused: this looks like a secret ({w}); notes never hold secrets"),"#, "Display impl of WriteError: formats into a String, not a file"),
    ("brain.rs", r#"WriteError::Path(e) => write!(f, "bad note path: {e}"),"#, "Display impl of WriteError: formats into a String, not a file"),
    ("brain.rs", r#"WriteError::BrokenLink(l) => write!(f, "[[{l}]] doesn't match any note; write that note first or remove the link"),"#, "Display impl of WriteError: formats into a String, not a file"),
    ("brain.rs", r#"WriteError::TooLong(n) => write!(f, "note body is {n} chars; the limit is {NOTE_MAX_CHARS}. Split it into smaller notes"),"#, "Display impl of WriteError: formats into a String, not a file"),
    ("brain.rs", r#"WriteError::Io(e) => write!(f, "can't write the note: {e}"),"#, "Display impl of WriteError: formats into a String, not a file"),
    ("brain.rs", r#"WriteError::BadField(e) => write!(f, "bad note field: {e}"),"#, "Display impl of WriteError: formats into a String, not a file"),
    ("durable.rs", "let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp).and_then(|mut f| f.write_all(bytes).and_then(|_| sync_all(&f)));", "durable::synced_temp, the atomic writer for JSON/state files (callers pass whole files)"),
    ("events.rs", r#"if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.media_dir.join("index.jsonl")) {"#, "the transcript media index (JSON ids and keys, plan §2.3)"),
    ("events.rs", r#"let _ = writeln!(f, "{}", json!({"p": id, "k": key}));"#, "the transcript media index (JSON ids and keys, plan §2.3)"),
    ("events.rs", "if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.path(key)) {", "the transcript JSONL (events redacted at emit, plan §2.3)"),
    ("events.rs", r#"let _ = writeln!(f, "{line}");"#, "the transcript JSONL (events redacted at emit, plan §2.3)"),
    ("events.rs", "std::fs::write(&path, bytes).ok()?;", "media: a saved image or file, raw bytes"),
    ("imagegen.rs", r#"stdin.write_all(text.as_bytes()).await.map_err(|e| format!("could not send the prompt to {who}: {e}"))?;"#, "the prompt piped to the image tool's stdin, not a file"),
    ("imagegen_agy.rs", r#"std::fs::write(&settings, &text).map_err(|e| format!("could not write agy's settings file: {e}"))?;"#, "agy's settings file (JSON config the app owns)"),
    ("inbox.rs", "std::fs::write(&p, body).map_err(|e| e.to_string())?;", "inbox note: captured content the user asked to save, not a log"),
    ("inbox.rs", "std::fs::write(&file, bytes).map_err(|e| e.to_string())?;", "media: a captured file's raw bytes"),
    ("inbox.rs", "std::fs::write(&note, body).map_err(|e| e.to_string())?;", "inbox note: captured content the user asked to save, not a log"),
    ("local_ai.rs", "f.write_all(text.as_bytes())?;", "a local thread's app-owned settings file (JSON config)"),
    ("local_ai.rs", "match std::fs::write(p, bytes) {", "restoring a worktree file's saved bytes"),
    ("local_ai.rs", "c.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;", "an HTTP probe request on a loopback socket, not a file"),
    ("local_eval.rs", "std::fs::write(p, text)?;", "the eval fixture's source files (worktree files)"),
    ("local_eval.rs", "let _ = std::fs::write(&file, task_file(task, p));", "the eval task's plan file in its worktree"),
    ("local_eval.rs", "std::fs::write(&tmp, serde_json::to_vec_pretty(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;", "JSON state: stored eval reports"),
    ("local_gpu.rs", r#"std::fs::write(&tmp, &text).map_err(|e| format!("pc-gpu lock: {e}"))?;"#, "JSON state: the GPU lock file"),
    ("local_setup.rs", "let _ = pipe.write_all(&bytes);", "a child process's stdin pipe, not a file"),
    ("local_setup.rs", r#"std::fs::write(&tmp, t).map_err(|e| format!("write server.toml: {e}"))?;"#, "the local server's TOML config"),
    ("local_setup.rs", "s.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;", "an HTTP request on a loopback socket, not a file"),
    ("local_supervisor.rs", r#"let log = std::fs::File::create(log_dir.join("server.log")).map_err(|e| format!("server.log: {e}"))?;"#, "out of scope: the local server child writes its own log (plan §1 row 18, §9)"),
    ("main.rs", "let _ = std::fs::write(pane_geometry_file(app), t);", "JSON state: window pane geometry"),
    ("main.rs", "if s.write_all(req.as_bytes()).is_err() {", "the single-instance wake request on loopback, not a file"),
    ("migrate.rs", r#"let _ = std::fs::write(&marker, b"");"#, "an empty marker file"),
    ("policy/hook.rs", r#"let _ = writeln!(err, "Blocked in a shared workspace: {why}");"#, "the hook's stderr answer to the CLI, not a file"),
    ("policy/hook.rs", r#"if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {"#, "the hook's stdout answer to the CLI, not a file"),
    ("preview/appetize.rs", "let mut out = std::fs::File::create(&staged.file).map_err(fail)?;", "a staged app build copied for upload (binary), not a log"),
    ("preview/github.rs", r#"f.set_len(0).and_then(|()| f.write_all(TEMPLATE.as_bytes())).map_err(|e| format!("{}: {e}", path.display()))?;"#, "a GitHub workflow file written into the workspace (fixed template)"),
    ("preview/mod.rs", r#"Health::Ready => write!(f, "Ready"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"Health::NeedsSetup(m) => write!(f, "Needs setup: {m}"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"Health::Offline => write!(f, "Offline: can't reach Appetize"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"Health::AuthFailed => write!(f, "Token rejected by Appetize; paste a new one"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"Health::QuotaExhausted(m) => write!(f, "Your Appetize minutes look used up. Check your plan. ({m})"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"Health::Unavailable(m) => write!(f, "Unavailable: {m}"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::NeedsSetup => write!(f, "No Appetize API token yet: add it under Cloud device tokens"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Offline => write!(f, "Offline: can't reach Appetize"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Auth => write!(f, "Token rejected by Appetize; the user must paste a new one"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Quota(m) => write!(f, "Appetize minutes or quota look used up (don't retry): {m}"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::NotFound(m) => write!(f, "Appetize doesn't know that app: {m}"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Provider { status, msg } => write!(f, "Appetize error {status}: {msg}"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Refused(m) => write!(f, "{m}"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Busy => write!(f, "Another cloud preview action is still running"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Timeout => write!(f, "Appetize didn't answer in time"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("preview/mod.rs", r#"PreviewError::Unsupported(m) => write!(f, "Unsupported: {m}"),"#, "Display impl of a preview status/error: formats into a String, not a file"),
    ("queue.rs", "if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {", "queue::audit_append: the hash-chained audit log; its 3 callers redact (audit_append_callers)"),
    ("queue.rs", r#"let _ = writeln!(f, "{body}  #{h}");"#, "queue::audit_append: the hash-chained audit log; its 3 callers redact (audit_append_callers)"),
    ("remote/iroh_carrier.rs", "s.write_all(&frame).await.map_err(|e| e.to_string())", "a remote-carrier frame on a network stream, not a file"),
    ("runner.rs", r#"std::fs::write(&p, text).map_err(|e| format!("could not write the {what} file: {e}"))?;"#, "a turn's temp prompt/settings file handed to the CLI"),
    ("runner.rs", "s.write_all(req.as_bytes()).await?;", "an HTTP request on a loopback socket, not a file"),
    ("runner.rs", "if stdin.write_all(line.as_bytes()).await.is_err() {", "a line piped to the CLI's stdin, not a file"),
    ("scrub.rs", "std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(clean.as_bytes())", "scrub::append_text itself: writes the redacted text"),
    ("tasks.rs", r#"let made = std::fs::OpenOptions::new().write(true).create_new(true).open(&ignore).and_then(|mut f| f.write_all(b"*\n"));"#, "the fixed .gitignore of the tasks folder"),
    ("web.rs", "std::fs::write(&path, data).map_err(|e| ApiError(e.to_string()))?;", "media: a pasted or dropped attachment's bytes"),
];

#[test]
fn text_writers_go_through_scrub() {
    let (new, stale) = unlisted_and_stale(&text_writers(&sources()), WRITERS);
    assert!(new.is_empty(), "new file writes: a text log must call scrub::append_text; anything else, list the exact line in WRITERS with why: {new:#?}");
    assert!(stale.is_empty(), "WRITERS entries no longer in the source: {stale:#?}");
    for (f, l, why) in WRITERS {
        assert!(why.len() > 10, "{f} {l}: say why");
    }
}

/// M8: a raw append-mode log with `writeln!` planted in tasks.rs is two new writes; each
/// pattern is seen, a chain split over lines is joined, and test code is skipped.
#[test]
fn writer_scan_sees_a_raw_log() {
    let text = "fn log(p: &Path, line: &str) {\n    let mut f = std::fs::OpenOptions::new()\n        .create(true)\n        .append(true)\n        .open(p).unwrap();\n    writeln!(f, \"{line}\").unwrap();\n}\nfn b() {\n    let f = File::create(p)?;\n    std::fs::write(p, t)?;\n    write!(f, \"{t}\")?;\n    f.write_all(t.as_bytes())?;\n    fs::write(p, t)?;\n}\n#[cfg(test)]\nmod tests {\n    fn t() { std::fs::write(p, t).unwrap(); }\n}\n";
    let found: Vec<String> = text_writers(&[("tasks.rs".to_string(), text.to_string())]).into_iter().map(|(_, l)| l).collect();
    assert_eq!(found, ["let mut f = std::fs::OpenOptions::new().create(true).append(true).open(p).unwrap();", "writeln!(f, \"{line}\").unwrap();", "let f = File::create(p)?;", "std::fs::write(p, t)?;", "write!(f, \"{t}\")?;", "f.write_all(t.as_bytes())?;", "fs::write(p, t)?;"]);
    let listed = [("tasks.rs", "std::fs::write(p, t)?;", "a reason long enough")];
    let (new, _) = unlisted_and_stale(&text_writers(&[("tasks.rs".to_string(), text.to_string())]), &listed);
    assert_eq!(new.len(), 6, "listing one write covers only that line: {new:?}");
}

// ---- shape_before_redact ----

/// The (trimmed) argument text of each `name(` call in `l`, up to its matching `)` (or the
/// line's end). `name` must start a word: `redact(` doesn't match `unredact(`.
fn call_args<'a>(l: &'a str, name: &str) -> Vec<&'a str> {
    let mut out = vec![];
    for (at, _) in l.match_indices(name) {
        if l[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
        }
        let open = at + name.len();
        let mut depth = 1;
        let mut end = l.len();
        for (i, c) in l[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = open + i;
                        break;
                    }
                }
                _ => {}
            }
        }
        out.push(l[open..end].trim());
    }
    out
}

/// (file, trimmed line) of each redact or clip call whose argument is already shaped (lines
/// split, whitespace flattened, newlines replaced): a secret holding those no longer matches.
fn shaped_before_redact(files: &[(String, String)]) -> Vec<(String, String)> {
    const CALLS: [&str; 5] = ["redact(", "redact_line(", "redact_clip(", "clip_chars(", "clip("];
    const SHAPES: [&str; 5] = [".lines()", "split_whitespace", "one_line(", "replace('\\n'", "replace(['\\n'"];
    let shaped = |l: &str| CALLS.iter().flat_map(|c| call_args(l, c)).any(|a| SHAPES.iter().any(|s| a.contains(s)));
    files.iter().flat_map(|(rel, text)| code_lines(text).into_iter().filter(|(_, l)| shaped(l)).map(move |(_, l)| (rel.clone(), l.trim().to_string()))).collect()
}

/// Plan §2.3: redact first, then shape. 0 hits expected.
#[test]
fn shape_before_redact() {
    let hits = shaped_before_redact(&sources());
    assert!(hits.is_empty(), "text shaped before it is redacted (redact first, then shape): {hits:#?}");
}

/// M9: each shaping idiom inside a redact/clip call is seen, a split chain too; shaping the
/// redacted result is fine.
#[test]
fn shape_scan_sees_each_idiom() {
    for l in [
        "let t = crate::vault::redact(&one_line(&s));",
        "let t = redact(&s.split_whitespace().collect::<Vec<_>>().join(\" \"));",
        "let t = vault::redact_line(&s.replace('\\n', \" \"));",
        "let t = redact_clip(&s.replace(['\\n', '\\r'], \" \"), shape, cut);",
        "let t = clip_chars(&s.lines().next().unwrap_or(\"\"), 40);",
        "let t = secrets.clip(&one_line(&s), shape, cut);",
    ] {
        assert_eq!(shaped_before_redact(&[("a.rs".to_string(), format!("fn a() {{\n    {l}\n}}\n"))]).len(), 1, "{l}");
    }
    for l in [
        "let t = one_line(&crate::vault::redact(&s));",
        "let t = redact(&s).replace('\\n', \" \");",
        "let n = unredact(&one_line(&s));",
        "let t: Vec<String> = s.lines().map(|l| redact(l)).collect();",
    ] {
        assert!(shaped_before_redact(&[("a.rs".to_string(), format!("fn a() {{\n    {l}\n}}\n"))]).is_empty(), "{l}");
    }
    let split = "fn a() {\n    let t = redact(&s\n        .lines()\n        .next()\n        .unwrap_or(\"\"));\n}\n";
    assert_eq!(shaped_before_redact(&[("a.rs".to_string(), split.to_string())]).len(), 1, "a split chain is joined");
}

/// Review k4a LOW (guard_tests.rs:74): a generic sink helper names no `WebSocket`, only the
/// frame type; its sends are still sites, by full path or by import.
#[test]
fn send_site_scan_sees_a_generic_ws_sink_helper() {
    let full = "async fn push<S: SinkExt<axum::extract::ws::Message> + Unpin>(s: &mut S, raw: String) {\n    let _ = s.send(raw.into()).await;\n}\n";
    let found: Vec<String> = send_sites(&[("app.rs".to_string(), full.to_string())]).into_iter().map(|(_, l)| l).collect();
    assert_eq!(found, ["let _ = s.send(raw.into()).await;"]);
    for import in ["use axum::extract::ws::Message;", "use axum::extract::{ws::Message, State};", "use axum::extract::ws::{Message as Frame};"] {
        let text = format!("{import}\nasync fn push<S: SinkExt<Frame> + Unpin>(s: &mut S, raw: String) {{\n    let _ = s.feed(raw.into()).await;\n}}\n");
        let found: Vec<String> = send_sites(&[("app.rs".to_string(), text)]).into_iter().map(|(_, l)| l).collect();
        assert_eq!(found, ["let _ = s.feed(raw.into()).await;"], "{import}");
    }
}
