//! Phone-signed intents (docs/api-design.md §1.6, 0.7.2): the `Orch-Intent` header and the
//! signing string of every kind. Everything here is pure, so the vectors, the reference
//! phone in tests/ and the routes all build the same bytes.
//!
//! Every string is `label ‖ lp(install_id) ‖ lp(client) ‖ lp(ws)` (no `ws` for `revoke`),
//! then the kind's fields in a fixed order, then `lp(ts) ‖ lp(nonce)`. The phone builds it
//! from fields it showed the user, never from a string the server sent (pitfall 6).

use super::clients::lp;
use crate::phone::{sha256_hex, sha256_hex_bytes, Refusal};

/// Each intent kind and its fixed label (§1.4). Labels are in `clients::LABELS` too.
pub const KINDS: &[(&str, &str)] = &[
    ("decide", "orch/v1 decide\0"),
    ("batch", "orch/v1 batch\0"),
    ("control", "orch/v1 control\0"),
    ("revise", "orch/v1 revise\0"),
    ("done", "orch/v1 done\0"),
    ("inbox", "orch/v1 inbox\0"),
    ("need", "orch/v1 need\0"),
    ("resolve", "orch/v1 resolve\0"),
    ("chat", "orch/v1 chat\0"),
    ("revoke", "orch/v1 revoke\0"),
    // 0.7.2b
    ("permission", "orch/v1 permission\0"),
    ("kill_all", "orch/v1 kill-all\0"),
    ("chat_op", "orch/v1 chat-op\0"),
    // 0.7.3
    ("setting", "orch/v1 setting\0"),
    ("spend", "orch/v1 spend\0"),
    ("setreq", "orch/v1 setreq\0"),
    // 0.8.0
    ("pipeline_decide", "orch/v1 pipeline-decide\0"),
    ("pipeline_pick", "orch/v1 pipeline-pick\0"),
];

pub fn label_of(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, l)| *l)
}

/// A parsed `Orch-Intent: v=1,kind=,client=,ts=,nonce=,sig=` header.
#[derive(Clone, Debug, PartialEq)]
pub struct IntentHeader {
    pub kind: String,
    pub client: String,
    pub ts: String,
    pub nonce: String,
    pub sig: String,
}

fn bad(why: &str) -> Refusal {
    (401, "bad_auth_header", format!("bad Orch-Intent header: {why} (expected v=1,kind=…,client=…,ts=…,nonce=…,sig=…)"))
}

/// Parse the header strictly, with the same field rules as `Orch-Sig` (§1.5) plus `kind`,
/// which must be one of `KINDS`. `values` are every Orch-Intent header sent.
pub fn parse_orch_intent(values: &[&[u8]]) -> Result<IntentHeader, Refusal> {
    let raw = match values {
        [] => return Err((401, "intent_required", "this needs a phone-signed intent: Orch-Intent … (design §1.6)".into())),
        [one] => *one,
        _ => return Err(bad("sent more than once")),
    };
    let raw = std::str::from_utf8(raw).map_err(|_| bad("not ASCII"))?;
    let parts: Vec<&str> = raw.split(',').collect();
    let names = ["v", "kind", "client", "ts", "nonce", "sig"];
    if parts.len() != names.len() {
        return Err(bad("wrong number of fields"));
    }
    let mut vals = vec![];
    for (p, n) in parts.iter().zip(names) {
        vals.push(p.strip_prefix(n).and_then(|r| r.strip_prefix('=')).ok_or_else(|| bad(&format!("expected {n}= here")))?);
    }
    if vals[0] != "1" {
        return Err(bad("v must be 1"));
    }
    if label_of(vals[1]).is_none() {
        return Err(bad("unknown kind"));
    }
    // The rest is Orch-Sig's grammar: reuse its parser on the same fields.
    let as_sig = format!("Orch-Sig v=1,client={},ts={},nonce={},sig={}", vals[2], vals[3], vals[4], vals[5]);
    let h = super::auth::parse_orch_sig(&[as_sig.as_bytes()]).map_err(|e| bad(e.2.trim_start_matches("bad Authorization header: ").split(" (expected").next().unwrap_or("")))?;
    Ok(IntentHeader { kind: vals[1].into(), client: h.client, ts: h.ts, nonce: h.nonce, sig: h.sig })
}

