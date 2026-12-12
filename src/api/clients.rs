//! The v1 client registry and paste pairing (docs/api-design.md §1.1–1.4).
//!
//! Clients live in `state.json → clients[]`. Only public keys are stored. A client is paired
//! only in the window: the window shows a challenge, the program returns a bundle with a
//! proof of possession over it, the user compares the fingerprint, ticks scopes and presses
//! Allow. Everything here is pure (no App): the strings, the bundle check and the grants.

use base64::Engine;
use p256::ecdsa::signature::Verifier;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub const CROCKFORD: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// The pairing challenge is valid this long (§1.3, N7).
pub const CHALLENGE_TTL_S: i64 = 600;

/// The scopes this release implements, the only ones a grant may hold (§1.2, S17).
/// `decide` (0.7.2), `settings` and `spend` (0.7.3) need a phone's sign_key and the native
/// Allow dialog.
pub const SCOPES: &[&str] = &["status", "read", "stop", "act", "chat", "decide", "settings", "spend"];

/// The scopes that need a phone's sign_key and the native Allow dialog (§1.2, §1.3).
pub const NATIVE_ALLOW_SCOPES: &[&str] = &["decide", "settings", "spend"];

/// Do these grants need the native Allow dialog (any of `NATIVE_ALLOW_SCOPES`, anywhere)?
/// The window's IPC arm opens the dialog by this, and Allow refuses such grants without it.
pub fn needs_native_allow(grants: &BTreeMap<String, Vec<String>>) -> bool {
    grants.values().any(|s| s.iter().any(|x| NATIVE_ALLOW_SCOPES.contains(&x.as_str())))
}

/// Every signing label (§1.4). None may be a prefix of another (a test checks).
pub const LABELS: &[&str] = &[
    "orch/v1 req\0", "orch/v1 enroll-pop\0", "orch/v1 decide\0", "orch/v1 batch\0", "orch/v1 control\0",
    "orch/v1 revise\0", "orch/v1 done\0", "orch/v1 inbox\0", "orch/v1 need\0", "orch/v1 resolve\0",
    "orch/v1 chat\0", "orch/v1 revoke\0", "orch/v1 permission\0", "orch/v1 kill-all\0", "orch/v1 chat-op\0",
    "orch/v1 setting\0", "orch/v1 spend\0", "orch/v1 setreq\0", "orch/v1 pipeline-decide\0", "orch/v1 pipeline-pick\0",
];

/// The client kind a shared workspace's guest is paired as (docs/plan-shared-workspaces-v2.md
/// §2.3). The kind, not the transport, decides what a client reaches: a `guest` client
/// reaches only the v1 rows whose GUEST column opens them, never as the user (I4, I15).
pub const GUEST_KIND: &str = "guest";

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Client {
    pub id: String,
    /// Typed by the user in the window (S14).
    pub name: String,
    /// "pc" (a program on this PC) or "phone" (a phone (companion app)); `GUEST_KIND` for
    /// a shared workspace's guest.
    pub kind: String,
    /// Request auth key, X9.63 uncompressed, standard base64.
    pub read_key: String,
    /// A phone's Secure Enclave key (intents, 0.7.2). Never equal to read_key.
    pub sign_key: Option<String>,
    pub fingerprint: String,
    /// Workspace id (or "*") to scopes.
    pub grants: BTreeMap<String, Vec<String>>,
    pub created_at: i64,
    pub last_used_at: i64,
    pub suspect_since: Option<i64>,
    pub revoked_at: Option<i64>,
    /// Allow was pressed with hardware input in the native dialog (0.7.2). Only such a
    /// client's sign_key may sign intents: a key paired under 0.7.1's web Allow never can,
    /// so those phones pair again (external review C3). Bound into the enrolment record.
    pub native_allow: bool,
    /// "Chat by intent only" (external review C1.5): every request-auth chat write from this client
    /// answers `401 intent_required`. On by default for "Phone (companion app)", off for
    /// "Program on this PC"; changed only in the window. Each change is a
    /// `CLIENT_CHAT_INTENT` audit line, and the last one wins over state.json at startup.
    pub chat_intent_only: bool,
    /// Replace (§1.3 step 7): the phone client this one replaces. The old one stays live
    /// until this one's first authenticated request, which revokes it (and every other try
    /// carrying the same target) and clears this field, in one state write.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    /// No matching CLIENT_ENROLLED audit line at startup (state.json edited outside the
    /// app, §1.8): refused until paired again. Never saved; recomputed at each start.
    #[serde(skip)]
    pub unverified: bool,
}

