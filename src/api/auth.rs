//! Authentication for the public API, and the checks the legacy phone routes share with it.
//!
//! `ClientProof` has private fields, so only this file can build one, and it builds one only
//! after a signature check passes. In 0.7.0 the only proofs are from legacy phones (the
//! `legacy-prefix|…` strings on /api/business); request auth and intents come in 0.7.1/0.7.2.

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
///
/// `K` says what the proof may be used for. `ClientProof` (= `ClientProof<Signer>`) is every
/// proof but a "you" chat one: it goes in `By::Client` and reaches the decision, revision,
/// done, inbox, unpause, kill switch, permission, setting-request, alert, resolve and revoke
/// functions, each of which checks its own kind at its route. A verified `chat` or `chat_op`
/// intent yields `ClientProof<Chat>` instead (§0.7.2b "What 'you' chat can't do"): only the
/// chat functions take it, there's no way to turn it into a `By`, so passing one to a
/// decision function doesn't compile.
#[derive(Clone, Debug)]
pub struct ClientProof<K = Signer> {
    via: String,
    fingerprint: String,
    kind: ProofKind,
    /// The paired client's name (typed by the user in the window), for v1 requests.
    name: String,
    _use: std::marker::PhantomData<K>,
}

/// The default proof use: anything but "you" chat.
#[derive(Clone, Copy, Debug)]
pub struct Signer;

/// A verified `chat` or `chat_op` intent: "you" chat only (send, edit, ordinary answer,
/// Needs you answer of a non-alert entry, thread create, handoff).
#[derive(Clone, Copy, Debug)]
pub struct Chat;