/// The signing string of an intent: `parts` are the kind's fields after `ws`, already
/// encoded (hashes as 64 lowercase hex, integers as decimal, booleans as 0/1). `ws` is
/// None only for `revoke`.
pub fn intent_string(kind: &str, install_id: &str, client: &str, ws: Option<&str>, parts: &[String], ts: &str, nonce: &str) -> Vec<u8> {
    let label = label_of(kind).expect("a known intent kind");
    let mut out = label.as_bytes().to_vec();
    lp(&mut out, install_id.as_bytes());
    lp(&mut out, client.as_bytes());
    if let Some(ws) = ws {
        lp(&mut out, ws.as_bytes());
    }
    for p in parts {
        lp(&mut out, p.as_bytes());
    }
    lp(&mut out, ts.as_bytes());
    lp(&mut out, nonce.as_bytes());
    out
}

fn b(x: bool) -> String {
    if x { "1" } else { "0" }.into()
}

// ---- the fields of each kind (§1.6 table) ----

pub fn decide_parts(item_id: &str, decision: &str, revision: &str, payload_hash: &str, reason: &str) -> Vec<String> {
    vec![item_id.into(), decision.into(), revision.into(), payload_hash.into(), sha256_hex(reason)]
}

/// One item of a batch: (item_id, decision, payload_hash, reason).
pub fn batch_parts(items: &[(&str, &str, &str, &str)]) -> Vec<String> {
    let mut out = vec![items.len().to_string()];
    for (id, d, h, r) in items {
        out.extend([id.to_string(), d.to_string(), h.to_string(), sha256_hex(r)]);
    }
    out
}

pub fn control_parts(action: &str, target: &str) -> Vec<String> {
    vec![action.into(), target.into()]
}

pub fn revise_parts(item_id: &str, base_hash: &str, payload: &str) -> Vec<String> {
    vec![item_id.into(), base_hash.into(), sha256_hex(payload)]
}

pub fn done_parts(item_id: &str, files_hash: &str) -> Vec<String> {
    vec![item_id.into(), files_hash.into()]
}

/// `data` is the file's raw bytes (decoded from the body's base64).
pub fn inbox_parts(name: &str, data: &[u8]) -> Vec<String> {
    vec![name.into(), sha256_hex_bytes(data)]
}

/// What the phone shows of a Needs you entry, hashed (S1): title, tldr and why, raw, joined
/// by `\n`.
pub fn entry_text(title: &str, tldr: &str, why: &str) -> String {
    format!("{title}\n{tldr}\n{why}")
}

/// The canonical params of a `need` action (S4): `until` (snooze) and `step` (step, stuck)
/// as decimal, `text` (stuck, done, dismiss: the note) as UTF-8, `answer` the answers JSON
/// exactly as sent. Several are joined by `\n` in that order; none is the empty string.
pub fn need_params(action: &str, until: Option<u64>, step: Option<u64>, text: &str, answers_raw: &str) -> String {
    match action {
        "snooze" => until.map(|u| u.to_string()).unwrap_or_default(),
        "step" => step.map(|s| s.to_string()).unwrap_or_default(),
        "stuck" => format!("{}\n{text}", step.map(|s| s.to_string()).unwrap_or_default()),
        "done" | "dismiss" => text.into(),
        "answer" => answers_raw.into(),
        _ => String::new(),
    }
}

pub fn need_parts(entry_id: &str, entry_kind: &str, entry_text_hash: &str, action: &str, params: &str) -> Vec<String> {
    vec![entry_id.into(), entry_kind.into(), entry_text_hash.into(), action.into(), sha256_hex(params)]
}

pub fn resolve_parts(thread: &str, resolved: bool, note: &str) -> Vec<String> {
    vec![thread.into(), b(resolved), sha256_hex(note)]
}

/// `attachment_hashes` are the SHA-256 hex of each attached file's bytes, in order.
pub fn chat_parts(thread: &str, turn_id: &str, text: &str, attachment_hashes: &[String], queue: bool) -> Vec<String> {
    vec![thread.into(), turn_id.into(), sha256_hex(text), sha256_hex(&attachment_hashes.join("\n")), b(queue)]
}

// ---- 0.7.2b ----

