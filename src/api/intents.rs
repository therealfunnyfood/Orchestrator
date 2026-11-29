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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_has_a_label_in_the_label_set() {
        for (k, l) in KINDS {
            assert!(super::super::clients::LABELS.contains(l), "{k}");
            assert_eq!(*l, format!("orch/v1 {k}\0"));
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