/// The intent kinds whose proof is `ClientProof<Chat>`.
pub const CHAT_KINDS: [&str; 2] = ["chat", "chat_op"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProofKind {
    /// A legacy phone's signature over an `legacy-prefix|…` string.
    LegacyPhone,
    /// Only the shared token (an unsigned legacy pause): it may stop, nothing more, and it
    /// counts as the agent's.
    TokenOnly,
    /// A v1 client's request signature (`Orch-Sig`, §1.5) by its on-PC `read_key`: it may
    /// read, stop, act and chat "via client", never start anything (`By::may_start`).
    Request,
    /// A v1 client's phone-signed intent (`Orch-Intent`, §1.6) by its `sign_key`: the
    /// user's own, like the window.
    Intent,
}

impl<K> ClientProof<K> {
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

    /// The paired client's name ("" for phones and the shared token).
    pub fn name(&self) -> &str {
        &self.name
    }
}

impl ClientProof {
    /// The same proof with a note added to its `via` (the revision a decision approves).
    pub(super) fn with_note(mut self, note: &str) -> ClientProof {
        self.via = format!("{} {note}", self.via);
        self
    }

    fn legacy(phone: &Phone) -> ClientProof {
        ClientProof { via: format!("phone:{}", phone.fingerprint), fingerprint: phone.fingerprint.clone(), kind: ProofKind::LegacyPhone, name: String::new(), _use: std::marker::PhantomData }
    }
}

/// The holder of the shared token on the legacy pause route, unsigned: it may stop
/// (stopping is always safe) and counts as the agent's (`by=agent via=phone`). For the
/// pause route only: decide, done and every resume refuse it (`By::may_start`).
pub(crate) fn token_only() -> ClientProof {
    ClientProof { via: "phone".into(), fingerprint: String::new(), kind: ProofKind::TokenOnly, name: String::new(), _use: std::marker::PhantomData }
}

// ---- v1 request authentication (design §1.5, §1.7) ----

use super::clients::{req_string, verify, Client};
use super::intents::{parse_orch_intent, IntentHeader};
use std::collections::HashMap;
use std::sync::Mutex;

/// `ts` window for request auth: `now − 120 ≤ ts ≤ now + 5` (R3).
pub const TS_PAST_S: i64 = 120;
pub const TS_FUTURE_S: i64 = 5;

/// True when `ts` is inside `n − TS_PAST_S ..= n + TS_FUTURE_S` (`n` = server seconds).
fn ts_in_window(ts: i64, n: i64) -> bool {
    !(ts < n - TS_PAST_S || ts > n + TS_FUTURE_S)
}
/// The message of the one pre-signature refusal (`Guard::refuse_sig`): fixed, so every such
/// body is the same bytes apart from `request_id`.
pub const SIG_REFUSED: &str = "the signature doesn't verify";
/// Bad signatures that mark a client suspect, and over how long (S1).
pub const SUSPECT_BAD: usize = 10;
pub const SUSPECT_WINDOW_S: f64 = 300.0;

/// A parsed `Authorization: Orch-Sig v=1,client=,ts=,nonce=,sig=` header.
#[derive(Clone, Debug, PartialEq)]
pub struct SigHeader {
    pub client: String,
    pub ts: String,
    pub nonce: String,
    pub sig: String,
}

fn bad_header(why: &str) -> Refusal {
    (401, "bad_auth_header", format!("bad Authorization header: {why} (expected Orch-Sig v=1,client=…,ts=…,nonce=…,sig=…)"))
}

/// Parse the Authorization header strictly (R8, B2): exactly once, fields in order, no
/// spaces or repeats, each field's own charset. `values` are every Authorization header sent.
pub fn parse_orch_sig(values: &[&[u8]]) -> Result<SigHeader, Refusal> {
    let raw = match values {
        [] => return Err((401, "client_auth_required", "sign the request: Authorization: Orch-Sig … (design §1.5)".into())),
        [one] => *one,
        _ => return Err(bad_header("sent more than once")),
    };
    let raw = std::str::from_utf8(raw).map_err(|_| bad_header("not ASCII"))?;
    let rest = raw.strip_prefix("Orch-Sig ").ok_or_else(|| bad_header("not Orch-Sig"))?;
    let parts: Vec<&str> = rest.split(',').collect();
    let names = ["v", "client", "ts", "nonce", "sig"];
    if parts.len() != names.len() {
        return Err(bad_header("wrong number of fields"));
    }
    let mut vals = vec![];
    for (p, n) in parts.iter().zip(names) {
        let v = p.strip_prefix(n).and_then(|r| r.strip_prefix('=')).ok_or_else(|| bad_header(&format!("expected {n}= here")))?;
        vals.push(v);
    }
    let all = |s: &str, f: fn(u8) -> bool| s.bytes().all(f);
    if vals[0] != "1" {
        return Err(bad_header("v must be 1"));
    }
    let id = vals[1].strip_prefix("c_").unwrap_or("");
    if !(6..=16).contains(&id.len()) || !all(id, |c| c.is_ascii_digit() || c.is_ascii_uppercase()) {
        return Err(bad_header("client must be c_ and 6-16 of 0-9 A-Z"));
    }
    if !(1..=12).contains(&vals[2].len()) || !all(vals[2], |c| c.is_ascii_digit()) || (vals[2].len() > 1 && vals[2].starts_with('0')) {
        return Err(bad_header("ts must be 1-12 digits"));
    }
    if !(16..=128).contains(&vals[3].len()) || !all(vals[3], |c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') {
        return Err(bad_header("nonce must be 16-128 of A-Z a-z 0-9 - _"));
    }
    if vals[4].is_empty() || vals[4].len() > 200 || !all(vals[4], |c| c.is_ascii_alphanumeric() || c == b'+' || c == b'/' || c == b'=') {
        return Err(bad_header("sig must be standard base64, at most 200 characters"));
    }
    Ok(SigHeader { client: vals[1].into(), ts: vals[2].into(), nonce: vals[3].into(), sig: vals[4].into() })
}

/// What a request is, for rate limits and the nonce rules (§1.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    /// GETs: checked against the nonce cache, never stored.
    Read,
    /// Writes: nonce stored; a full cache refuses.
    Write,
    /// Stops: nonce stored when there's room, never refused for a full cache.
    Stop,
    /// Phone intents: their own sign_key cache, 30 a minute, never "cache full" (§1.7).
    Intent,
}

