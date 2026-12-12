//! The `Guest` scrub profile (docs/plan-shared-workspaces-v2.md §4 A4, I7): what every byte
//! sent to a guest passes, over the same `Secrets` as the `Local` profile. Ported from 0.9.0's
//! share egress (`src/share/egress.rs` at bc6417a), on K's `Secrets` instead of the vault
//! globals. Three layers, in order:
//! - `Secrets::redact` (vault values, the API token, the MCP secrets: the `Local` profile);
//! - token patterns: well-known key prefixes, JWTs, PEM blocks, and `token|secret|password|
//!   passwd|api_key|apikey` followed by `:`/`=` and 8 or more characters, all `[redacted]`;
//! - absolute paths in free text become `[path]`; in a JSON value, fields naming an email,
//!   plan, cost, money, spend, budget, a path or another workspace's id are dropped.
//!
//! Streamed text goes through `GuestHold`, which holds back a tail that could still be part
//! of a token or a path. Not here (V2): the share's env-file scan and withholding text while
//! it isn't done.

use super::Secrets;
use serde_json::Value;

/// What a token pattern becomes.
pub const REDACTED: &str = "[redacted]";

/// Which scrubbing a piece of output gets: the host's own consumers (`Local`: the secret
/// values only) or a guest (`Guest`: also token patterns, paths and fields).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Local,
    Guest,
}

/// Well-known key prefixes (model providers, code hosts, chat platforms, cloud key ids,
/// package registries) and the fewest key characters after each.
const PREFIXES: &[(&str, usize)] = &[
    (concat!("sk-", "ant-"), 20), ("sk-proj-", 20), ("sk-", 32), ("ghp_", 30), ("gho_", 30), ("ghu_", 30), ("ghs_", 30),
    ("ghr_", 30), ("github_pat_", 30), ("glpat-", 20), ("xoxb-", 20), ("xoxp-", 20), ("xoxa-", 20), ("xoxr-", 20),
    ("xoxs-", 20), ("xapp-", 20), ("AKIA", 16), ("ASIA", 16), ("AIza", 30), ("npm_", 30), ("pypi-", 30),
    ("sk_live_", 20), ("rk_live_", 20), ("sk_test_", 20), ("hf_", 30), ("dckr_pat_", 20), ("glsa_", 20),
];

/// Words that make the value after `:` or `=` a secret.
const KEYWORDS: [&str; 6] = ["token", "secret", "password", "passwd", "api_key", "apikey"];

/// The fewest characters of a keyword's value.
const KEYWORD_VALUE: usize = 8;

/// Bytes a stream always holds back: more than the longest prefix plus its minimum, or a
/// keyword with its separator and minimum value, could need to be recognised.
const HOLD: usize = 96;

/// A held stream never grows past this: it is then scrubbed and sent whole.
const MAX_HOLD: usize = 64 << 10;

fn word(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'-'
}

/// One token match: bytes `start..end`; `open` = it touches the end of the text and could
/// still grow (a stream must not send it yet); `full` = it is a secret as it stands (else
/// only the start of one, which a stream holds and a whole text keeps).
#[derive(Debug, PartialEq)]
struct Hit {
    /// Where the pattern begins (a keyword's own start; else `start`): a stream never cuts
    /// between it and `end`.
    from: usize,
    start: usize,
    end: usize,
    open: bool,
    full: bool,
}

fn run(b: &[u8], from: usize, ok: impl Fn(u8) -> bool) -> usize {
    let mut e = from;
    while e < b.len() && ok(b[e]) {
        e += 1;
    }
    e
}

