//! `docs/api-vectors.json` (design §1.4, R13): the one vector file shared with the companion app. In
//! 0.7.0 it holds the legacy `legacy-prefix` signing strings and signatures, the
//! fingerprint, `files_hash` and `payload_hash` vectors. Every vector is checked here.
//!
//! To regenerate it after a deliberate change: `ORCH_WRITE_VECTORS=1 cargo test api_vectors`.

use crate::phone::{decide_message, done_message, files_hash, fingerprint, pause_message, sha256_hex, sha256_hex_bytes, unpause_message};
use crate::pipeline_decide as pd;
use crate::queue::{content_hash, QueueItem};
use base64::Engine;
use p256::ecdsa::{signature::Signer, signature::Verifier, Signature, SigningKey, VerifyingKey};
use serde_json::{json, Value};
use std::path::Path;

const FILE: &str = include_str!("../../docs/api-vectors.json");

/// The test key: private scalar 0x01..0x20. Never use it for anything real.
fn test_key() -> SigningKey {
    let d: Vec<u8> = (1..=32u8).collect();
    SigningKey::from_slice(&d).unwrap()
}

fn b64(b: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(b)
}

/// The legacy strings, built from their typed fields.
fn legacy_string(kind: &str, f: &Value) -> String {
    let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
    let ts = f["ts"].as_i64().unwrap();
    match kind {
        "decide" => decide_message(&s("device"), &s("ws"), &s("item_id"), &s("decision"), &s("payload_hash"), &s("reason"), ts, &s("nonce")),
        "pause" => pause_message(&s("device"), &s("ws"), &s("target"), ts, &s("nonce")),
        "unpause" => unpause_message(&s("device"), &s("ws"), &s("target"), ts, &s("nonce")),
        "done" => done_message(&s("device"), &s("ws"), &s("item_id"), &s("files_hash"), ts, &s("nonce")),
        other => panic!("unknown legacy kind {other}"),
    }
}

/// The attachment files the payload_hash vectors use.
fn attachment_files() -> Vec<(&'static str, Option<&'static str>)> {
    vec![
        ("target/hash-vectors/design.png", Some("design bytes")),
        ("target/hash-vectors/proof.pdf", Some("")),
        ("target/hash-vectors/missing.png", None),
    ]
}