/// A token bucket: `rate` per second, at most `burst`.
#[derive(Clone, Copy, Debug)]
struct Bucket {
    tokens: f64,
    at: f64,
}

/// (per second, burst) for each class (§1.7). Stops are never limited below 1/s.
fn limits(class: Class) -> (f64, f64) {
    match class {
        Class::Read => (20.0, 60.0),
        Class::Write => (2.0, 6.0),
        Class::Stop => (2.0, 10.0),
        Class::Intent => (0.5, 30.0),
    }
}

/// Unknown client ids share one small bucket, so a probe can't flood anything (§1.7).
const UNKNOWN_LIMIT: (f64, f64) = (2.0, 10.0);

struct NonceEntry {
    at: f64,
    /// method + body hash: a retry of the same write gets the stored reply (S12).
    what: String,
    reply: Option<(u16, Vec<u8>)>,
}

/// The v1 guard's memory: nonces per key, rate-limit buckets, bad-signature counts. In
/// memory only: the start + 1 s rule covers restarts.
#[derive(Default)]
pub struct Guard {
    nonces: Mutex<HashMap<String, HashMap<String, NonceEntry>>>,
    buckets: Mutex<HashMap<(String, Class), Bucket>>,
    bad: Mutex<HashMap<String, Vec<f64>>>,
    /// Tests only: pins the clock the rate-limit buckets see, so a refill can't depend on timing.
    #[cfg(test)]
    pub(crate) bucket_clock: Mutex<Option<f64>>,
}

/// A request that passed authentication.
pub struct Authed {
    pub client: Client,
    pub proof: ClientProof,
    /// The stored first reply to this exact write (idempotent retry, S12): send it again.
    pub replay: Option<(u16, Vec<u8>)>,
    /// Where to store this write's reply once it has run.
    pub nonce_key: Option<(String, String)>,
    /// A `guest`-kind client's proof (I15): `Ctx::by()` is then `By::Peer`, never `By::Client`.
    // V1 removes this cfg(test) (`src/remote/` is test-only until then).
    #[cfg(test)]
    pub peer: Option<crate::remote::proof::PeerProof>,
}

/// An intent whose signature verified, waiting for its current-hash check (step 11). A
/// retry of an intent that already ran carries its stored reply instead of a proof.
pub struct IntentGrant {
    proof: Option<ClientProof>,
    /// The kind the signature verified under (its label): it picks the proof's type.
    kind: String,
    /// The signer is a `guest`-kind client: its intent is never consumed (I15 backstop).
    guest: bool,
    pub replay: Option<(u16, Vec<u8>)>,
    /// (cache key, nonce): where the reply is stored once the action ran.
    pub key: (String, String),
    what: String,
}

/// A refusal plus whether it was a bad signature that just made the client suspect.
pub struct Refused {
    pub refusal: Refusal,
    pub now_suspect: Option<String>,
    pub retry_after: Option<u64>,
}

impl From<Refusal> for Refused {
    fn from(r: Refusal) -> Self {
        Refused { refusal: r, now_suspect: None, retry_after: None }
    }
}

impl Guard {
    fn take(&self, key: &str, class: Class, (rate, burst): (f64, f64), now: f64) -> Result<(), Refused> {
        #[cfg(test)]
        let now = self.bucket_clock.lock().unwrap().unwrap_or(now);
        let mut b = self.buckets.lock().unwrap();
        let e = b.entry((key.to_string(), class)).or_insert(Bucket { tokens: burst, at: now });
        e.tokens = (e.tokens + (now - e.at).max(0.0) * rate).min(burst);
        e.at = now;
        if e.tokens >= 1.0 {
            e.tokens -= 1.0;
            Ok(())
        } else {
            let wait = ((1.0 - e.tokens) / rate).ceil().max(1.0) as u64;
            Err(Refused { refusal: (429, "rate_limited", format!("too many requests: retry after {wait} s")), now_suspect: None, retry_after: Some(wait) })
        }
    }