/// A permission prompt's answer: `input_hash` is the SHA-256 hex of the preview the phone
/// showed (sent in the body as `input_hash`; the server compares it with its stored
/// preview's after the signature), `choice` is allow or deny.
pub fn permission_parts(prompt_id: &str, thread: &str, tool: &str, input_hash: &str, choice: &str, reason: &str) -> Vec<String> {
    vec![prompt_id.into(), thread.into(), tool.into(), input_hash.into(), choice.into(), sha256_hex(reason)]
}

/// The kill switch off (no `ws` field): the hash of the workspace ids that would resume,
/// sorted, joined by `\n` (the empty set hashes the empty string).
pub fn kill_all_parts(resuming: &[String]) -> Vec<String> {
    let mut ids: Vec<&str> = resuming.iter().map(String::as_str).collect();
    ids.sort_unstable();
    vec![sha256_hex(&ids.join("\n"))]
}

/// `kill_all`'s one field, from the hash the body carries (`resumes_hash`).
pub fn kill_all_hashed(resumes_hash: &str) -> Vec<String> {
    vec![resumes_hash.into()]
}

/// A "you" chat write other than a send: `op` is the route's, `thread` empty for
/// `thread_create`, `subject` what the user saw (an epoch, `question_hash`, the entry text
/// hash, or empty), `text` hashed.
pub fn chat_op_parts(op: &str, thread: &str, reference: &str, subject: &str, text: &str) -> Vec<String> {
    vec![op.into(), thread.into(), reference.into(), subject.into(), sha256_hex(text)]
}

/// `thread_create`'s `ref`: name, backend, model and effort joined by `\n` (unused ones
/// empty).
pub fn thread_create_ref(name: &str, backend: &str, model: &str, effort: &str) -> String {
    format!("{name}\n{backend}\n{model}\n{effort}")
}

// ---- 0.8.0: pipeline stages (docs/pipeline-wave5-plan.md, protocol delta) ----

/// Approve or Redo one pipeline stage: ids from the route's path, `verdict` approve|redo,
/// `etag` the cell's (`pipeline_decide::cell_etag`), `note` exactly as sent (absent: "").
pub fn pipeline_decide_parts(pid: &str, item: &str, stage: &str, verdict: &str, etag: &str, note: &str) -> Vec<String> {
    vec![pid.into(), item.into(), stage.into(), verdict.into(), etag.into(), sha256_hex(note)]
}

/// Pick one choice of a pipeline stage (P16).
pub fn pipeline_pick_parts(pid: &str, item: &str, stage: &str, choice: &str, etag: &str) -> Vec<String> {
    vec![pid.into(), item.into(), stage.into(), choice.into(), etag.into()]
}

/// One question as the phone decodes and shows it: typed fields, never raw bytes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TypedQuestion {
    /// Absent is the empty string.
    pub header: String,
    pub question: String,
    /// None when the question has no `multi_select` field.
    pub multi_select: Option<bool>,
    /// (label, description); an absent description is the empty string.
    pub options: Vec<(String, String)>,
}

/// `question_hash` (0.7.2b): `sha256hex(lp(count) ‖` per question `lp(header) ‖
/// lp(question) ‖ lp(multi_select) ‖ lp(option count) ‖` per option `lp(label) ‖
/// lp(description))`. Counts decimal, `multi_select` `0`/`1` or empty, text raw UTF-8.
pub fn question_hash(qs: &[TypedQuestion]) -> String {
    let mut out = vec![];
    lp(&mut out, qs.len().to_string().as_bytes());
    for q in qs {
        lp(&mut out, q.header.as_bytes());
        lp(&mut out, q.question.as_bytes());
        lp(&mut out, match q.multi_select { Some(true) => "1", Some(false) => "0", None => "" }.as_bytes());
        lp(&mut out, q.options.len().to_string().as_bytes());
        for (l, d) in &q.options {
            lp(&mut out, l.as_bytes());
            lp(&mut out, d.as_bytes());
        }
    }
    sha256_hex_bytes(&out)
}

