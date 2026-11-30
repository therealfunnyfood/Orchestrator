//! No v1 body carries a filesystem path (the orchestrator's decision, 2026-11-29, as
//! relayed): `ws` is always the workspace id, and nothing else serves where a file or a
//! workspace lives on the PC. Every GET route, filled with a queue item with an attachment,
//! a manual task, a Needs you entry, a thread, media and an attached file, is scanned for a
//! drive path (`X:\`, `X:/`), a UNC or `\\?\` path, or a leading `/`. Live server over
//! real TCP; nothing starts a turn or shows on screen.

use super::routes::ROUTES;
use super::v1_intent_tests::{j, setup};
use serde_json::{json, Value};

/// Does `s` look like a filesystem path?
pub(super) fn is_path(s: &str) -> bool {
    let b = s.as_bytes();
    let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
    drive || s.starts_with("\\\\") || s.starts_with('/') || s.contains(":\\")
}

/// Every string in `v` (keys' values at any depth) that looks like a path, with its key.
/// The one exception: a queue item's `attachments` (in an object with a `payload_hash`,
/// as plain strings or `{path}` objects), which its signed hash covers.
pub(super) fn paths(v: &Value, key: &str, out: &mut Vec<(String, String)>) {
    match v {
        Value::String(s) if is_path(s) => out.push((key.to_string(), s.clone())),
        Value::Object(m) => {
            let hashed = m.contains_key("payload_hash");
            for (k, x) in m {
                match (hashed && k == "attachments", x) {
                    // The exception, and nothing else under it: each attachment's path,
                    // as a string or as an `{path, …}` object's `path`.
                    (true, Value::Array(a)) => {
                        for e in a {
                            match e {
                                Value::String(_) => {}
                                Value::Object(o) => o.iter().filter(|(k, _)| k.as_str() != "path").for_each(|(k, x)| paths(x, k, out)),
                                other => paths(other, k, out),
                            }
                        }
                    }
                    _ => paths(x, k, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|x| paths(x, key, out)),
        _ => {}
    }
}

#[tokio::test]
async fn no_v1_body_carries_a_filesystem_path() {
    let (t, c) = setup("b2-paths").await;
    let ws = t.a.1.clone();
    let key = crate::app::orch_key(&t.a.0);
    let files = std::env::temp_dir().join(format!("orch-paths-{}", std::process::id()));
    std::fs::create_dir_all(&files).unwrap();
    let pic = files.join("chart.png");
    image::RgbImage::from_pixel(4, 4, image::Rgb([1, 2, 3])).save(&pic).unwrap();
    let pic_s = pic.to_string_lossy().to_string();
    // A queue item with an attachment, and a manual task (it has a drop folder).
    let out = t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": "s", "payload": "p", "risk": "low", "tldr": "s", "recommend": "approve", "why": "w"}), vec![pic_s.clone()]).unwrap();
    let item = out.split_whitespace().nth(1).unwrap().to_string();
    let out = t.app.queue_add(&key, &json!({"type": "post_pin", "line": "C", "summary": "by hand", "payload": "p", "risk": "low", "tldr": "s", "recommend": "approve", "why": "w"}), vec![]).unwrap();
    let manual = out.split_whitespace().nth(1).unwrap().to_string();
    t.app.store.lock().unwrap().queue.iter_mut().find(|i| i.id == manual).unwrap().who_executes = "user".into();
    t.app.need_add(crate::needs::Need { workspace: t.a.0.clone(), kind: "question".into(), title: "A need".into(), tldr: "t".into(), why: "w".into(),
        priority: "today".into(), source: key.clone(), status: "open".into(), ..Default::default() });
    // A thread, media an agent showed, and a user message with an attached file.
    t.app.create_thread(&t.a.0, "helper", None, None, None, None).unwrap();
    t.app.hub.emit(&key, json!({"kind": "media", "path": pic_s, "ext": "png", "size": 1, "caption": "c"}));
    t.app.hub.emit(&key, json!({"kind": "user", "sender": "you", "text": "see", "attachments": [pic_s]}));
    let fill = |p: &str| p.replace("{ws}", &ws).replace("{t}", "orchestrator").replace("{mid}", "1").replace("{item}", &item).replace("{id}", "none");
    let mut found = vec![];
    let mut seen = 0;
    for r in ROUTES.iter().filter(|r| r.method == "GET") {
        if r.path.contains("/attachments/") || r.path.contains("/media/") || r.path == "/events" {
            continue;
        }
        let q = match r.path {
            "/search" => "?q=see",
            "/workspaces/{ws}/threads/{t}/messages" => "?after=0",
            _ => "",
        };
        for target in [format!("/api/v1{}{q}", fill(r.path)), format!("/api/v1{}", fill(r.path).replace(&item, &manual))] {
            let (code, _, b) = t.req(&c, "GET", &target, "", "").await;
            if code != 200 {
                continue;
            }
            seen += 1;
            let mut f = vec![];
            paths(&j(&b), "", &mut f);
            found.extend(f.into_iter().map(|(k, v)| format!("{} {k} = {v}", r.path)));
        }
    }
    assert!(seen > 20, "only {seen} GET bodies were read");
    // The twin: a queue item still serves its attachment's path (its payload_hash covers
    // it, and the phone recomputes that hash), as the list, the item and /state do.
    for target in [format!("/api/v1/workspaces/{ws}/queue/{item}"), format!("/api/v1/workspaces/{ws}/queue")] {
        let (_, _, b) = t.req(&c, "GET", &target, "", "").await;
        let v = j(&b);
        let it = if v["id"] == item.as_str() { v } else { v["data"].as_array().unwrap().iter().find(|i| i["id"] == item.as_str()).unwrap().clone() };
        assert_eq!(it["attachments"], json!([pic_s]), "{target}");
    }
    found.sort();
    found.dedup();
    let _ = std::fs::remove_dir_all(&files);
    assert!(found.is_empty(), "filesystem paths in v1 bodies:\n{}", found.join("\n"));
}