impl Client {
    /// The scopes this client holds in workspace `ws_id`: its own grant plus `"*"`. Every
    /// scope implies `status` (S5).
    pub fn scopes_in(&self, ws_id: &str) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for k in [ws_id, "*"] {
            for s in self.grants.get(k).into_iter().flatten() {
                if !out.contains(s) {
                    out.push(s.clone());
                }
            }
        }
        if !out.is_empty() && !out.iter().any(|s| s == "status") {
            out.push("status".into());
        }
        out
    }

    pub fn has(&self, ws_id: &str, scope: &str) -> bool {
        self.scopes_in(ws_id).iter().any(|s| s == scope)
    }

    /// Does the client hold anything for this workspace (so it may learn it exists)?
    pub fn sees(&self, ws_id: &str) -> bool {
        !self.scopes_in(ws_id).is_empty()
    }

    /// The `"*"` read grant (events with no workspace, settings: §3.9).
    pub fn reads_all(&self) -> bool {
        self.grants.get("*").is_some_and(|s| s.iter().any(|x| x == "read"))
    }

    /// The line written to the app audit log on enrolment, binding the id to both keys.
    pub fn enrolled_line(&self) -> String {
        self.binding_line("CLIENT_ENROLLED")
    }

    /// The line written when the window changes this client's grants (Edit access): the
    /// same binding as `enrolled_line`, under its own verb. The last of the two for an id
    /// is the one `clients_verify` checks.
    pub fn grants_line(&self) -> String {
        self.binding_line("CLIENT_GRANTS")
    }

    fn binding_line(&self, verb: &str) -> String {
        format!("{verb} {} fp={} keys={} by=user{}", self.id, self.fingerprint, keys_hash(&self.read_key, self.sign_key.as_deref()), if self.native_allow { " allow=native" } else { "" })
    }

    /// What the window and `GET /me` show: never a key.
    pub fn public_json(&self) -> serde_json::Value {
        serde_json::json!({
            "id": self.id, "name": self.name, "kind": self.kind, "fingerprint": self.fingerprint,
            "has_sign_key": self.sign_key.is_some(), "native_allow": self.native_allow, "grants": self.grants,
            "chat_intent_only": self.chat_intent_only,
            "created_at": self.created_at, "last_used_at": self.last_used_at,
            "suspect_since": self.suspect_since, "revoked_at": self.revoked_at, "unverified": self.unverified,
        })
    }
}