/// Every token pattern in `s`, in order, not overlapping.
fn hits(s: &str) -> Vec<Hit> {
    let b = s.as_bytes();
    let lower = s.to_ascii_lowercase();
    let lb = lower.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        let boundary = i == 0 || !word(b[i - 1]);
        // PEM block, to its END line (or the end of the text: open).
        if s[i..].starts_with("-----BEGIN ") {
            let end = s[i..].find("-----END ").and_then(|j| s[i + j + 9..].find("-----").map(|k| i + j + 9 + k + 5));
            let (end, open) = end.map_or((b.len(), true), |e| (e, false));
            out.push(Hit { from: i, start: i, end, open, full: true });
            i = end;
            continue;
        }
        if boundary {
            // A well-known prefix and enough key characters.
            if let Some((p, min)) = PREFIXES.iter().find(|(p, _)| s[i..].starts_with(p)) {
                let e = run(b, i + p.len(), word);
                let full = e - i - p.len() >= *min;
                if full || e == b.len() {
                    out.push(Hit { from: i, start: i, end: e, open: e == b.len(), full });
                    i = e;
                    continue;
                }
            }
            // A JWT: eyJ…, three base64url parts.
            if s[i..].starts_with("eyJ") {
                let e1 = run(b, i, word);
                if e1 < b.len() && b[e1] == b'.' {
                    let e2 = run(b, e1 + 1, word);
                    if e2 > e1 + 1 && e2 < b.len() && b[e2] == b'.' {
                        let e3 = run(b, e2 + 1, word);
                        out.push(Hit { from: i, start: i, end: e3, open: e3 == b.len(), full: true });
                        i = e3;
                        continue;
                    }
                    if e2 == b.len() {
                        out.push(Hit { from: i, start: i, end: e2, open: true, full: false });
                        break;
                    }
                } else if e1 == b.len() {
                    out.push(Hit { from: i, start: i, end: e1, open: true, full: false });
                    break;
                }
            }
        }
        // keyword … [:=] value
        if let Some(k) = KEYWORDS.iter().find(|k| lower[i..].starts_with(*k)) {
            // `[secret:NAME]` is the vault's own tag.
            let tag = *k == "secret" && i > 0 && b[i - 1] == b'[';
            let mut j = run(lb, i + k.len(), word);
            j = run(b, j, |c| c == b'"' || c == b'\'' || c == b' ');
            if !tag && j < b.len() && (b[j] == b':' || b[j] == b'=') {
                let v = run(b, j + 1, |c| c == b' ' || c == b'"' || c == b'\'');
                let e = run(b, v, |c| !c.is_ascii_whitespace() && !matches!(c, b'"' | b'\'' | b',' | b';'));
                let full = e - v >= KEYWORD_VALUE;
                if full || e == b.len() {
                    out.push(Hit { from: i, start: v, end: e, open: e == b.len(), full });
                    i = e.max(i + 1);
                    continue;
                }
            } else if !tag && j == b.len() {
                // The separator may still come.
                out.push(Hit { from: i, start: i, end: b.len(), open: true, full: false });
                break;
            }
        }
        i += 1;
        while i < b.len() && !s.is_char_boundary(i) {
            i += 1;
        }
    }
    out
}

/// `s` with every token pattern replaced (open ones too: nothing more is coming).
fn redact_tokens(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    for h in hits(s) {
        if !h.full || h.start < at || h.start == h.end {
            continue;
        }
        out.push_str(&s[at..h.start]);
        out.push_str(REDACTED);
        at = h.end;
    }
    out.push_str(&s[at..]);
    out
}

/// Does an absolute path start at byte `i`? `C:\…`/`C:/…`, `\\host…`, `//host…`, `file:…`,
/// and the Git Bash and WSL drive forms `/c/…` and `/mnt/c/…`. Each needs a plain character
/// (or nothing) before it, so `x.com/a/b` and `https://…` aren't paths.
fn path_start(b: &[u8], i: usize) -> bool {
    let prev = if i == 0 { None } else { Some(b[i - 1]) };
    let at = |k: usize| b.get(i + k).copied();
    let slash = |c: Option<u8>| matches!(c, Some(b'/' | b'\\'));
    let plain_before = prev.is_none_or(|p| p.is_ascii_whitespace() || matches!(p, b'"' | b'\'' | b'`' | b'(' | b'[' | b'{' | b'<' | b'=' | b','));
    let drive = b[i].is_ascii_alphabetic() && at(1) == Some(b':') && slash(at(2)) && prev.is_none_or(|p| !p.is_ascii_alphanumeric());
    let unc = b[i] == b'\\' && at(1) == Some(b'\\') && prev != Some(b'\\');
    let host = b[i] == b'/' && at(1) == Some(b'/') && at(2).is_some_and(|c| c.is_ascii_alphanumeric()) && plain_before;
    let file = b.len() >= i + 5 && b[i..i + 5].eq_ignore_ascii_case(b"file:") && prev.is_none_or(|p| !p.is_ascii_alphanumeric());
    let posix = |from: usize| b.get(from) == Some(&b'/') && b.get(from + 1).is_some_and(|c| c.is_ascii_alphabetic()) && b.get(from + 2) == Some(&b'/');
    let git_bash = posix(i) && plain_before;
    let wsl = b.len() >= i + 5 && &b[i..i + 4] == b"/mnt" && posix(i + 4) && plain_before;
    drive || unc || host || file || git_bash || wsl
}