    /// Count a bad signature; returns true when it just crossed the suspect line.
    fn bad_sig(&self, id: &str, now: f64) -> bool {
        let mut b = self.bad.lock().unwrap();
        let v = b.entry(id.to_string()).or_default();
        v.retain(|t| now - t < SUSPECT_WINDOW_S);
        v.push(now);
        // Only the last SUSPECT_BAD matter, so the list never grows past that.
        if v.len() > SUSPECT_BAD {
            let extra = v.len() - SUSPECT_BAD;
            v.drain(..extra);
        }
        v.len() >= SUSPECT_BAD
    }

    /// Authenticate a v1 request (§1.5), in this order: header, a client that can sign,
    /// signature, not revoked, ts window, start + 1 s, rate limit, nonce. Everything before
    /// the signature gives the one `bad_signature` refusal (`refuse_sig`). `target` is the raw request
    /// target (path and query as received), `body` the raw body.
    #[allow(clippy::too_many_arguments)]
    pub fn authenticate(&self, clients: &[Client], install_id: &str, started_s: i64, auth: &[&[u8]], method: &str, target: &str, body: &[u8], class: Class, now: f64, transport: &super::Transport) -> Result<Authed, Refused> {
        let (c, h) = self.precheck(clients, auth, class, now)?;
        let body_hash: String = crate::phone::sha256_hex_bytes(body);
        let msg = req_string(install_id, &c.id, method, target, &body_hash, &h.ts, &h.nonce);
        self.finish(c, &h, &msg, method, target, &body_hash, class, started_s, now, transport)
    }

    /// The one refusal for an id that can't sign (unknown, unverified, no key) and for a
    /// signature that doesn't verify (live or revoked client): the same code and message,
    /// so a caller without the key learns nothing about the id (external red-team review, 0.7.2b).
    /// Every one of them takes from the shared unknown-id bucket, so its `Retry-After`
    /// (once the bucket is empty) is the same for all of them too.
    pub fn refuse_sig(&self, class: Class, now: f64, now_suspect: Option<String>) -> Refused {
        let retry_after = self.take("?", class, UNKNOWN_LIMIT, now).err().and_then(|e| e.retry_after);
        Refused { refusal: (401, "bad_signature", SIG_REFUSED.into()), now_suspect, retry_after }
    }

    /// After a valid signature only (so only the key's holder hears it): revoked, then the
    /// ts window and the start rule. A revoked client's requests also take from the
    /// unknown-id bucket, so a revoked id is no way around it.
    fn after_sig(&self, c: &Client, ts: &str, started_s: i64, class: Class, now: f64, past_hint: &str) -> Result<(), Refused> {
        if c.revoked_at.is_some() {
            let retry_after = self.take("?", class, UNKNOWN_LIMIT, now).err().and_then(|e| e.retry_after);
            return Err(Refused { refusal: (401, "revoked_client", "this client was revoked: drop its keys and pair again".into()), now_suspect: None, retry_after });
        }
        let ts: i64 = ts.parse().map_err(|_| bad_header("ts"))?;
        let n = now as i64;
        if !ts_in_window(ts, n) {
            return Err((401, "stale_ts", format!("ts is outside now-{TS_PAST_S}..now+{TS_FUTURE_S} s (server_time {n}): {past_hint}")).into());
        }
        after_start(ts, started_s)?;
        Ok(())
    }