/// The stored questions (an ask_user `questions` array) as typed fields, as a phone would
/// decode them. `None` when a field has a type the phone can't show as text (a number for
/// a label, say) or a required field (`question`, an option's `label`) is missing: such a
/// question isn't signable. JSON `null` counts as absent.
pub fn typed_questions(v: &serde_json::Value) -> Option<Vec<TypedQuestion>> {
    use serde_json::Value;
    let text = |v: Option<&Value>, required: bool| -> Option<String> {
        match v {
            Some(Value::String(s)) => Some(s.clone()),
            None | Some(Value::Null) if !required => Some(String::new()),
            _ => None,
        }
    };
    v.as_array()?
        .iter()
        .map(|q| {
            let q = q.as_object()?;
            let multi_select = match q.get("multi_select") {
                None | Some(Value::Null) => None,
                Some(Value::Bool(b)) => Some(*b),
                Some(_) => return None,
            };
            let options = match q.get("options") {
                None | Some(Value::Null) => vec![],
                Some(Value::Array(a)) => a
                    .iter()
                    .map(|o| {
                        let o = o.as_object()?;
                        Some((text(o.get("label"), true)?, text(o.get("description"), false)?))
                    })
                    .collect::<Option<Vec<_>>>()?,
                Some(_) => return None,
            };
            Some(TypedQuestion { header: text(q.get("header"), false)?, question: text(q.get("question"), true)?, multi_select, options })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 0.8.0: the ids from the path, then the verdict or choice and the etag as sent; a
    /// decision's note is signed as its SHA-256 (absent: the empty string's).
    #[test]
    fn pipeline_parts_are_in_the_protocol_order() {
        assert_eq!(pipeline_decide_parts("p", "i", "s", "redo", "e", "Warmer ☕"), ["p", "i", "s", "redo", "e", &sha256_hex("Warmer ☕")]);
        assert_eq!(pipeline_decide_parts("p", "i", "s", "approve", "e", "")[5], sha256_hex(""));
        assert_eq!(pipeline_pick_parts("p", "i", "s", "c1", "e"), ["p", "i", "s", "c1", "e"]);
        assert_eq!(label_of("pipeline_decide"), Some("orch/v1 pipeline-decide\0"));
        assert_eq!(label_of("pipeline_pick"), Some("orch/v1 pipeline-pick\0"));
    }

    #[test]
    fn every_kind_has_a_label_in_the_label_set() {
        for (k, l) in KINDS {
            assert!(super::super::clients::LABELS.contains(l), "{k}");
            // Labels spell `_` as `-` (kill_all → kill-all, chat_op → chat-op).
            assert_eq!(*l, format!("orch/v1 {}\0", k.replace('_', "-")));
        }
    }

    #[test]
    fn intent_headers_parse_strictly() {
        let good = "v=1,kind=decide,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUCIQabc+/=";
        let h = parse_orch_intent(&[good.as_bytes()]).unwrap();
        assert_eq!((h.kind.as_str(), h.client.as_str()), ("decide", "c_7Q2M9K"));
        let code = |v: &[&str]| parse_orch_intent(&v.iter().map(|x| x.as_bytes()).collect::<Vec<_>>()).unwrap_err().1;
        assert_eq!(code(&[]), "intent_required");
        assert_eq!(code(&[good, good]), "bad_auth_header");
        for bad in [
            "v=1,kind=kill_off,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "v=1,kind=req,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "v=2,kind=decide,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "kind=decide,v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "v=1,kind=decide,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC,x=1",
            "v=1,kind=decide,client=c_7Q2M9K,ts=01795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "v=1,kind=decide,client=c_7Q2M9K,ts=1795887000,nonce=short,sig=MEUC",
            "v=1,kind=decide, client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
        ] {
            assert_eq!(code(&[bad]), "bad_auth_header", "{bad}");
        }
    }

    #[test]
    fn strings_are_length_prefixed_and_revoke_has_no_ws() {
        let s = intent_string("revoke", "I", "c", None, &[], "1", "n");
        assert_eq!(s, b"orch/v1 revoke\0\0\0\0\x01I\0\0\0\x01c\0\0\0\x011\0\0\0\x01n".to_vec());
        let s = intent_string("control", "I", "c", Some("w"), &control_parts("pause", "outbound"), "1", "n");
        assert!(s.starts_with(b"orch/v1 control\0\0\0\0\x01I\0\0\0\x01c\0\0\0\x01w\0\0\0\x05pause\0\0\0\x08outbound"));
        // Moving a byte between fields changes the string (that's what lp is for).
        let a = intent_string("resolve", "I", "c", Some("w"), &resolve_parts("ab", true, ""), "1", "n");
        let b2 = intent_string("resolve", "I", "c", Some("wa"), &resolve_parts("b", true, ""), "1", "n");
        assert_ne!(a, b2);
    }
}