/// Where each absolute path in `s` starts and ends (bytes).
fn path_runs(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if path_start(b, i) {
            let e = run(b, i, |c| !c.is_ascii_whitespace() && !matches!(c, b'"' | b'\'' | b'`' | b'<' | b'>' | b'|'));
            out.push((i, e));
            i = e;
            continue;
        }
        i += 1;
    }
    out
}

/// Absolute paths in free text become `[path]`.
fn unpath(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut at = 0;
    for (start, end) in path_runs(s) {
        out.push_str(&s[at..start]);
        out.push_str("[path]");
        at = end;
    }
    out.push_str(&s[at..]);
    out
}

/// Is this field dropped from what a guest sees?
fn strip_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    k.contains("email") || k.contains("subscription") || k.contains("plan_name") || k.contains("plan_type")
        || k.contains("rate_limit_tier") || k.starts_with("cost") || k.contains("_cost") || k.starts_with("money")
        || k.starts_with("spend") || k.starts_with("budget") || k == "home" || k == "root" || k == "data_dir"
        || crate::policy::pathrule::path_like(&k)
}

impl Secrets {
    /// One piece of text for `profile`: the secret values, then (Guest) token patterns and
    /// paths.
    pub fn text(&self, profile: Profile, s: &str) -> String {
        let red = self.redact(s);
        match profile {
            Profile::Local => red,
            Profile::Guest => unpath(&redact_tokens(&red)),
        }
    }

    /// A reply body or event for a guest: fields `strip_key` names and other workspaces' ids
    /// (`others`, as keys) dropped; keys and strings through `text(Guest)`; a string equal
    /// to another workspace's id becomes `[workspace]`.
    pub fn guest_value(&self, v: &mut Value, others: &[String]) {
        match v {
            Value::Object(m) => {
                // Keys are scrubbed like values (a map keyed by a path or a value).
                for (k, mut x) in std::mem::take(m) {
                    if strip_key(&k) || others.contains(&k) {
                        continue;
                    }
                    self.guest_value(&mut x, others);
                    m.insert(self.text(Profile::Guest, &k), x);
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| self.guest_value(x, others)),
            Value::String(s) => {
                *s = if others.contains(s) { "[workspace]".into() } else { self.text(Profile::Guest, s) };
            }
            _ => {}
        }
    }
}

/// A streamed text's hold-back for a guest: `push` each delta, send what it returns, `finish`
/// at the end. A token or path split across deltas is still caught: the tail that could
/// still be part of one is kept until it can't.
#[derive(Default)]
pub struct GuestHold {
    buf: String,
}

impl GuestHold {
    pub fn push(&mut self, sec: &Secrets, delta: &str) -> String {
        self.buf.push_str(delta);
        // Complete secret values are replaced at once; a part of one is in the last
        // `max_len` bytes, which are held.
        let r = sec.redact(&self.buf);
        if r.len() > MAX_HOLD {
            self.buf.clear();
            return unpath(&redact_tokens(&r));
        }
        let mut cut = r.len().saturating_sub(HOLD + sec.max_len());
        while !r.is_char_boundary(cut) {
            cut -= 1;
        }
        // Cut after a space where there is one in the held window's reach, so a sent piece
        // starts a word (its first character's context is then plain).
        if let Some(sp) = r[..cut].rfind(|c: char| c.is_ascii_whitespace()).filter(|sp| cut - sp <= HOLD) {
            cut = sp + 1;
        }
        for h in hits(&r) {
            if h.from < cut && (h.end > cut || h.open) {
                cut = h.from;
            }
        }
        // A path crossing the cut, or running to the end (it may go on), is held whole.
        for (start, end) in path_runs(&r) {
            if start < cut && end > cut {
                cut = start;
            }
        }
        while !r.is_char_boundary(cut) {
            cut -= 1;
        }
        self.buf = r[cut..].to_string();
        unpath(&redact_tokens(&r[..cut]))
    }

    pub fn finish(&mut self, sec: &Secrets) -> String {
        sec.text(Profile::Guest, &std::mem::take(&mut self.buf))
    }
}

#[cfg(test)]
#[path = "guest_tests.rs"]
mod tests;