    /// Everything that needs no body: the header and a client that can sign (known and
    /// verified). v1 runs this before it reads a body, so an unknown id costs no upload.
    /// Revoked and stale are told only after the signature (`finish`), so a caller without
    /// the key can't learn either.
    pub fn precheck<'c>(&self, clients: &'c [Client], auth: &[&[u8]], class: Class, now: f64) -> Result<(&'c Client, SigHeader), Refused> {
        let h = parse_orch_sig(auth)?;
        // The header's own format comes first, the same for every id.
        h.ts.parse::<i64>().map_err(|_| bad_header("ts"))?;
        match clients.iter().find(|c| ct_eq(c.id.as_bytes(), h.client.as_bytes())) {
            Some(c) if !c.unverified => Ok((c, h)),
            _ => Err(self.refuse_sig(class, now, None)),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(&self, c: &Client, h: &SigHeader, msg: &[u8], method: &str, target: &str, body_hash: &str, class: Class, started_s: i64, now: f64, transport: &super::Transport) -> Result<Authed, Refused> {
        let msg = msg.to_vec();
        if !verify(&c.read_key, &msg, &h.sig) {
            // A revoked client isn't made suspect (no heads-up for a client that's gone).
            let crossed = c.revoked_at.is_none() && self.bad_sig(&c.id, now) && c.suspect_since.is_none();
            return Err(self.refuse_sig(class, now, crossed.then(|| c.id.clone())));
        }
        self.after_sig(c, &h.ts, started_s, class, now, "check the clock and sign again")?;
        // The kind rule (I15): a `guest` client's signature counts only over the carrier of
        // the member it's pinned to, and then it's a guest (`By::Peer`), never `By::Client`.
        // Anywhere else (loopback has no `PeerCtx`) it's the one `bad_signature`.
        #[cfg(test)]
        let mut peer = None;
        if c.kind == super::clients::GUEST_KIND {
            match transport {
                super::Transport::Loopback => return Err(self.refuse_sig(class, now, None)),
                // V1 removes this cfg(test).
                #[cfg(test)]
                super::Transport::Peer(ctx) => {
                    peer = Some(crate::remote::proof::guest(ctx, &c.id, &c.kind, &c.name).ok_or_else(|| self.refuse_sig(class, now, None))?);
                }
            }
        }
        // Rate limits count only valid requests, so bad signatures made with another
        // client's id can't use up that client's allowance (suspect, never locked: S1).
        self.take(&c.id, class, limits(class), now)?;
        // Nonces: one cache per key (the read_key's here).
        let key = format!("{}:r", c.id);
        let what = format!("{method} {target} {body_hash}");
        let mut all = self.nonces.lock().unwrap();
        let cache = all.entry(key.clone()).or_default();
        cache.retain(|_, e| now - e.at < crate::phone::NONCE_KEEP_S);
        let proof = ClientProof { via: format!("client:{}", c.fingerprint), fingerprint: c.fingerprint.clone(), kind: ProofKind::Request, name: c.name.clone(), _use: std::marker::PhantomData };
        if let Some(e) = cache.get(&h.nonce) {
            // A retry of the same write within the window gets its first reply (S12).
            if class != Class::Read && e.what == what {
                if let Some(r) = &e.reply {
                    return Ok(Authed { client: c.clone(), proof, replay: Some(r.clone()), nonce_key: None, #[cfg(test)] peer });
                }
            }
            return Err((409, "replayed_nonce", "that nonce was already used: make a new one".into()).into());
        }
        let mut nonce_key = None;
        match class {
            Class::Read => {}
            Class::Write | Class::Stop | Class::Intent => {
                let ats: Vec<f64> = cache.values().map(|e| e.at).collect();
                match nonce_room(&ats, now) {
                    Ok(()) => {
                        cache.insert(h.nonce.clone(), NonceEntry { at: now, what, reply: None });
                        nonce_key = Some((key, h.nonce.clone()));
                    }
                    // A replayed stop only stops again: run it without storing its nonce.
                    Err(_) if class == Class::Stop => {}
                    Err(r) => {
                        let retry = retry_after(&r);
                        return Err(Refused { refusal: r, now_suspect: None, retry_after: retry });
                    }
                }
            }
        }
        Ok(Authed { client: c.clone(), proof, replay: None, nonce_key, #[cfg(test)] peer })
    }

    /// Intent checks that need no body (§1.6 steps 1–3): the header, the kind this route
    /// takes (any other kind is `bad_signature`, so a signature for one verb can't be used
    /// on another route; it depends on the header only, so it's told before the id is
    /// looked up), and a client that can sign (known, verified, with a sign_key). Every
    /// refusal about the id is the one `bad_signature` (`refuse_sig`); revoked, the native
    /// Allow and stale are told only after the signature (`intent_verify`).
    pub fn intent_precheck<'c>(&self, clients: &'c [Client], values: &[&[u8]], route_kinds: &[&str], now: f64) -> Result<(&'c Client, IntentHeader), Refused> {
        let h = parse_orch_intent(values)?;
        h.ts.parse::<i64>().map_err(|_| bad_header("ts"))?;
        if !route_kinds.contains(&h.kind.as_str()) {
            return Err((401, "bad_signature", format!("this route takes a {} intent, not {}", route_kinds.join(" or "), h.kind)).into());
        }
        match clients.iter().find(|c| ct_eq(c.id.as_bytes(), h.client.as_bytes())) {
            Some(c) if !c.unverified && c.sign_key.is_some() => Ok((c, h)),
            _ => Err(self.refuse_sig(Class::Intent, now, None)),
        }
    }

    /// Steps 8–10: the signature over `msg` (the string rebuilt from the body's typed
    /// fields); then, for the key's holder only, revoked, the native Allow, the ts window
    /// and the start rule; then the nonce unseen in the sign_key's cache (or a retry of the
    /// same intent, which gets its stored reply: only ever for a valid signature), then the
    /// rate limit (valid intents only, so bad signatures made with this id can't use up the
    /// phone's allowance: S1). Nothing is stored yet: the nonce is used up by
    /// `intent_consume`, after the current hashes.
    pub fn intent_verify(&self, c: &Client, h: &IntentHeader, msg: &[u8], what: &str, started_s: i64, now: f64) -> Result<IntentGrant, Refused> {
        let key = format!("{}:s", c.id);
        let sk = c.sign_key.as_deref().unwrap_or("");
        if !verify(sk, msg, &h.sig) {
            let crossed = c.revoked_at.is_none() && self.bad_sig(&c.id, now) && c.suspect_since.is_none();
            return Err(self.refuse_sig(Class::Intent, now, crossed.then(|| c.id.clone())));
        }
        self.after_sig(c, &h.ts, started_s, Class::Intent, now, "sign again")?;
        // Only a key paired through the native, hardware-only Allow may sign (C3).
        if !c.native_allow {
            return Err((401, "bad_signature", "this phone was paired before 0.7.2's native Allow: pair it again to sign intents".into()).into());
        }
        {
            let mut all = self.nonces.lock().unwrap();
            let cache = all.entry(key.clone()).or_default();
            cache.retain(|_, e| now - e.at < crate::phone::NONCE_KEEP_S);
            if let Some(e) = cache.get(&h.nonce) {
                if e.what == what {
                    if let Some(r) = &e.reply {
                        return Ok(IntentGrant { proof: None, kind: h.kind.clone(), guest: c.kind == super::clients::GUEST_KIND, replay: Some(r.clone()), key: (key, h.nonce.clone()), what: what.into() });
                    }
                }
                return Err((409, "replayed_nonce", "that nonce was already used: sign again with a new one".into()).into());
            }
        }
        self.take(&c.id, Class::Intent, limits(Class::Intent), now)?;
        let proof = ClientProof { via: format!("client:{}", c.fingerprint), fingerprint: c.fingerprint.clone(), kind: ProofKind::Intent, name: c.name.clone(), _use: std::marker::PhantomData };
        Ok(IntentGrant { proof: Some(proof), kind: h.kind.clone(), guest: c.kind == super::clients::GUEST_KIND, replay: None, key: (key, h.nonce.clone()), what: what.into() })
    }

    /// Use up the intent's nonce, before the action runs (single use, R3). Atomic: of two
    /// identical intents at once, only one gets here. The sign_key cache is never "full":
    /// the 30-a-minute limit caps it. A `chat` or `chat_op` intent never yields this proof
    /// (it would go in a `By`): it uses `intent_consume_chat`.
    pub fn intent_consume(&self, g: &IntentGrant, now: f64) -> Result<ClientProof, Refused> {
        if CHAT_KINDS.contains(&g.kind.as_str()) {
            return Err((401, "bad_signature", format!("a {} intent is chat only", g.kind)).into());
        }
        self.use_nonce(g, now)
    }

    /// `intent_consume` for a `chat` or `chat_op` intent: its proof is chat only.
    pub fn intent_consume_chat(&self, g: &IntentGrant, now: f64) -> Result<ClientProof<Chat>, Refused> {
        if !CHAT_KINDS.contains(&g.kind.as_str()) {
            return Err((401, "bad_signature", format!("a {} intent isn't a chat intent", g.kind)).into());
        }
        let p = self.use_nonce(g, now)?;
        Ok(ClientProof { via: p.via, fingerprint: p.fingerprint, kind: p.kind, name: p.name, _use: std::marker::PhantomData })
    }

    fn use_nonce(&self, g: &IntentGrant, now: f64) -> Result<ClientProof, Refused> {
        // Backstop (I15): a guest never sends intents (v1's entry gate refuses them first);
        // a guest-kind signer's intent never becomes a proof, so never `By::Client`.
        if g.guest {
            return Err((401, "guest_not_user", "a guest's signature never acts as the user".to_string()).into());
        }
        let proof = g.proof.clone().ok_or_else(|| Refused::from((409, "replayed_nonce", "that nonce was already used".to_string())))?;
        let mut all = self.nonces.lock().unwrap();
        let cache = all.entry(g.key.0.clone()).or_default();
        if cache.contains_key(&g.key.1) {
            return Err((409, "replayed_nonce", "that nonce was already used: sign again with a new one".into()).into());
        }
        cache.insert(g.key.1.clone(), NonceEntry { at: now, what: g.what.clone(), reply: None });
        Ok(proof)
    }

    /// A verified grant of `kind` (tests), by a `guest`-kind signer or not.
    #[cfg(test)]
    fn grant_for_test(kind: &str, guest: bool) -> IntentGrant {
        let proof = ClientProof { via: "client:t".into(), fingerprint: "t".into(), kind: ProofKind::Intent, name: "t".into(), _use: std::marker::PhantomData };
        IntentGrant { proof: Some(proof), kind: kind.into(), guest, replay: None, key: ("t:s".into(), format!("n{}", rand::random::<u64>())), what: "t".into() }
    }

    /// Which consume a verified grant of `kind` passes (tests): the chat one (`chat`) or
    /// the general one.
    #[cfg(test)]
    pub fn consume_kind_rule_for_test(&self, kind: &str, chat: bool) -> Result<(), ()> {
        let g = Self::grant_for_test(kind, false);
        if chat { self.intent_consume_chat(&g, 0.0).map(|_| ()).map_err(|_| ()) } else { self.intent_consume(&g, 0.0).map(|_| ()).map_err(|_| ()) }
    }

    /// Does a verified grant of `kind` by a `guest`-kind signer pass the consume (`chat`:
    /// the chat one) (tests)? It never should (I15 backstop).
    #[cfg(test)]
    pub fn consume_guest_for_test(&self, kind: &str, chat: bool) -> Result<(), (u16, &'static str)> {
        let g = Self::grant_for_test(kind, true);
        let r = if chat { self.intent_consume_chat(&g, 0.0).map(|_| ()) } else { self.intent_consume(&g, 0.0).map(|_| ()) };
        r.map_err(|e| (e.refusal.0, e.refusal.1))
    }

    /// Is this nonce used up for the client's sign_key (tests)?
    #[cfg(test)]
    pub fn intent_nonce_used(&self, id: &str, nonce: &str) -> bool {
        self.nonces.lock().unwrap().get(&format!("{id}:s")).is_some_and(|c| c.contains_key(nonce))
    }

    /// How many bad signatures count toward this client's suspect line now (tests).
    #[cfg(test)]
    pub fn bad_sig_count(&self, id: &str) -> usize {
        self.bad.lock().unwrap().get(id).map_or(0, Vec::len)
    }

    /// Store a write's reply under its nonce, for an idempotent retry.
    pub fn store_reply(&self, key: &(String, String), status: u16, body: Vec<u8>) {
        if let Some(e) = self.nonces.lock().unwrap().get_mut(&key.0).and_then(|c| c.get_mut(&key.1)) {
            e.reply = Some((status, body));
        }
    }

    /// Fill a client's read_key cache with `n` live nonces (tests).
    #[cfg(test)]
    pub fn fill_for_test(&self, id: &str, n: usize, now: f64) {
        let mut all = self.nonces.lock().unwrap();
        let c = all.entry(format!("{id}:r")).or_default();
        for i in 0..n {
            c.insert(format!("fill-{i}"), NonceEntry { at: now, what: String::new(), reply: None });
        }
    }

    /// Live nonces stored for a client's read_key (tests).
    #[cfg(test)]
    pub fn stored(&self, id: &str) -> usize {
        self.nonces.lock().unwrap().get(&format!("{id}:r")).map_or(0, |c| c.len())
    }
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

    /// I15 backstop: a verified intent by a `guest`-kind signer is never consumed, by the
    /// general consume or the chat one, whatever its kind, so it never becomes `By::Client`.
    #[test]
    fn intent_consume_refuses_guest_kind() {
        let g = Guard::default();
        for kind in super::super::intents::KINDS.iter().map(|k| k.0) {
            let chat = CHAT_KINDS.contains(&kind);
            assert_eq!(g.consume_guest_for_test(kind, chat), Err((401, "guest_not_user")), "{kind}");
            // The same grant by any other kind is consumed (so the refusal is the guest rule).
            assert!(g.consume_kind_rule_for_test(kind, chat).is_ok(), "{kind}");
        }
    }

    /// 0.8.0: a pipeline stage decision is a decision, never chat: its grant yields the
    /// general proof only (the one `By` carries), and never the chat-only proof.
    #[test]
    fn pipeline_kinds_are_not_chat_kinds() {
        let g = Guard::default();
        for kind in ["pipeline_decide", "pipeline_pick"] {
            assert!(g.consume_kind_rule_for_test(kind, false).is_ok(), "{kind} gives the general proof");
            assert!(g.consume_kind_rule_for_test(kind, true).is_err(), "{kind} gives no chat proof");
        }
    }

    /// Pins the ts window with literal offsets (not the constants): now−120..=now+5.
    #[test]
    fn ts_window_edges_are_pinned() {
        let now = 1_795_887_000_i64;
        assert!(ts_in_window(now + 5, now));
        assert!(!ts_in_window(now + 6, now));
        assert!(ts_in_window(now - 120, now));
        assert!(!ts_in_window(now - 121, now));
        assert!(ts_in_window(now, now));
    }

    #[test]
    fn orch_sig_headers_parse_strictly() {
        let good = "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUCIQabc+/=";
        let h = parse_orch_sig(&[good.as_bytes()]).unwrap();
        assert_eq!((h.client.as_str(), h.ts.as_str()), ("c_7Q2M9K", "1795887000"));
        let code = |v: &[&str]| parse_orch_sig(&v.iter().map(|x| x.as_bytes()).collect::<Vec<_>>()).unwrap_err().1;
        assert_eq!(code(&[]), "client_auth_required");
        assert_eq!(code(&[good, good]), "bad_auth_header", "a repeated header");
        for bad in [
            "Orch-Sig  v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1, client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC ",
            "orch-sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=2,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig client=c_7Q2M9K,v=1,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7q2m9k,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=x_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000123,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=-1,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=01795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=short,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3n.t8wEe,sig=MEUC",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=ME_C",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe",
            "Orch-Sig v=1,client=c_7Q2M9K,ts=1795887000,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig=MEUC,x=1",
            "Bearer abc",
        ] {
            assert_eq!(code(&[bad]), "bad_auth_header", "{bad}");
        }
        let long_sig = format!("Orch-Sig v=1,client=c_7Q2M9K,ts=1,nonce=kX9r2Qv7LmP0aZ3nYt8wEe,sig={}", "A".repeat(201));
        assert_eq!(code(&[&long_sig]), "bad_auth_header");
    }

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
