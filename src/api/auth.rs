//! Authentication for the public API, and the checks the legacy phone routes share with it.
//!
//! `ClientProof` has private fields, so only this file can build one, and it builds one only
//! after a signature check passes. In 0.7.0 the only proofs are from legacy phones (the
//! `atlas-orch/v1|…` strings on /api/business); request auth and intents come in 0.7.1/0.7.2.

use crate::phone::{DecideRequest, ItemNow, Phone, Refusal, Signed};
use subtle::ConstantTimeEq;

/// At most this many live nonces per key. When it's full, new signed requests are refused
/// (429 `nonce_cache_full`); live nonces are never evicted (design §1.7, R5).
pub const NONCE_CAP: usize = 4096;

/// Constant-time equality for tokens, secrets, fingerprints and hashes (design §1.4, R4).
/// Only the length can leak, and every value compared here has a fixed, public length.
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// A verified signer. Built only in this file, after its checks.
#[derive(Clone, Debug)]
pub struct ClientProof {
    via: String,
    fingerprint: String,
    kind: ProofKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofKind {
    /// A legacy phone's signature over an `atlas-orch/v1|…` string.
    LegacyPhone,
    /// Only the shared token (an unsigned legacy pause): it may stop, nothing more, and it
    /// counts as the agent's.
    TokenOnly,
}

impl ClientProof {
    /// What audit lines and events record: `phone:<fp>` (plus any note).
    pub fn via(&self) -> String {
        self.via.clone()
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    pub fn kind(&self) -> ProofKind {
        self.kind
    }

    /// The same proof with a note added to its `via` (the revision a decision approves).
    pub(super) fn with_note(mut self, note: &str) -> ClientProof {
        self.via = format!("{} {note}", self.via);
        self
    }

    fn legacy(phone: &Phone) -> ClientProof {
        ClientProof { via: format!("phone:{}", phone.fingerprint), fingerprint: phone.fingerprint.clone(), kind: ProofKind::LegacyPhone }
    }
}

/// The holder of the shared token on the legacy pause route, unsigned: it may stop
/// (stopping is always safe) and counts as the agent's (`by=agent via=phone`). For the
/// pause route only: decide, done and every resume refuse it (`By::may_start`).
pub(crate) fn token_only() -> ClientProof {
    ClientProof { via: "phone".into(), fingerprint: String::new(), kind: ProofKind::TokenOnly }
}

/// A signed timestamp must be at least one second after the app started (design §1.6 step
/// 7): a request signed before a restart can't be replayed after it, whatever the nonce
/// store says.
pub fn after_start(ts: i64, started_s: i64) -> Result<(), Refusal> {
    if ts < started_s + 1 {
        return Err((401, "stale_ts", "ts is from before Orchestrator started: sign again".into()));
    }
    Ok(())
}

/// Room for one more nonce for this key, or 429 (nothing is evicted). `ats` are the times of
/// the key's live nonces; the refusal says when the oldest one expires (`retry_after`).
pub fn nonce_room(ats: &[f64], now: f64) -> Result<(), Refusal> {
    if ats.len() >= NONCE_CAP {
        let oldest = ats.iter().copied().fold(f64::INFINITY, f64::min);
        let wait = (oldest + crate::phone::NONCE_KEEP_S - now).ceil().max(1.0) as u64;
        return Err((429, "nonce_cache_full", format!("too many signed requests from this device in the last 15 minutes: retry after {wait} s")));
    }
    Ok(())
}

/// The `Retry-After` seconds a refusal carries (only `nonce_cache_full` has one).
pub fn retry_after(r: &Refusal) -> Option<u64> {
    if r.1 != "nonce_cache_full" {
        return None;
    }
    r.2.rsplit("retry after ").next()?.split(' ').next()?.parse().ok()
}

/// A legacy signed control request (unpause, pause, manual Done): every check in
/// phone::check_signed, then the start rule. Returns the phone and its proof; the caller
/// records the nonce before acting.
pub fn legacy_signed(phones: &[Phone], s: &Signed, message: &str, now: f64, started_s: i64, nonce_used: bool) -> Result<(Phone, ClientProof), Refusal> {
    let phone = crate::phone::check_signed(phones, s, message, now, nonce_used)?;
    after_start(s.ts, started_s)?;
    Ok((phone.clone(), ClientProof::legacy(phone)))
}

/// A legacy signed decision: every check in phone::check_decide, then the start rule.
/// `revision` is the draft an approval approves (it goes in the proof's `via`).
pub fn legacy_decide(phones: &[Phone], req: &DecideRequest, ws_id: &str, item: Option<ItemNow>, now: f64, started_s: i64, nonce_used: bool, revision: Option<&str>) -> Result<(Phone, ClientProof), Refusal> {
    let phone = crate::phone::check_decide(phones, req, ws_id, item, now, nonce_used)?;
    after_start(req.ts, started_s)?;
    let proof = ClientProof::legacy(phone);
    let proof = match revision {
        Some(r) if req.decision == "approve" => proof.with_note(&format!("revision={r}")),
        _ => proof,
    };
    Ok((phone.clone(), proof))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_time_compare_is_equality() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"abcd"));
        assert!(ct_eq(b"", b""));
    }

    #[test]
    fn the_start_rule_needs_one_second_after_start() {
        assert_eq!(after_start(1000, 1000).unwrap_err().1, "stale_ts");
        assert_eq!(after_start(999, 1000).unwrap_err().1, "stale_ts");
        assert!(after_start(1001, 1000).is_ok());
    }

    #[test]
    fn a_full_nonce_cache_refuses_with_429_and_retry_after() {
        let now = 10_000.0;
        let mut ats = vec![now - 100.0; NONCE_CAP - 1];
        assert!(nonce_room(&ats, now).is_ok());
        ats.push(now - 300.0); // the oldest: it expires in 900 - 300 = 600 s
        let e = nonce_room(&ats, now).unwrap_err();
        assert_eq!((e.0, e.1), (429, "nonce_cache_full"));
        assert_eq!(retry_after(&e), Some(600));
        assert_eq!(retry_after(&(401, "bad_signature", "x".into())), None);
    }
}