/// The first 16 hex of SHA-256 over both keys: what the enrolment audit line binds.
pub fn keys_hash(read_key: &str, sign_key: Option<&str>) -> String {
    let h = Sha256::digest(format!("{read_key}\n{}", sign_key.unwrap_or("")).as_bytes());
    h.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// `n` random Crockford base32 characters.
pub fn random_crockford(n: usize) -> String {
    use rand::Rng;
    let mut r = rand::rng();
    (0..n).map(|_| CROCKFORD[r.random_range(0..32)] as char).collect()
}

/// 16 random bytes in Crockford base32 (26 characters): made once per install.
pub fn new_install_id() -> String {
    let b: [u8; 16] = rand::random();
    let mut bits = u128::from_be_bytes(b);
    let mut out = vec![0u8; 26];
    // 128 bits = 25 groups of 5 plus 3 bits; the first character holds the top 3 bits.
    for i in (0..26).rev() {
        out[i] = CROCKFORD[(bits & 31) as usize];
        bits >>= 5;
    }
    String::from_utf8(out).unwrap()
}

pub fn new_client_id() -> String {
    format!("c_{}", random_crockford(8))
}

/// `lp(x)`: a u32 big-endian length, then the bytes (§1.4).
pub fn lp(out: &mut Vec<u8>, x: &[u8]) {
    out.extend_from_slice(&(x.len() as u32).to_be_bytes());
    out.extend_from_slice(x);
}

/// `label ‖ lp(install_id) ‖ lp(client) ‖ lp(each part)`.
pub fn signing_string(label: &str, install_id: &str, client: &str, parts: &[&str]) -> Vec<u8> {
    debug_assert!(LABELS.contains(&label));
    let mut out = label.as_bytes().to_vec();
    lp(&mut out, install_id.as_bytes());
    lp(&mut out, client.as_bytes());
    for p in parts {
        lp(&mut out, p.as_bytes());
    }
    out
}

/// The request-auth string (§1.5). `target` is the raw request target; `body_hash` the
/// lowercase SHA-256 hex of the raw body.
pub fn req_string(install_id: &str, client: &str, method: &str, target: &str, body_hash: &str, ts: &str, nonce: &str) -> Vec<u8> {
    signing_string("orch/v1 req\0", install_id, client, &[method, target, body_hash, ts, nonce])
}

/// The enrolment proof-of-possession string (§1.3): there's no client id yet, so the
/// challenge takes its slot after the install id.
pub fn enroll_pop_string(install_id: &str, challenge: &str, dev: &str, read_key: &str, sign_key: Option<&str>) -> Vec<u8> {
    let mut out = b"orch/v1 enroll-pop\0".to_vec();
    lp(&mut out, install_id.as_bytes());
    lp(&mut out, challenge.as_bytes());
    lp(&mut out, dev.as_bytes());
    lp(&mut out, read_key.as_bytes());
    lp(&mut out, sign_key.unwrap_or("").as_bytes());
    out
}

fn b64_std(s: &str) -> Option<Vec<u8>> {
    base64::engine::general_purpose::STANDARD.decode(s).ok()
}

/// A 65-byte uncompressed P-256 point in standard base64, checked.
pub fn parse_key(b64: &str) -> Result<Vec<u8>, String> {
    let bytes = b64_std(b64).ok_or("a key isn't standard base64")?;
    if bytes.len() != 65 || bytes[0] != 4 {
        return Err("a key must be a 65-byte uncompressed P-256 point (X9.63)".into());
    }
    p256::ecdsa::VerifyingKey::from_sec1_bytes(&bytes).map_err(|_| "a key isn't a valid P-256 point".to_string())?;
    Ok(bytes)
}

/// Verify a DER ECDSA P-256/SHA-256 signature (standard base64) over `msg`. High-S
/// signatures verify too: nothing keys on signature bytes (§1.4).
pub fn verify(key_b64: &str, msg: &[u8], sig_b64: &str) -> bool {
    let (Some(key), Some(sig)) = (b64_std(key_b64), b64_std(sig_b64)) else { return false };
    let Ok(vk) = p256::ecdsa::VerifyingKey::from_sec1_bytes(&key) else { return false };
    let Ok(sig) = p256::ecdsa::Signature::from_der(&sig) else { return false };
    // p256 refuses high-S in `verify`; normalise so either form of the same signature passes.
    let sig = sig.normalize_s().unwrap_or(sig);
    vk.verify(msg, &sig).is_ok()
}

/// The bundle a program returns (§1.3). Unknown fields refuse it (R8).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bundle {
    pub v: u32,
    pub dev: String,
    pub read_key: String,
    #[serde(default)]
    pub sign_key: Option<String>,
    pub pop_r: String,
    #[serde(default)]
    pub pop_s: Option<String>,
}