fn write_attachment_files() {
    for (p, content) in attachment_files() {
        let p = Path::new(p);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        match content {
            // Only when it differs: queue.rs's vector test reads the same files.
            Some(c) if std::fs::read(p).ok().as_deref() != Some(c.as_bytes()) => std::fs::write(p, c).unwrap(),
            Some(_) => {}
            None => {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}

/// A queue item from a vector's feed-named fields.
fn item_from(v: &Value) -> QueueItem {
    let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
    QueueItem {
        hash_v: v["hash_v"].as_u64().unwrap() as u8,
        kind: s("type"),
        line: s("line"),
        payload: s("payload"),
        who_executes: s("who_executes"),
        summary: s("summary"),
        risk: s("risk"),
        urgent: v["urgent"].as_bool().unwrap_or(false),
        tldr: s("tldr"),
        command: s("command"),
        secrets: v["secrets"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect(),
        // hash_v 4 vectors name their files; they sit beside the older vectors' files.
        attachments: v["attachments"].as_array().unwrap().iter()
            .map(|a| a["path"].as_str().map(str::to_string).unwrap_or_else(|| format!("target/hash-vectors/{}", a["name"].as_str().unwrap()))).collect(),
        ..Default::default()
    }
}

/// The vector file as it should be.
fn generate() -> Value {
    let sk = test_key();
    let key = sk.verifying_key().to_encoded_point(false);
    let ws = "orchestrator-09525dbb";
    let ph = sha256_hex("a payload hash for the vectors");
    let files = vec![("a.png".to_string(), sha256_hex("a")), ("b.pdf".to_string(), sha256_hex(""))];
    let cases = vec![
        ("decide", json!({"device": "iphone-1", "ws": ws, "item_id": "q10", "decision": "approve", "payload_hash": ph, "reason": "", "ts": 1795887000, "nonce": "kX9r2Qv7LmP0aZ3nYt8wEe"})),
        ("decide", json!({"device": "iphone-1", "ws": ws, "item_id": "q11", "decision": "reject", "payload_hash": ph, "reason": "Off-brand: too many emoji ☕", "ts": 1795887001, "nonce": "nonce-reject-0123456789"})),
        ("pause", json!({"device": "iphone-1", "ws": ws, "target": "outbound", "ts": 1795887002, "nonce": "nonce-pause-0123456789a"})),
        ("unpause", json!({"device": "iphone-1", "ws": ws, "target": "workspace", "ts": 1795887003, "nonce": "nonce-unpause-012345678"})),
        ("done", json!({"device": "iphone-1", "ws": ws, "item_id": "q12", "files_hash": files_hash(&files), "ts": 1795887004, "nonce": "nonce-done-0123456789ab"})),
    ];
    let legacy: Vec<Value> = cases.into_iter().map(|(kind, fields)| {
        let string = legacy_string(kind, &fields);
        let sig: Signature = sk.sign(string.as_bytes());
        json!({"kind": kind, "fields": fields, "string": string, "sig": b64(sig.to_der().as_bytes())})
    }).collect();
    write_attachment_files();
    let base = |kind: &str, payload: &str, v: u8| json!({
        "hash_v": v, "type": kind, "line": "A", "payload": payload, "who_executes": "agent", "summary": "Gradient mug listing",
        "risk": "low", "urgent": false, "tldr": "", "command": null, "secrets": [], "attachments": []
    });
    let mut items = vec![base("publish_listing", "", 1)];
    let mut i = base("post_pin", "board: mugs", 1);
    i["command"] = json!("python tools/pin.py post");
    i["secrets"] = json!(["PIN_TOKEN", "PIN_BOARD"]);
    items.push(i);
    let mut i = base("send_message", "Hallo Jürgen 👋 — 谢谢! «ok»", 2);
    i["summary"] = json!("Antwort an Käufer ☕");
    i["risk"] = json!("medium");
    i["urgent"] = json!(true);
    i["line"] = json!("B-ü");
    items.push(i);
    let mut i = base("publish_listing", "title: Gradient mug\nprice: 14.00", 3);
    i["tldr"] = json!("Publish the mug at $14");
    i["attachments"] = json!([{"path": "target/hash-vectors/design.png", "sha256": sha256_hex("design bytes")}]);
    items.push(i);
    let mut i = base("manual_image", "{\"board\":\"mugs\"}", 3);
    i["who_executes"] = json!("user");
    i["tldr"] = json!("Upload 2 pins by hand");
    i["attachments"] = json!([{"path": "target/hash-vectors/proof.pdf", "sha256": sha256_hex("")}, {"path": "target/hash-vectors/missing.png", "sha256": null}]);
    items.push(i);
    let mut i = base("spend", "", 3);
    i["summary"] = json!("");
    i["line"] = json!("");
    items.push(i);
    // 7-9: 4-6 at hash_v 4 (0.7.3), attachments by name and SHA-256, no path.
    for n in 3..6 {
        let mut i = items[n].clone();
        i["hash_v"] = json!(4);
        for a in i["attachments"].as_array_mut().unwrap() {
            let name = crate::queue::attachment_name(a["path"].as_str().unwrap());
            *a = json!({"name": name, "sha256": a["sha256"]});
        }
        items.push(i);
    }
    for i in items.iter_mut() {
        i["payload_hash"] = json!(content_hash(&item_from(i)));
    }
    let mut x963 = vec![4u8];
    x963.extend(1..=64u8);
    json!({
        "v": 1,
        "about": "Test vectors shared by Orchestrator and a phone companion app (docs/api-design.md section 1.4). Signatures are DER ECDSA P-256 over SHA-256 of the UTF-8 string, in standard base64. The private key is a test key: never use it for anything real.",
        "test_key": {"private_scalar_hex": "0102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f20", "public_x963_b64": b64(key.as_bytes()), "fingerprint": fingerprint(key.as_bytes())},
        "fingerprint": [{"key_x963_hex": x963.iter().map(|b| format!("{b:02x}")).collect::<String>(), "fingerprint": fingerprint(&x963)}],
        "legacy": legacy,
        "v1": v1_vectors(&test_key()),
        "intents": intent_vectors(&test_key()),
        "question_hash": question_hash_vectors(),
        "resumes_hash": resumes_hash_vectors(),
        "settings_fields_hash": settings_hash_vectors(),
        "qr_line": qr_line_vectors(),
        "pipeline_view": pipeline_view_vectors(),
        "pipeline_cell": pipeline_cell_vectors(),
        "files_hash": [
            {"files": [], "files_hash": files_hash(&[])},
            {"files": files.iter().map(|(n, h)| json!({"name": n, "sha256": h})).collect::<Vec<_>>(), "files_hash": files_hash(&files)},
        ],
        "payload_hash": {
            "attachment_files": attachment_files().iter().map(|(p, c)| json!({"path": p, "content_utf8": c})).collect::<Vec<_>>(),
            "items": items,
        },
    })
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// The v1 strings (§1.3, §1.5): fields, the exact bytes as hex, and the test key's signature.
fn v1_string(kind: &str, f: &Value) -> Vec<u8> {
    let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
    match kind {
        "req" => super::clients::req_string(&s("install_id"), &s("client"), &s("method"), &s("target"), &sha256_hex(&s("body")), &s("ts"), &s("nonce")),
        "enroll-pop" => super::clients::enroll_pop_string(&s("install_id"), &s("challenge"), &s("dev"), &s("read_key"), f["sign_key"].as_str()),
        other => panic!("unknown v1 kind {other}"),
    }
}

fn v1_vectors(key: &SigningKey) -> Value {
    let rk = b64(key.verifying_key().to_encoded_point(false).as_bytes());
    let fields = [
        ("req", json!({"install_id": "0Q6ZK3WJ4N8RPT2VXB5MCHD7EA", "client": "c_7Q2M9K", "method": "GET", "target": "/api/v1/workspaces/orchestrator-09525dbb/threads/orchestrator/messages?after=41&epoch=3fa9c2d1", "body": "", "ts": "1795887000", "nonce": "kX9r2Qv7LmP0aZ3nYt8wEe"})),
        ("req", json!({"install_id": "0Q6ZK3WJ4N8RPT2VXB5MCHD7EA", "client": "c_7Q2M9K", "method": "PUT", "target": "/api/v1/workspaces/orchestrator-09525dbb/pauses/outbound", "body": "{\"paused\":true}", "ts": "1795887001", "nonce": "Zb3n8Qw2Kp5Lm7Xr9Ty1Uv"})),
        ("enroll-pop", json!({"install_id": "0Q6ZK3WJ4N8RPT2VXB5MCHD7EA", "challenge": "8G330F4H78", "dev": "streamdeck-1", "read_key": rk, "sign_key": null})),
    ];
    json!(fields.iter().map(|(kind, f)| {
        let bytes = v1_string(kind, f);
        let sig: Signature = key.sign(&bytes);
        let mut v = json!({"kind": kind, "fields": f, "string_hex": hex(&bytes), "sig": b64(sig.to_der().as_bytes())});
        if *kind == "req" {
            v["body_sha256"] = json!(sha256_hex(f["body"].as_str().unwrap()));
        }
        v
    }).collect::<Vec<_>>())
}

/// An intent string (§1.6) from a vector's named fields: `ws` (absent for revoke), the
/// kind's fields as the phone shows them (texts raw; the string carries their SHA-256),
/// then `ts` and `nonce`.
fn intent_vector_string(kind: &str, f: &Value) -> Vec<u8> {
    use super::intents::*;
    let s = |k: &str| f[k].as_str().unwrap_or("").to_string();
    let parts = match kind {
        "decide" => decide_parts(&s("item_id"), &s("decision"), &s("revision"), &s("payload_hash"), &s("reason")),
        "batch" => {
            let items: Vec<(String, String, String, String)> = f["items"].as_array().unwrap().iter().map(|i| {
                let g = |k: &str| i[k].as_str().unwrap_or("").to_string();
                (g("item_id"), g("decision"), g("payload_hash"), g("reason"))
            }).collect();
            batch_parts(&items.iter().map(|(a, b, c, d)| (a.as_str(), b.as_str(), c.as_str(), d.as_str())).collect::<Vec<_>>())
        }
        "control" => control_parts(&s("action"), &s("target")),
        "revise" => revise_parts(&s("item_id"), &s("base_hash"), &s("payload")),
        "done" => done_parts(&s("item_id"), &s("files_hash")),
        "inbox" => inbox_parts(&s("name"), s("data_utf8").as_bytes()),
        "need" => {
            let text = entry_text(&s("title"), &s("tldr"), &s("why"));
            let params = need_params(&s("action"), f["until"].as_u64(), f["step"].as_u64(), &s("text"), &s("answers_raw"));
            need_parts(&s("entry_id"), &s("entry_kind"), &sha256_hex(&text), &s("action"), &params)
        }
        "resolve" => resolve_parts(&s("thread"), f["resolved"].as_bool().unwrap(), &s("note")),
        "chat" => {
            let hashes: Vec<String> = f["attachment_sha256"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
            chat_parts(&s("thread"), &s("turn_id"), &s("text"), &hashes, f["queue"].as_bool().unwrap())
        }
        "revoke" => vec![],
        "permission" => permission_parts(&s("prompt_id"), &s("thread"), &s("tool"), &sha256_hex(&s("input")), &s("choice"), &s("reason")),
        "kill_all" => kill_all_parts(&strings(&f["resuming"])),
        "chat_op" => {
            let op = s("op");
            let (thread, reference, subject, text) = match op.as_str() {
                "edit" => (s("thread"), s("mid"), s("thread_epoch"), s("text")),
                "answer" => (String::new(), s("question_id"), question_hash(&typed_questions(&f["questions"]).unwrap()), s("answers_raw")),
                "need_answer" => (String::new(), s("entry_id"), sha256_hex(&entry_text(&s("title"), &s("tldr"), &s("why"))), s("answers_raw")),
                "thread_create" => (String::new(), thread_create_ref(&s("name"), &s("backend"), &s("model"), &s("effort")), String::new(), s("task")),
                "handoff" => (s("thread"), String::new(), String::new(), String::new()),
                other => panic!("unknown chat_op op {other}"),
            };
            chat_op_parts(&op, &thread, &reference, &subject, &text)
        }
        // 0.7.3: the hashes are taken over the typed fields the phone shows.
        "setting" | "spend" | "setreq" => {
            let op = super::settings_v1::find(&s("op")).unwrap();
            let h = |k: &str| super::settings_v1::fields_hash(op, &f[k]).unwrap();
            if kind == "setreq" {
                super::settings_v1::setreq_parts(&s("request_id"), &s("op"), &s("target"), &h("old_fields"), &h("new_fields"), &s("decision"))
            } else {
                super::settings_v1::change_parts(&s("op"), &s("target"), &h("old_fields"), &h("new_fields"))
            }
        }
        // 0.8.0: ids from the path; the note raw (the string carries its SHA-256).
        "pipeline_decide" => pipeline_decide_parts(&s("pid"), &s("item"), &s("stage"), &s("verdict"), &s("etag"), &s("note")),
        "pipeline_pick" => pipeline_pick_parts(&s("pid"), &s("item"), &s("stage"), &s("choice"), &s("etag")),
        other => panic!("unknown intent kind {other}"),
    };
    let ws = f["ws"].as_str();
    intent_string(kind, &s("install_id"), &s("client"), ws, &parts, &s("ts"), &s("nonce"))
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect()
}

/// The `question_hash` vectors (0.7.2b): non-ASCII text, a `\n` inside an option label, an
/// empty and an absent description, an absent header and `multi_select` absent, true and
/// false.
fn question_hash_cases() -> Vec<Value> {
    vec![
        json!([{"header": "Preis", "question": "Welcher Preis für die Tasse ☕?", "multi_select": false, "options": [
            {"label": "14 € (Recommended)", "description": "wie letzte Woche"}, {"label": "12 €", "description": ""}]}]),
        json!([{"question": "Which boards?", "multi_select": true, "options": [
            {"label": "Mugs\nand cups", "description": "the main board"}, {"label": "Gifts"}]},
            {"header": "Ship", "question": "Ship today?", "options": [{"label": "Yes"}, {"label": "No", "description": "tomorrow"}]}]),
    ]
}

fn question_hash_vectors() -> Value {
    json!(question_hash_cases().into_iter().map(|q| {
        let typed = super::intents::typed_questions(&q).unwrap();
        json!({"questions": q, "question_hash": super::intents::question_hash(&typed)})
    }).collect::<Vec<_>>())
}

/// The resuming-set hash of `kill_all`: sorted ids joined by `\n`; the empty set too.
fn resumes_hash_vectors() -> Value {
    let sets = [vec!["orchestrator-5c1e0a77", "orchestrator-09525dbb"], vec!["orchestrator-09525dbb"], vec![]];
    json!(sets.iter().map(|ids| {
        let ids: Vec<String> = ids.iter().map(|x| x.to_string()).collect();
        let mut sorted = ids.clone();
        sorted.sort();
        json!({"resuming": ids, "sorted_joined": sorted.join("\n"), "resumes_hash": super::intents::kill_all_parts(&ids)[0]})
    }).collect::<Vec<_>>())
}

/// 0.7.3 `fields_hash`: one example per op in `SETTINGS_V1`, plus a list (empty, absent,
/// an element holding a separator), free text with `\n`, and every field absent.
fn settings_hash_vectors() -> Value {
    let examples = [
        ("busy", json!({"on": true, "until": 0})),
        ("digests", json!({"times": ["09:00", "17:30"]})),
        ("digests", json!({"times": []})),
        ("digests", json!({})),
        ("notify", json!({"events": ["urgent", "budget"], "phone": "ntfy"})),
        ("notify", json!({"events": ["a\u{0}\u{0}\u{0}\u{1}b"], "phone": ""})),
        ("schedule", json!({"time": "09:00", "days": "Mon,Wed", "message": "Morning run ☕\ncheck the shop", "thread": "", "enabled": true})),
        ("schedule", json!({})),
        ("lesson_scope", json!({"scope": "about_me"})),
        ("thread_model", json!({"backend": "api", "model": "claude-sonnet-5-5", "effort": "high"})),
        ("user.orch_effort", json!({"value": ""})),
        ("user.thread_effort", json!({"value": "medium"})),
        ("user.auto_handoff_at", json!({"value": 60000})),
        ("user.check_updates", json!({"value": false})),
        ("user.theme", json!({"value": "dark"})),
        ("budget", json!({"day": 1250, "week": 5000})),
        ("capacity", json!({"five_hour": 70, "week": 60, "week_stop": 80, "share": 50, "fallback": true, "cap": 300})),
        ("mix", json!({"value": 3})),
        ("line", json!({"name": "Mugs", "status": "testing", "weekly_budget": 2500, "kill_criteria": "no sales\nin 2 weeks", "start": "2026-12-01", "end": ""})),
        ("line", json!({})),
    ];
    json!(examples.iter().map(|(op, f)| {
        let o = super::settings_v1::find(op).unwrap();
        json!({"op": op, "fields": f, "encoded_hex": hex(&super::settings_v1::encode(o, f).unwrap()), "fields_hash": super::settings_v1::fields_hash(o, f).unwrap()})
    }).collect::<Vec<_>>())
}

fn intent_vectors(key: &SigningKey) -> Value {
    let ph = sha256_hex("a payload hash for the vectors");
    let base = |ts: u64, nonce: &str| json!({"install_id": "0Q6ZK3WJ4N8RPT2VXB5MCHD7EA", "client": "c_7Q2M9K", "ws": "orchestrator-09525dbb", "ts": ts.to_string(), "nonce": nonce});
    let with = |mut b: Value, extra: Value| {
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        b
    };
    let files = vec![("a.png".to_string(), sha256_hex("a")), ("b.pdf".to_string(), sha256_hex(""))];
    let mut revoke = base(1795887012, "nonce-revoke-0123456789");
    revoke.as_object_mut().unwrap().remove("ws");
    let cases = vec![
        ("decide", with(base(1795887000, "kX9r2Qv7LmP0aZ3nYt8wEe"), json!({"item_id": "q10", "decision": "approve", "revision": "", "payload_hash": ph, "reason": ""}))),
        ("decide", with(base(1795887001, "nonce-reject-0123456789"), json!({"item_id": "q11", "decision": "reject", "revision": "", "payload_hash": ph, "reason": "Off-brand: too many emoji ☕"}))),
        ("decide", with(base(1795887002, "nonce-revision-01234567"), json!({"item_id": "q10", "decision": "approve", "revision": "r1", "payload_hash": ph, "reason": ""}))),
        ("batch", with(base(1795887003, "nonce-batch-0123456789a"), json!({"items": [
            {"item_id": "q10", "decision": "approve", "payload_hash": ph, "reason": ""},
            {"item_id": "q11", "decision": "reject", "payload_hash": sha256_hex("another"), "reason": "not now"}]}))),
        ("control", with(base(1795887004, "nonce-pause-0123456789a"), json!({"action": "pause", "target": "outbound"}))),
        ("control", with(base(1795887005, "nonce-unpause-012345678"), json!({"action": "unpause", "target": "workspace"}))),
        ("control", with(base(1795887006, "nonce-killon-0123456789"), json!({"ws": "*", "action": "kill_on", "target": "outbound"}))),
        // kill_on for the client's own workspaces (scope "workspaces", the default): ws "".
        ("control", with(base(1795887016, "nonce-killws-0123456789"), json!({"ws": "", "action": "kill_on", "target": "outbound"}))),
        ("revise", with(base(1795887007, "nonce-revise-0123456789"), json!({"item_id": "q10", "base_hash": ph, "payload": "title: Gradient mug\nprice: 12.00"}))),
        ("done", with(base(1795887008, "nonce-done-0123456789ab"), json!({"item_id": "q12", "files_hash": files_hash(&files)}))),
        ("inbox", with(base(1795887009, "nonce-inbox-0123456789a"), json!({"name": "receipt.txt", "data_utf8": "Paid 14.00 ☕"}))),
        ("need", with(base(1795887010, "nonce-need-0123456789ab"), json!({"entry_id": "n7", "entry_kind": "action", "title": "Renew the domain", "tldr": "It lapses Friday", "why": "The shop goes offline", "action": "snooze", "until": 1795900000u64, "text": "", "answers_raw": ""}))),
        ("need", with(base(1795887011, "nonce-answer-0123456789"), json!({"entry_id": "n8", "entry_kind": "question", "title": "Which price?", "tldr": "", "why": "", "action": "answer", "text": "", "answers_raw": "[{\"answer\":\"14\"}]"}))),
        // The other actions with params: step (decimal), stuck (`step\ntext`), done and dismiss (the note).
        ("need", with(base(1795887017, "nonce-step-0123456789ab"), json!({"entry_id": "n9", "entry_kind": "action", "title": "Ship the order", "tldr": "", "why": "", "action": "step", "step": 2u64, "text": "", "answers_raw": ""}))),
        ("need", with(base(1795887018, "nonce-stuck-0123456789a"), json!({"entry_id": "n9", "entry_kind": "action", "title": "Ship the order", "tldr": "", "why": "", "action": "stuck", "step": 3u64, "text": "Printer is out of labels ☕", "answers_raw": ""}))),
        ("need", with(base(1795887019, "nonce-ndone-0123456789a"), json!({"entry_id": "n7", "entry_kind": "action", "title": "Renew the domain", "tldr": "It lapses Friday", "why": "The shop goes offline", "action": "done", "text": "Renewed for 2 years", "answers_raw": ""}))),
        ("need", with(base(1795887020, "nonce-dismiss-012345678"), json!({"entry_id": "n10", "entry_kind": "action", "title": "Reply to the new reviewer", "tldr": "", "why": "", "action": "dismiss", "text": "Already replied by email", "answers_raw": ""}))),
        ("resolve", with(base(1795887013, "nonce-resolve-012345678"), json!({"thread": "mug-listing", "resolved": true, "note": "shipped"}))),
        ("chat", with(base(1795887014, "nonce-chat-0123456789ab"), json!({"thread": "orchestrator", "turn_id": "t-0123456789abcdef", "text": "Go ahead and post it 👍", "attachment_sha256": [sha256_hex("design bytes")], "queue": false}))),
        ("revoke", revoke),
        // 0.7.2b. permission: the input is the preview as shown (pretty JSON, so it has
        // `\n`); an empty reason, and a non-ASCII one.
        ("permission", with(base(1795887021, "nonce-perm-allow-012345"), json!({"prompt_id": "n12", "thread": "mug-listing", "tool": "Bash", "input": "{\n  \"command\": \"python tools/pin.py post\"\n}", "choice": "allow", "reason": ""}))),
        ("permission", with(base(1795887022, "nonce-perm-deny-0123456"), json!({"prompt_id": "n13", "thread": "orchestrator", "tool": "mcp__shop__refund", "input": "{\n  \"amount\": \"14 €\"\n}", "choice": "deny", "reason": "Nicht jetzt: frag zuerst den Käufer ☕"}))),
        // kill_all: no ws field; the set as the phone shows it (any order: it's sorted).
        ("kill_all", { let mut b = base(1795887023, "nonce-killall-012345678"); b.as_object_mut().unwrap().remove("ws"); with(b, json!({"resuming": ["orchestrator-5c1e0a77", "orchestrator-09525dbb"]})) }),
        ("kill_all", { let mut b = base(1795887024, "nonce-killall-empty-0123"); b.as_object_mut().unwrap().remove("ws"); with(b, json!({"resuming": []})) }),
        // chat_op, every op: edit (non-ASCII and `\n` in text), answer (question_hash over
        // the first question vector), need_answer (an empty tldr), thread_create (empty
        // backend/model/effort, and one with them set), handoff (all empty).
        ("chat_op", with(base(1795887025, "nonce-op-edit-012345678"), json!({"op": "edit", "thread": "mug-listing", "mid": "42", "thread_epoch": "3f9c2a71", "text": "Post it at 14 € instead\nand tag it ☕"}))),
        ("chat_op", with(base(1795887026, "nonce-op-answer-0123456"), json!({"op": "answer", "question_id": "n14", "questions": question_hash_cases()[0], "answers_raw": "[{\"selected\":[\"14 € (Recommended)\"]}]"}))),
        ("chat_op", with(base(1795887027, "nonce-op-needans-012345"), json!({"op": "need_answer", "entry_id": "n15", "title": "Which boards?", "tldr": "", "why": "The pin goes out at 9", "answers_raw": "[{\"selected\":[\"Mugs\\nand cups\"]}]"}))),
        ("chat_op", with(base(1795887028, "nonce-op-create-0123456"), json!({"op": "thread_create", "name": "refund-check", "backend": "", "model": "", "effort": "", "task": "Check the refund for order 1042\nand report back"}))),
        ("chat_op", with(base(1795887029, "nonce-op-create2-012345"), json!({"op": "thread_create", "name": "price-test", "backend": "plan", "model": "claude-sonnet-5-5", "effort": "medium", "task": ""}))),
        ("chat_op", with(base(1795887030, "nonce-op-handoff-012345"), json!({"op": "handoff", "thread": "mug-listing"}))),
        // 0.7.3: an app-wide setting (ws "*"), a workspace setting with free text and `\n`,
        // spend ops, and a setreq pair whose targets differ while their fields hash the same.
        ("setting", with(base(1795887040, "nonce-set-busy-01234567"), json!({"ws": "*", "op": "busy", "target": "", "old_fields": {"on": false, "until": 0}, "new_fields": {"on": true, "until": 1795890600}}))),
        ("setting", with(base(1795887041, "nonce-set-sched-0123456"), json!({"op": "schedule", "target": "", "old_fields": {},
            "new_fields": {"time": "09:00", "days": "Mon,Wed", "message": "Morning run ☕\ncheck the shop", "thread": "", "enabled": true}}))),
        ("setting", with(base(1795887042, "nonce-set-digest-012345"), json!({"op": "digests", "target": "", "old_fields": {"times": ["09:00", "13:00", "19:00"]}, "new_fields": {"times": []}}))),
        ("spend", with(base(1795887043, "nonce-spend-budget-0123"), json!({"op": "budget", "target": "", "old_fields": {"day": 0, "week": 0}, "new_fields": {"day": 1250, "week": 5000}}))),
        ("spend", with(base(1795887044, "nonce-spend-line-012345"), json!({"op": "line", "target": "B-mugs", "old_fields": {},
            "new_fields": {"name": "Mugs", "status": "testing", "weekly_budget": 2500, "kill_criteria": "no sales\nin 2 weeks", "start": "2026-12-01", "end": ""}}))),
        ("setreq", with(base(1795887045, "nonce-setreq-a-01234567"), json!({"request_id": "s1795887000000-0a1b", "op": "thread_model", "target": "worker-a",
            "old_fields": {"backend": "plan", "model": "", "effort": "medium"}, "new_fields": {"backend": "plan", "model": "", "effort": "high"}, "decision": "approve"}))),
        ("setreq", with(base(1795887046, "nonce-setreq-b-01234567"), json!({"request_id": "s1795887000000-0a1b", "op": "thread_model", "target": "worker-b",
            "old_fields": {"backend": "plan", "model": "", "effort": "medium"}, "new_fields": {"backend": "plan", "model": "", "effort": "high"}, "decision": "approve"}))),
        ("setreq", with(base(1795887047, "nonce-setreq-rej-012345"), json!({"request_id": "s1795887000001-77ff", "op": "budget", "target": "",
            "old_fields": {"day": 2000, "week": 0}, "new_fields": {"day": 3000, "week": 0}, "decision": "reject"}))),
        // 0.8.0: Approve (no note: ""), Redo (non-ASCII and `\n` in the note), Pick; each
        // etag is a `pipeline_cell` vector's.
        ("pipeline_decide", with(base(1795887050, "nonce-pipe-approve-0123"), json!({"pid": "launch", "item": "mug-1", "stage": "art", "verdict": "approve", "etag": pipeline_cell_etag(0), "note": ""}))),
        ("pipeline_decide", with(base(1795887051, "nonce-pipe-redo-0123456"), json!({"pid": "launch", "item": "mug-1", "stage": "art", "verdict": "redo", "etag": pipeline_cell_etag(0), "note": "Warmer, please ☕\nand a bigger mug"}))),
        ("pipeline_pick", with(base(1795887052, "nonce-pipe-pick-0123456"), json!({"pid": "launch", "item": "mug-1", "stage": "cover", "choice": "c1", "etag": pipeline_cell_etag(4)}))),
    ];
    json!(cases.iter().map(|(kind, f)| {
        let bytes = intent_vector_string(kind, f);
        let sig: Signature = key.sign(&bytes);
        json!({"kind": kind, "fields": f, "string_hex": hex(&bytes), "sig": b64(sig.to_der().as_bytes())})
    }).collect::<Vec<_>>())
}

// ---- 0.8.0 pipeline cells: `view_fp` and `etag` (docs/pipeline-wave5-plan.md) ----

fn vfile(slot: &str, name: &str, content: Option<&str>, code: &'static str) -> pd::ViewFile {
    pd::ViewFile { slot: slot.into(), name: name.into(), sha256: content.map(sha256_hex).unwrap_or_default(), code }
}

/// A user cell with a file that can't be shown; choices (one without a file, one too big,
/// a non-ASCII label); a failed check with evidence; an agent-text check with no evidence
/// and an unreadable output; a check with no result and no files; an empty user cell.
fn pipeline_view_cases() -> Vec<pd::ViewCell> {
    use pd::{ViewCell, ViewCheck, ViewChoice};
    vec![
        ViewCell { files: vec![vfile("o0", "cover.png", Some("cover bytes"), "ok"), vfile("o1", "notes.txt", None, "unavailable")], choices: vec![], check: None },
        ViewCell {
            files: vec![vfile("o0", "brief.md", Some("# Brief"), "ok")],
            choices: vec![
                ViewChoice { id: "c1".into(), label: "Warm ☕".into(), file: Some(vfile("cc1", "warm.png", Some("warm"), "ok")) },
                ViewChoice { id: "c2".into(), label: "Cold".into(), file: None },
                ViewChoice { id: "c3".into(), label: "Big".into(), file: Some(vfile("cc3", "big.mov", None, "too_big")) },
            ],
            check: None,
        },
        ViewCell { files: vec![vfile("o0", "render.png", Some("render"), "ok")], choices: vec![], check: Some(ViewCheck { result_word: "fail", evidence: Some(vfile("e", "report.txt", Some("2 of 3 failed"), "ok")) }) },
        ViewCell { files: vec![vfile("o0", "x.png", None, "unreadable")], choices: vec![], check: Some(ViewCheck { result_word: "other", evidence: None }) },
        ViewCell { files: vec![], choices: vec![], check: Some(ViewCheck { result_word: "none", evidence: None }) },
        ViewCell { files: vec![], choices: vec![], check: None },
    ]
}

/// The `view_fp` bytes from the JSON the phone gets, built here independently of
/// `pipeline_decide` (the reference phone's side).
fn view_bytes(v: &Value) -> Vec<u8> {
    use super::clients::lp;
    let mut b = b"orch/v1 pipeline-view\0".to_vec();
    let file = |b: &mut Vec<u8>, f: &Value| {
        for k in ["slot", "name", "sha256", "code"] {
            lp(b, f[k].as_str().unwrap_or("").as_bytes());
        }
    };
    let files = v["files"].as_array().unwrap();
    lp(&mut b, files.len().to_string().as_bytes());
    for f in files {
        file(&mut b, f);
    }
    let choices = v["choices"].as_array().unwrap();
    lp(&mut b, choices.len().to_string().as_bytes());
    for c in choices {
        lp(&mut b, c["id"].as_str().unwrap().as_bytes());
        lp(&mut b, c["label"].as_str().unwrap().as_bytes());
        file(&mut b, &c["file"]);
    }
    lp(&mut b, v["check"]["result_word"].as_str().unwrap_or("").as_bytes());
    file(&mut b, &v["check"]["evidence"]);
    b
}

/// A `pipeline_decide` / `pipeline_pick` intent's string from its fields, built here
/// independently of `intents` (the reference phone's side; the live route tests sign it).
pub(super) fn pipeline_intent_bytes(kind: &str, f: &Value) -> Vec<u8> {
    use super::clients::lp;
    let s = |k: &str| f[k].as_str().unwrap_or_else(|| panic!("{kind}: no {k}")).to_string();
    let (mut b, rest) = match kind {
        "pipeline_decide" => (b"orch/v1 pipeline-decide\0".to_vec(), [s("verdict"), s("etag"), sha256_hex(&s("note"))].to_vec()),
        "pipeline_pick" => (b"orch/v1 pipeline-pick\0".to_vec(), [s("choice"), s("etag")].to_vec()),
        other => panic!("not a pipeline intent kind: {other}"),
    };
    for v in ["install_id", "client", "ws", "pid", "item", "stage"].map(s).into_iter().chain(rest).chain(["ts", "nonce"].map(s)) {
        lp(&mut b, v.as_bytes());
    }
    b
}

/// The `etag` bytes from a `pipeline_cell` vector's fields (the phone's side).
fn cell_bytes(x: &Value) -> Vec<u8> {
    use super::clients::lp;
    let mut b = b"orch/v1 pipeline-cell\0".to_vec();
    for k in ["pid", "item", "stage", "status", "kind", "state", "view_fp"] {
        lp(&mut b, x[k].as_str().unwrap().as_bytes());
    }
    lp(&mut b, x["decided"]["verdict"].as_str().unwrap_or("").as_bytes());
    lp(&mut b, x["decided"]["at_ms"].as_u64().map(|n| n.to_string()).unwrap_or_default().as_bytes());
    b
}

/// A `pipeline_view` vector's cell back into the app's type (codes and result words are
/// the app's own words: anything else fails the test).
fn view_from(v: &Value) -> pd::ViewCell {
    let word = |s: &str, set: &[&'static str]| *set.iter().find(|w| **w == s).unwrap_or_else(|| panic!("unknown word {s}"));
    let file = |f: &Value| f.as_object().map(|_| pd::ViewFile {
        slot: f["slot"].as_str().unwrap().into(), name: f["name"].as_str().unwrap().into(),
        sha256: f["sha256"].as_str().unwrap().into(), code: word(f["code"].as_str().unwrap(), &pd::CODES),
    });
    pd::ViewCell {
        files: v["files"].as_array().unwrap().iter().map(|f| file(f).unwrap()).collect(),
        choices: v["choices"].as_array().unwrap().iter().map(|c| pd::ViewChoice { id: c["id"].as_str().unwrap().into(), label: c["label"].as_str().unwrap().into(), file: file(&c["file"]) }).collect(),
        check: v["check"].as_object().map(|_| pd::ViewCheck {
            result_word: word(v["check"]["result_word"].as_str().unwrap(), &["pass", "fail", "warn", "other", "none"]),
            evidence: file(&v["check"]["evidence"]),
        }),
    }
}

fn pipeline_view_vectors() -> Value {
    json!(pipeline_view_cases().iter().map(|c| {
        let cell = json!(c);
        json!({"cell": cell, "string_hex": hex(&view_bytes(&cell)), "view_fp": pd::view_fp(c)})
    }).collect::<Vec<_>>())
}

/// (pid, item, stage, status, kind, state, `pipeline_view_cases` index, decision).
type CellCase = (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str, usize, Option<(&'static str, f64)>);

/// Undecided, approved (a time on a whole half second), a redo on a `done` stage (a time
/// rounded down to the millisecond), a check cell, and choices awaiting a pick.
fn pipeline_cell_cases() -> Vec<CellCase> {
    vec![
        ("launch", "mug-1", "art", "review", "user", "awaiting", 0, None),
        ("launch", "mug-1", "art", "review", "user", "approved", 0, Some(("approved", 1795887000.5))),
        ("launch", "mug-1", "copy", "done", "user", "redo", 1, Some(("redo", 1795887001.1234))),
        ("launch", "mug-2", "qa", "review", "check", "awaiting", 2, None),
        ("launch", "mug-1", "cover", "review", "user", "awaiting", 1, None),
    ]
}

fn pipeline_cell_etag(i: usize) -> String {
    let (pid, item, stage, status, kind, state, view, d) = pipeline_cell_cases()[i];
    let d = d.map(|(verdict, at)| pd::Decision { verdict: verdict.into(), at, ..Default::default() });
    pd::cell_etag([pid, item, stage], &pipeline_view_cases()[view], status, kind, state, d.as_ref())
}

fn pipeline_cell_vectors() -> Value {
    let views = pipeline_view_cases();
    json!(pipeline_cell_cases().iter().enumerate().map(|(i, (pid, item, stage, status, kind, state, view, d))| {
        let decided = d.map(|(verdict, at)| json!({"verdict": verdict, "at": at, "at_ms": pd::at_ms(at)})).unwrap_or(Value::Null);
        let mut x = json!({"pid": pid, "item": item, "stage": stage, "status": status, "kind": kind, "state": state,
            "view_fp": pd::view_fp(&views[*view]), "decided": decided});
        x["string_hex"] = json!(hex(&cell_bytes(&x)));
        x["etag"] = json!(pipeline_cell_etag(i));
        x
    }).collect::<Vec<_>>())
}

// ---- 0.7.3 QR pairing: the pairing line and the manual code (§1.3.1) ----

/// The reference line check (the phone's parser): a full match of
/// `^orch-pair:v1:[0-9A-HJKMNP-TV-Z]{26}:[0-9A-HJKMNP-TV-Z]{10}$`, at most 64 characters.
/// The cap is the length-first check a parser does before matching (§1.3.1); here the
/// structure alone fixes the length at 50, so no vector can tell it apart (an equivalent
/// mutant, review-073b-qr LOW 2).
pub(crate) fn qr_line_ok(s: &str) -> bool {
    if s.len() > 64 {
        return false;
    }
    let crock = |p: &str, n: usize| p.len() == n && p.bytes().all(|b| crate::api::clients::CROCKFORD.contains(&b));
    let Some(rest) = s.strip_prefix("orch-pair:v1:") else { return false };
    let parts: Vec<&str> = rest.split(':').collect();
    parts.len() == 2 && crock(parts[0], 26) && crock(parts[1], 10)
}

/// The reference manual-code reading (the phone's "Type a code"): case, dashes, spaces,
/// `O`/`0` and `I`/`L`/`1` don't matter (in the prefix too, so `0RCH-` is `ORCH-`), and the
/// `ORCH-` prefix is optional; the challenge.
fn manual_code_read(typed: &str) -> Option<String> {
    let s: String = typed.chars().filter(|c| !matches!(c, '-' | ' ')).map(|c| match c.to_ascii_uppercase() { 'O' => '0', 'I' | 'L' => '1', c => c }).collect();
    let s = if s.len() == 14 { s.strip_prefix("0RCH")?.to_string() } else { s };
    (s.len() == 10 && s.bytes().all(|b| crate::api::clients::CROCKFORD.contains(&b))).then_some(s)
}

fn qr_line_vectors() -> Value {
    let install = "0123456789ABCDEFGHJKMNPQRS";
    let valid = [format!("orch-pair:v1:{install}:7Q2M9KX4TV"), "orch-pair:v1:ZZZZZZZZZZZZZZZZZZZZZZZZZZ:0000000000".to_string()];
    let refused = [
        ("lower case", format!("orch-pair:v1:{}:7Q2M9KX4TV", install.to_lowercase())),
        ("challenge of 9", format!("orch-pair:v1:{install}:7Q2M9KX4T")),
        ("challenge of 11", format!("orch-pair:v1:{install}:7Q2M9KX4TVA")),
        ("I in the challenge", format!("orch-pair:v1:{install}:7Q2M9KX4TI")),
        ("L in the challenge", format!("orch-pair:v1:{install}:7Q2M9KX4TL")),
        ("O in the install id", "orch-pair:v1:O123456789ABCDEFGHJKMNPQRS:7Q2M9KX4TV".to_string()),
        ("U in the install id", "orch-pair:v1:0123456789ABCDEFGHJKMNPQRU:7Q2M9KX4TV".to_string()),
        ("a trailing newline", format!("orch-pair:v1:{install}:7Q2M9KX4TV\n")),
        ("65 characters", format!("orch-pair:v1:{install}:7Q2M9KX4TV:{}", "0".repeat(14))),
        ("an extra field (52 characters)", format!("orch-pair:v1:{install}:7Q2M9KX4TV:X")),
        ("another version", format!("orch-pair:v2:{install}:7Q2M9KX4TV")),
    ];
    let shown = [("7Q2M9KX4TV", crate::native_qr::manual_code("7Q2M9KX4TV")), ("0Z1M9KX41V", crate::native_qr::manual_code("0Z1M9KX41V"))];
    let typed = ["ORCH-7Q2M-9KX4-TV", "orch-7q2m-9kx4-tv", "7Q2M 9KX4 TV", "7q2m9kx4tv", "ORCH-OZIM-9KX4-LV", "oz1m-9kx4-iv", "orch 0z1m 9kx4 1v", "0RCH-7Q2M-9KX4-TV", "0rch 7q2m 9kx4 tv"];
    let typed_refused = [
        ("9 characters", "ORCH-7Q2M-9KX4-T"),
        ("11 characters", "7Q2M-9KX4-TVX"),
        ("11 characters (a fingerprint and one more)", "1V9TD-AWNFZX"),
        ("15 characters with the prefix", "ORCH-7Q2M-9KX4-TVX"),
        ("U isn't Crockford", "7Q2M-9KX4-TU"),
        ("another prefix", "XXXX-7Q2M-9KX4-TV"),
        ("the prefix twice", "ORCH-ORCH-7Q2M-9KX4-TV"),
        ("other punctuation", "7Q2M.9KX4.TV"),
        ("empty", ""),
        ("the prefix alone", "ORCH-"),
    ];
    json!({
        "about": "The QR code carries the pairing line, byte mode, error correction M, version 4 or lower. Parsers refuse more than 64 characters, then full-match the regex anchored at the true end of the string: \\z, or a full-match call (Python re.fullmatch, Swift wholeMatch); a $ that also matches before a trailing newline is wrong (see the 'a trailing newline' case). The manual code is the challenge as ORCH-XXXX-XXXX-XX; when typed, case, dashes, spaces, O/0 and I/L/1 don't matter (in the prefix too: 0RCH- is ORCH-) and the ORCH- prefix is optional. A fingerprint (XXXXX-XXXXX, 10 characters) reads as a code too; it just matches no live challenge.",
        "regex": "^orch-pair:v1:[0-9A-HJKMNP-TV-Z]{26}:[0-9A-HJKMNP-TV-Z]{10}$",
        "max_len": 64,
        "valid": valid,
        "refused": refused.iter().map(|(why, l)| json!({"why": why, "line": l})).collect::<Vec<_>>(),
        "manual_shown": shown.iter().map(|(c, s)| json!({"challenge": c, "shown": s})).collect::<Vec<_>>(),
        "manual_typed": typed.iter().map(|t| json!({"typed": t, "challenge": manual_code_read(t)})).collect::<Vec<_>>(),
        "manual_typed_refused": typed_refused.iter().map(|(why, t)| json!({"why": why, "typed": t})).collect::<Vec<_>>(),
    })
}

/// The `qr_line` section's cases hold (and the generator matches the file, below).
#[test]
fn qr_line_vectors_hold() {
    let v = qr_line_vectors();
    for l in v["valid"].as_array().unwrap() {
        assert!(qr_line_ok(l.as_str().unwrap()), "{l}");
        assert_eq!(l.as_str().unwrap().len(), 50);
    }
    for r in v["refused"].as_array().unwrap() {
        assert!(!qr_line_ok(r["line"].as_str().unwrap()), "{r}");
    }
    assert!(v["refused"].as_array().unwrap().iter().any(|r| r["line"].as_str().unwrap().len() == 65));
    for m in v["manual_shown"].as_array().unwrap() {
        let shown = m["shown"].as_str().unwrap();
        assert_eq!(shown.len(), 17);
        assert_eq!(manual_code_read(shown).as_deref(), m["challenge"].as_str());
    }
    for m in v["manual_typed"].as_array().unwrap() {
        assert!(m["challenge"].is_string(), "{m}");
    }
    for t in v["manual_typed_refused"].as_array().unwrap() {
        assert!(t["why"].is_string(), "{t}");
        assert_eq!(manual_code_read(t["typed"].as_str().unwrap()), None, "{t}");
    }
}

#[test]
fn api_vectors() {
    let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    if std::env::var_os("ORCH_WRITE_VECTORS").is_some() {
        let text = serde_json::to_string_pretty(&generate()).unwrap() + "\n";
        std::fs::write(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/api-vectors.json"), text).unwrap();
        return;
    }
    let v: Value = serde_json::from_str(FILE).expect("docs/api-vectors.json is valid JSON");
    // The test key's public half and fingerprint.
    let key = base64::engine::general_purpose::STANDARD.decode(v["test_key"]["public_x963_b64"].as_str().unwrap()).unwrap();
    assert_eq!(key, test_key().verifying_key().to_encoded_point(false).as_bytes());
    assert_eq!(v["test_key"]["fingerprint"], fingerprint(&key));
    let vk = VerifyingKey::from_sec1_bytes(&key).unwrap();
    for f in v["fingerprint"].as_array().unwrap() {
        let hex = f["key_x963_hex"].as_str().unwrap();
        let bytes: Vec<u8> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap()).collect();
        assert_eq!(f["fingerprint"], fingerprint(&bytes));
    }
    assert!(v["fingerprint"].as_array().unwrap().iter().any(|f| f["fingerprint"] == "1V9TD-AWNFZ"), "the design's fingerprint vector");
    // Each legacy string rebuilds from its fields, and its signature verifies.
    let legacy = v["legacy"].as_array().unwrap();
    for kind in ["decide", "pause", "unpause", "done"] {
        assert!(legacy.iter().any(|l| l["kind"] == kind), "no {kind} vector");
    }
    for l in legacy {
        let kind = l["kind"].as_str().unwrap();
        let string = legacy_string(kind, &l["fields"]);
        assert_eq!(l["string"].as_str().unwrap(), string, "{kind}: the string doesn't rebuild from its fields");
        let sig = base64::engine::general_purpose::STANDARD.decode(l["sig"].as_str().unwrap()).unwrap();
        let sig = Signature::from_der(&sig).unwrap();
        assert!(vk.verify(string.as_bytes(), &sig).is_ok(), "{kind}: the signature doesn't verify");
        // And through the same check the routes use.
        let phone = crate::phone::Phone { device: "iphone-1".into(), key: b64(&key), fingerprint: fingerprint(&key), ..Default::default() };
        assert!(crate::phone::verify(&phone, &string, l["sig"].as_str().unwrap()), "{kind}: phone::verify refuses it");
    }
    // The v1 strings rebuild from their fields, and verify through the route's own check.
    let v1 = v["v1"].as_array().unwrap();
    for kind in ["req", "enroll-pop"] {
        assert!(v1.iter().any(|x| x["kind"] == kind), "no v1 {kind} vector");
    }
    for x in v1 {
        let kind = x["kind"].as_str().unwrap();
        let bytes = v1_string(kind, &x["fields"]);
        assert_eq!(x["string_hex"].as_str().unwrap(), hex(&bytes), "v1 {kind}: the string doesn't rebuild");
        assert!(super::clients::verify(&b64(&key), &bytes, x["sig"].as_str().unwrap()), "v1 {kind}: the signature doesn't verify");
    }
    // Every intent kind has a vector; each rebuilds from its fields and verifies.
    let iv = v["intents"].as_array().unwrap();
    for (kind, _) in super::intents::KINDS {
        assert!(iv.iter().any(|x| x["kind"] == *kind), "no intent vector for {kind}");
    }
    for x in iv {
        let kind = x["kind"].as_str().unwrap();
        let bytes = intent_vector_string(kind, &x["fields"]);
        assert!(bytes.starts_with(super::intents::label_of(kind).unwrap().as_bytes()));
        assert_eq!(x["string_hex"].as_str().unwrap(), hex(&bytes), "intent {kind}: the string doesn't rebuild");
        assert!(super::clients::verify(&b64(&key), &bytes, x["sig"].as_str().unwrap()), "intent {kind}: the signature doesn't verify");
    }
    // 0.8.0 pipeline intents: Approve (no note), Redo (a non-ASCII note) and Pick; each
    // string also rebuilds from the protocol's bytes alone (not through `intents`).
    let pipe: Vec<&Value> = iv.iter().filter(|x| x["kind"].as_str().unwrap().starts_with("pipeline_")).collect();
    let has = |kind: &str, f: &dyn Fn(&Value) -> bool| pipe.iter().any(|x| x["kind"] == kind && f(&x["fields"]));
    assert!(has("pipeline_decide", &|f| f["verdict"] == "approve" && f["note"] == ""), "no approve vector");
    assert!(has("pipeline_decide", &|f| f["verdict"] == "redo" && !f["note"].as_str().unwrap().is_ascii()), "no redo vector with a non-ASCII note");
    assert!(has("pipeline_pick", &|_| true), "no pick vector");
    for x in pipe {
        assert_eq!(x["string_hex"].as_str().unwrap(), hex(&pipeline_intent_bytes(x["kind"].as_str().unwrap(), &x["fields"])), "{}: the reference bytes differ", x["kind"]);
    }
    // 0.8.0 pipeline cells: each view_fp and etag rebuilds from the fields the phone gets,
    // both by the reference bytes here and by the app's own functions.
    let views = v["pipeline_view"].as_array().unwrap();
    assert_eq!(views.len(), pipeline_view_cases().len());
    for x in views {
        let bytes = view_bytes(&x["cell"]);
        assert_eq!(x["string_hex"].as_str().unwrap(), hex(&bytes), "view_fp: the string doesn't rebuild");
        assert_eq!(x["view_fp"].as_str().unwrap(), sha256_hex_bytes(&bytes));
        assert_eq!(x["view_fp"].as_str().unwrap(), pd::view_fp(&view_from(&x["cell"])), "pd::view_fp differs from the vector");
    }
    let cells = v["pipeline_cell"].as_array().unwrap();
    assert_eq!(cells.len(), pipeline_cell_cases().len());
    for (i, x) in cells.iter().enumerate() {
        let bytes = cell_bytes(x);
        assert_eq!(x["string_hex"].as_str().unwrap(), hex(&bytes), "etag {i}: the string doesn't rebuild");
        assert_eq!(x["etag"].as_str().unwrap(), sha256_hex_bytes(&bytes));
        assert!(views.iter().any(|w| w["view_fp"] == x["view_fp"]), "etag {i}: its view_fp is a pipeline_view vector");
        let d = x["decided"].as_object().map(|d| pd::Decision { verdict: d["verdict"].as_str().unwrap().into(), at: d["at"].as_f64().unwrap(), ..Default::default() });
        if let Some(d) = &d {
            assert_eq!(x["decided"]["at_ms"].as_u64().unwrap(), pd::at_ms(d.at), "etag {i}: at_ms");
        }
        let view = views.iter().find(|w| w["view_fp"] == x["view_fp"]).map(|w| view_from(&w["cell"])).unwrap();
        let s = |k: &str| x[k].as_str().unwrap();
        assert_eq!(s("etag"), pd::cell_etag([s("pid"), s("item"), s("stage")], &view, s("status"), s("kind"), s("state"), d.as_ref()), "pd::cell_etag differs from vector {i}");
    }
    // question_hash and the resuming-set hash rebuild from their typed fields.
    for q in v["question_hash"].as_array().unwrap() {
        let typed = super::intents::typed_questions(&q["questions"]).expect("typed");
        assert_eq!(q["question_hash"].as_str().unwrap(), super::intents::question_hash(&typed));
    }
    for r in v["resumes_hash"].as_array().unwrap() {
        assert_eq!(r["resumes_hash"].as_str().unwrap(), super::intents::kill_all_parts(&strings(&r["resuming"]))[0]);
        assert_eq!(r["resumes_hash"].as_str().unwrap(), sha256_hex(r["sorted_joined"].as_str().unwrap()));
    }
    // fields_hash: every SETTINGS_V1 op has a vector; each rebuilds from its typed fields.
    let sh = v["settings_fields_hash"].as_array().unwrap();
    for o in super::settings_v1::SETTINGS_V1 {
        assert!(sh.iter().any(|x| x["op"] == o.op), "no fields_hash vector for {}", o.op);
    }
    for x in sh {
        let o = super::settings_v1::find(x["op"].as_str().unwrap()).unwrap();
        assert_eq!(x["encoded_hex"].as_str().unwrap(), hex(&super::settings_v1::encode(o, &x["fields"]).unwrap()));
        assert_eq!(x["fields_hash"].as_str().unwrap(), super::settings_v1::fields_hash(o, &x["fields"]).unwrap());
    }
    // The setreq pair: the same fields hash, different strings (the target is signed).
    let pair: Vec<&Value> = iv.iter().filter(|x| x["kind"] == "setreq" && x["fields"]["op"] == "thread_model").collect();
    assert_eq!(pair.len(), 2);
    assert_eq!(pair[0]["fields"]["new_fields"], pair[1]["fields"]["new_fields"]);
    assert_ne!(pair[0]["fields"]["target"], pair[1]["fields"]["target"]);
    assert_ne!(pair[0]["string_hex"], pair[1]["string_hex"]);
    for f in v["files_hash"].as_array().unwrap() {
        let files: Vec<(String, String)> = f["files"].as_array().unwrap().iter()
            .map(|x| (x["name"].as_str().unwrap().to_string(), x["sha256"].as_str().unwrap().to_string())).collect();
        assert_eq!(f["files_hash"], files_hash(&files));
    }
    // payload_hash: the attachment files, then each item.
    write_attachment_files();
    let items = v["payload_hash"]["items"].as_array().unwrap();
    assert_eq!(items.len(), 9);
    for (n, i) in items.iter().enumerate() {
        assert_eq!(i["payload_hash"].as_str().unwrap(), content_hash(&item_from(i)), "payload_hash vector {}", n + 1);
    }
    // The same values orchestrator-api.md publishes.
    let want = ["47fcef19bd464a4f32cd6a64bb64ffa178f9b9408a7225a124d5bd4564874d0c", "fb074149a2a9f0467b2e7120a3e0c5c8cef003af9d43aa3fad643bb4300e6219",
        "bdb769b7214d74a4da5a251ab71b829351c3c2b1fabd7cfb19924c0fb9a7c5e6", "90b4bdaa677ea619b02be1a2a83cae92bab2f13b5ac510f4c06315d0ff216fb6",
        "8a2ec9c87c596ffb439e962d08bfb6f3af75663e10a184fede494bc6b13267b8", "a9891a430b0eb372211171f31513f820e4ff7b0dded4db34b013628daeadae4a"];
    let got: Vec<&str> = items.iter().map(|i| i["payload_hash"].as_str().unwrap()).collect();
    assert_eq!(got.iter().take(6).copied().collect::<Vec<_>>(), want);
    // 7-9 are 4-6 at hash_v 4 (0.7.3): attachments by name, never by path, and a v3
    // hash never matches its v4 twin.
    for n in 6..9 {
        assert_eq!((items[n]["hash_v"].as_u64(), items[n - 3]["hash_v"].as_u64()), (Some(4), Some(3)));
        assert_ne!(got[n], got[n - 3], "payload_hash vector {} equals its v3 twin", n + 1);
        assert!(items[n]["attachments"].as_array().unwrap().iter().all(|a| a.get("path").is_none() && a["name"].is_string()), "vector {}", n + 1);
    }
    // The file is exactly what the generator makes (so nothing in it goes unchecked).
    assert_eq!(v, generate(), "docs/api-vectors.json differs from the generator: regenerate it if the change is deliberate");
}
