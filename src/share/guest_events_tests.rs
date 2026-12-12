//! The guest event allowlist (A4, H2, I6, I10). `every_event_kind_classified` (the source
//! scan) is in `scrub/guard_tests.rs`, beside K's other source scans; the Needs announce
//! test on a real App is in `app/needs_app/tests.rs`.

use super::*;
use serde_json::json;

/// `client_enrolled` (and `client_revoked`) name the host's devices: never a guest's, even
/// stamped with the guest's workspace (mutation: list it in `GUEST_EVENTS`).
#[test]
fn client_enrolled_never_reaches_guest() {
    for ev in [
        json!({"kind": "v1", "event": "client_enrolled", "name": "host phone", "fp": "ab:cd"}),
        json!({"kind": "v1", "event": "client_enrolled", "name": "host phone", "fp": "ab:cd", "thread": "t1"}),
        json!({"kind": "v1", "event": "client_revoked", "client": "c1", "thread": "t1"}),
    ] {
        assert_eq!(filter(&ev), None, "{ev}");
    }
    assert!(GUEST_EVENTS.iter().all(|r| !r.key.contains("client_")));
}

/// A listed kind keeps exactly its listed fields: never the host's attachments (paths), the
/// signing client (`via`), the hub's `epoch_seed`, a `ws` key or anything new (mutation:
/// pass the whole event).
#[test]
fn guest_event_fields_allowlisted() {
    for rule in GUEST_EVENTS {
        let (kind, event) = rule.key.split_once(':').unwrap_or((rule.key, ""));
        let mut ev = json!({"kind": kind, "attachments": [r"C:\host\a.png"], "via": "c-host", "epoch_seed": "1", "ws": "orchestrator-0001", "extra": "x", "cost_usd": 1});
        for f in rule.fields {
            if !matches!(*f, "kind" | "event") {
                ev[*f] = json!(format!("v-{f}"));
            }
        }
        if !event.is_empty() {
            ev["event"] = json!(event);
        }
        if rule.needs_audience {
            ev["audience"] = json!("workspace");
        }
        let out = filter(&ev).unwrap_or_else(|| panic!("{} dropped", rule.key));
        let mut keys: Vec<&str> = out.as_object().unwrap().keys().map(String::as_str).collect();
        let mut want: Vec<&str> = rule.fields.to_vec();
        if event.is_empty() {
            want.retain(|f| *f != "event");
        }
        keys.sort();
        want.sort();
        assert_eq!(keys, want, "{}", rule.key);
    }
    // A real user message: its attachment paths and client stay home; an orchestrator's
    // key (a hash of the host's folder) becomes the alias.
    let user = json!({"kind": "user", "text": "hi", "sender": "you", "attachments": [r"C:\Users\host\a.png"], "via": "c-1", "origin": "you",
        "turn_id": "t-1", "ts": 1.0, "thread": "orchestrator-0a1b2c3d", "epoch_seed": "00ff"});
    assert_eq!(filter(&user).unwrap(), json!({"kind": "user", "text": "hi", "origin": "host", "turn_id": "t-1", "ts": 1.0, "thread": "orchestrator"}));
}

/// A Needs announce passes only with `audience == "workspace"` (I10): host, missing,
/// anything else = dropped (mutation: drop the audience check).
#[test]
fn needs_event_needs_workspace_audience() {
    let ev = |aud: Option<&str>| {
        let mut e = json!({"kind": "business", "event": "needs_you", "ws": "orchestrator-0001", "text": "t", "ref": "n1", "priority": "today", "push": "needs_you"});
        if let Some(a) = aud {
            e["audience"] = json!(a);
        }
        e
    };
    for aud in [None, Some("host"), Some("Workspace"), Some("")] {
        assert_eq!(filter(&ev(aud)), None, "{aud:?}");
    }
    let out = filter(&ev(Some("workspace"))).unwrap();
    assert_eq!(out, json!({"kind": "business", "event": "needs_you", "text": "t", "ref": "n1", "priority": "today", "audience": "workspace"}));
}

/// review-sw2-a4 LOW-1: `origin` is mapped to the guest vocabulary (host / agent / guest /
/// system), so the host's device ids (`client:<id>`) and other workspaces' names
/// (`xws:<name>`) never reach a guest; anything unknown is `system` (fail closed).
/// Mutation: pass `origin` through raw.
#[test]
fn origin_mapped_to_guest_vocabulary() {
    for (raw, want) in [
        ("you", "host"), ("client:c-host-phone-01", "host"), ("agent", "agent"), ("xws:Secret Project", "agent"),
        ("system", "system"), ("guest", "guest"), ("guest:m-01", "guest"), ("weird", "system"), ("", "system"),
    ] {
        for ev in [
            json!({"kind": "user", "text": "hi", "origin": raw, "thread": "t1"}),
            json!({"kind": "v1", "event": "message_created", "thread": "t1", "mid": 3, "origin": raw}),
        ] {
            let out = filter(&ev).unwrap();
            assert_eq!(out["origin"], want, "{raw} in {ev}");
            let s = out.to_string();
            assert!(!s.contains("c-host-phone") && !s.contains("Secret Project") && !s.contains("m-01"), "{s}");
        }
    }
    // A non-string origin is unknown too.
    assert_eq!(filter(&json!({"kind": "user", "origin": 7})).unwrap()["origin"], "system");
}