/// A bundle that passed every check, waiting for the user's Allow.
#[derive(Clone, Debug)]
pub struct Checked {
    pub dev: String,
    pub read_key: String,
    pub sign_key: Option<String>,
    pub fingerprint: String,
}

impl Checked {
    /// The same device (review-qr LOW 1): the same `dev`, `read_key` and `sign_key`, whatever
    /// the signature bytes (an ECDSA signature can be altered and still verify).
    pub fn same_device(&self, o: &Checked) -> bool {
        self.dev == o.dev && self.read_key == o.read_key && self.sign_key == o.sign_key
    }
}

/// Check a pasted bundle against the live challenge (§1.3 step 3).
pub fn check_bundle(raw: &str, install_id: &str, challenge: &str) -> Result<Checked, String> {
    let b: Bundle = serde_json::from_str(raw.trim()).map_err(|e| format!("that isn't a pairing bundle: {e}"))?;
    check_parsed(&b, install_id, challenge)
}

/// The cheap checks of a parsed bundle (no signature verified): version, `dev`, the keys.
/// Returns the keys' bytes (read, sign).
pub fn precheck(b: &Bundle) -> Result<(Vec<u8>, Option<Vec<u8>>), String> {
    if b.v != 1 {
        return Err("unknown bundle version".into());
    }
    if b.dev.is_empty() || b.dev.len() > 64 || !b.dev.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)) {
        return Err("dev must be 1-64 letters, digits, - _ or .".into());
    }
    let rk = parse_key(&b.read_key)?;
    let sk = match &b.sign_key {
        Some(s) => Some(parse_key(s)?),
        None => None,
    };
    if sk.as_ref().is_some_and(|sk| *sk == rk) {
        return Err("read_key and sign_key must be different keys".into());
    }
    if sk.is_some() != b.pop_s.is_some() {
        return Err("pop_s goes with sign_key, and only with it".into());
    }
    Ok((rk, sk))
}

/// Check a parsed bundle: `precheck`, then both proofs against this install and challenge.
pub fn check_parsed(b: &Bundle, install_id: &str, challenge: &str) -> Result<Checked, String> {
    let (rk, sk) = precheck(b)?;
    let msg = enroll_pop_string(install_id, challenge, &b.dev, &b.read_key, b.sign_key.as_deref());
    if !verify(&b.read_key, &msg, &b.pop_r) {
        return Err("the read_key proof doesn't verify (wrong or expired challenge?)".into());
    }
    if let (Some(k), Some(p)) = (&b.sign_key, &b.pop_s) {
        if !verify(k, &msg, p) {
            return Err("the sign_key proof doesn't verify (wrong or expired challenge?)".into());
        }
    }
    let fingerprint = crate::phone::fingerprint(sk.as_deref().unwrap_or(&rk));
    Ok(Checked { dev: b.dev.clone(), read_key: b.read_key.clone(), sign_key: b.sign_key.clone(), fingerprint })
}

/// Check the grants the window sends with Allow: known workspaces (or `"*"`), this
/// release's scopes only (S17), `chat` never for `"*"` (S3), and `decide` only for a
/// client with a phone's sign_key (§1.2). Empty entries are dropped.
pub fn check_grants(grants: &BTreeMap<String, Vec<String>>, known_ws: &[String], has_sign_key: bool) -> Result<BTreeMap<String, Vec<String>>, String> {
    let mut out = BTreeMap::new();
    for (ws, scopes) in grants {
        if ws != "*" && !known_ws.contains(ws) {
            return Err(format!("unknown workspace {ws}"));
        }
        let mut list: Vec<String> = vec![];
        for s in scopes {
            if !SCOPES.contains(&s.as_str()) {
                return Err(format!("the scope {s} can't be granted in this release"));
            }
            if NATIVE_ALLOW_SCOPES.contains(&s.as_str()) && !has_sign_key {
                return Err(format!("{s} needs a phone's key: pair it as Phone (companion app)"));
            }
            if s == "chat" && ws == "*" {
                return Err("chat is granted per workspace only, never for all workspaces".into());
            }
            if !list.contains(s) {
                list.push(s.clone());
            }
        }
        if !list.is_empty() {
            out.insert(ws.clone(), list);
        }
    }
    if out.is_empty() {
        return Err("tick at least one scope".into());
    }
    Ok(out)
}

/// "All permissions" (the window's tick grid): every scope a client of this kind may hold,
/// on every row. Each workspace row gets them all, chat included (chat is per workspace);
/// the `"*"` row gets them all but chat (S3). A program on this PC gets no decide,
/// settings or spend (they need a phone's key).
pub fn all_grants(ws_ids: &[String], phone: bool) -> BTreeMap<String, Vec<String>> {
    let scopes = |chat: bool| SCOPES.iter().filter(|s| (phone || !NATIVE_ALLOW_SCOPES.contains(s)) && (chat || **s != "chat")).map(|s| s.to_string()).collect::<Vec<_>>();
    let mut out = BTreeMap::from([("*".to_string(), scopes(false))]);
    for w in ws_ids {
        out.insert(w.clone(), scopes(true));
    }
    out
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use p256::ecdsa::{signature::Signer, Signature, SigningKey};

    pub fn key(seed: u8) -> (SigningKey, String) {
        let d: Vec<u8> = (0..32u8).map(|i| i.wrapping_add(seed)).collect();
        let sk = SigningKey::from_slice(&d).unwrap();
        let pk = base64::engine::general_purpose::STANDARD.encode(sk.verifying_key().to_encoded_point(false).as_bytes());
        (sk, pk)
    }

    pub fn sign(sk: &SigningKey, msg: &[u8]) -> String {
        let s: Signature = sk.sign(msg);
        base64::engine::general_purpose::STANDARD.encode(s.to_der().as_bytes())
    }

    pub fn bundle(install: &str, challenge: &str, r: &(SigningKey, String), s: Option<&(SigningKey, String)>) -> String {
        let msg = enroll_pop_string(install, challenge, "dev1", &r.1, s.map(|s| s.1.as_str()));
        let mut v = serde_json::json!({"v": 1, "dev": "dev1", "read_key": r.1, "pop_r": sign(&r.0, &msg)});
        if let Some(s) = s {
            v["sign_key"] = serde_json::json!(s.1);
            v["pop_s"] = serde_json::json!(sign(&s.0, &msg));
        }
        v.to_string()
    }

    #[test]
    fn labels_are_prefix_free() {
        for a in LABELS {
            assert!(a.ends_with('\0'));
            for b in LABELS {
                if a != b {
                    assert!(!b.starts_with(a), "{a:?} is a prefix of {b:?}");
                }
            }
        }
    }

    #[test]
    fn install_ids_and_challenges_are_crockford() {
        let id = new_install_id();
        assert_eq!(id.len(), 26);
        assert!(id.bytes().all(|c| CROCKFORD.contains(&c)));
        assert_ne!(id, new_install_id());
        let c = random_crockford(10);
        assert_eq!(c.len(), 10);
        let cid = new_client_id();
        assert!(cid.starts_with("c_") && cid.len() == 10);
    }

    #[test]
    fn a_good_bundle_checks_and_fingerprints_the_sign_key() {
        let (r, s) = (key(1), key(2));
        let c = check_bundle(&bundle("INST", "CHAL", &r, Some(&s)), "INST", "CHAL").unwrap();
        assert_eq!(c.fingerprint, crate::phone::fingerprint(&parse_key(&s.1).unwrap()));
        let c = check_bundle(&bundle("INST", "CHAL", &r, None), "INST", "CHAL").unwrap();
        assert_eq!(c.fingerprint, crate::phone::fingerprint(&parse_key(&r.1).unwrap()));
    }

    #[test]
    fn bad_bundles_are_refused() {
        let (r, s) = (key(1), key(2));
        // A wrong (or expired, i.e. replaced) challenge.
        assert!(check_bundle(&bundle("INST", "OTHER", &r, None), "INST", "CHAL").is_err());
        assert!(check_bundle(&bundle("OTHER", "CHAL", &r, None), "INST", "CHAL").is_err());
        // Equal keys.
        assert!(check_bundle(&bundle("INST", "CHAL", &r, Some(&r)), "INST", "CHAL").unwrap_err().contains("different"));
        // Unknown fields.
        let mut v: serde_json::Value = serde_json::from_str(&bundle("INST", "CHAL", &r, Some(&s))).unwrap();
        v["name"] = serde_json::json!("x");
        assert!(check_bundle(&v.to_string(), "INST", "CHAL").unwrap_err().contains("unknown field"));
        // A sign_key without its proof.
        let mut v: serde_json::Value = serde_json::from_str(&bundle("INST", "CHAL", &r, Some(&s))).unwrap();
        v.as_object_mut().unwrap().remove("pop_s");
        assert!(check_bundle(&v.to_string(), "INST", "CHAL").is_err());
    }

    #[test]
    fn high_s_signatures_verify() {
        let (sk, pk) = key(3);
        let msg = b"orch/v1 req\0hello";
        let sig: Signature = sk.sign(msg);
        let low = sig.normalize_s().unwrap_or(sig);
        let (r, s) = low.split_scalars();
        let high = Signature::from_scalars(r, -*s).unwrap();
        assert_ne!(low.to_der().as_bytes(), high.to_der().as_bytes());
        for sg in [low, high] {
            let b = base64::engine::general_purpose::STANDARD.encode(sg.to_der().as_bytes());
            assert!(verify(&pk, msg, &b));
        }
        assert!(!verify(&pk, b"other", &sign(&sk, msg)));
    }

    #[test]
    fn grants_take_only_this_releases_scopes_no_star_chat_and_decide_needs_a_phone() {
        let known = vec!["orchestrator-a".to_string()];
        let g = |ws: &str, s: &[&str]| BTreeMap::from([(ws.to_string(), s.iter().map(|x| x.to_string()).collect::<Vec<_>>())]);
        assert!(check_grants(&g("orchestrator-a", &["read", "chat"]), &known, false).is_ok());
        assert!(check_grants(&g("*", &["status", "read"]), &known, false).is_ok());
        assert!(check_grants(&g("*", &["chat"]), &known, true).unwrap_err().contains("per workspace"));
        assert!(check_grants(&g("orchestrator-a", &["decide"]), &known, false).unwrap_err().contains("phone"));
        assert!(check_grants(&g("orchestrator-a", &["decide"]), &known, true).is_ok());
        assert!(check_grants(&g("orchestrator-a", &["admin"]), &known, true).is_err());
        // 0.7.3: settings and spend need a phone's key too.
        assert!(check_grants(&g("orchestrator-a", &["spend", "settings"]), &known, true).is_ok());
        assert!(check_grants(&g("orchestrator-a", &["spend"]), &known, false).unwrap_err().contains("phone"));
        assert!(check_grants(&g("*", &["settings"]), &known, false).unwrap_err().contains("phone"));
        assert!(check_grants(&g("orchestrator-b", &["read"]), &known, false).is_err());
        assert!(check_grants(&g("orchestrator-a", &[]), &known, false).is_err());
    }

    #[test]
    fn scopes_imply_status_only() {
        let c = Client { grants: BTreeMap::from([("A".to_string(), vec!["stop".to_string()]), ("*".to_string(), vec!["status".to_string()])]), ..Default::default() };
        assert!(c.has("A", "status") && c.has("A", "stop") && !c.has("A", "read"));
        assert!(c.has("B", "status") && !c.has("B", "stop"));
        let c = Client { grants: BTreeMap::from([("A".to_string(), vec!["read".to_string()])]), ..Default::default() };
        assert!(!c.sees("B"));
    }
}
