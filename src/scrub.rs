//! The one output scrubber (docs/plan-scrub-sink.md §2.1): the set of secret values every
//! redaction uses, the handle that keeps it current, the cut helper, and the streaming
//! scrubber for text sent in deltas.
//!
//! - `SecretSet` is an immutable snapshot: vault values (≥ 6 bytes, tagged `[secret:NAME]`),
//!   then the API token and each live MCP secret (≥ 16 bytes, tagged `[redacted]`).
//! - `Secrets` is the handle. Its source is the process-global vault (or, in tests, a fixed
//!   list), plus the API token (fixed at construction: no setter, no thread key reaches it)
//!   and the MCP secrets keyed by thread. Snapshots are cached and rebuilt when the vault's
//!   or the MCP map's generation moves.
//! - Fails closed: a poisoned lock makes `redact` return `HIDDEN`, never the text.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

/// What `redact` returns when a lock it needs is poisoned.
pub const HIDDEN: &str = "[text hidden: scrubber unavailable]";

/// The API token and MCP secrets shorter than this aren't redacted (v1's floor).
pub const MIN_EXTRA: usize = 16;

/// An immutable set of values to replace: (tag, raw, JSON-escaped) each, vault values first
/// (longest first), then the extras.
pub struct SecretSet {
    pats: Vec<(String, String, String)>,
    max_len: usize,
}

impl SecretSet {
    fn new(vault: &[(String, String)], extras: &[String]) -> SecretSet {
        let vault = vault.iter().filter(|(_, v)| v.len() >= crate::vault::MIN_REDACT).map(|(n, v)| (format!("[secret:{n}]"), v));
        let extras = extras.iter().filter(|v| v.len() >= MIN_EXTRA).map(|v| ("[redacted]".to_string(), v));
        let mut all: Vec<(String, &String)> = vault.chain(extras).collect();
        // Longest first over the whole set (vault, token and MCP secrets together), so a
        // value that contains another is replaced whole. Stable: ties keep vault first.
        all.sort_by_key(|(_, v)| std::cmp::Reverse(v.len()));
        let mut pats = vec![];
        let mut max_len = 0;
        for (tag, v) in all {
            let full = serde_json::to_string(v).unwrap_or_default();
            max_len = max_len.max(v.len()).max(full.len().saturating_sub(2));
            pats.push((tag, v.clone(), full.trim_matches('"').to_string()));
        }
        SecretSet { pats, max_len }
    }

    /// Replace every value in `s` with its tag, raw and JSON-escaped (so it works on
    /// serialized events too).
    pub fn redact(&self, s: &str) -> String {
        let mut out = s.to_string();
        for (tag, raw, esc) in &self.pats {
            if out.contains(raw.as_str()) {
                out = out.replace(raw.as_str(), tag);
            }
            if esc != raw && out.contains(esc.as_str()) {
                out = out.replace(esc.as_str(), tag);
            }
        }
        out
    }

    /// The longest form (raw or JSON-escaped) of any value replaced: a streamed text holds
    /// back one byte less than this, so a secret split across chunks is still caught.
    pub fn max_len(&self) -> usize {
        self.max_len
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.pats.len()
    }
}

/// Where a `Secrets` handle reads its vault values.
pub enum Source {
    /// The process-global vault list (`vault::VALUES`, generation `vault::VAULT_GEN`).
    Global,
    /// A fixed list (tests: never reads the global).
    #[cfg(test)] Fixed(Vec<(String, String)>),
}

/// The secret set's handle (see the module doc).
pub struct Secrets {
    source: Source,
    api_token: Option<String>,
    mcp: Mutex<HashMap<String, String>>,
    /// Bumped after every change to `mcp`, inside its lock.
    mcp_gen: AtomicU64,
    /// (vault generation, MCP generation, the set built for them).
    cache: RwLock<(u64, u64, Arc<SecretSet>)>,
}

/// What `clip` keeps of the redacted, shaped text.
#[derive(Clone, Copy, Debug)]
pub enum Cut {
    /// The first n chars.
    Chars(usize),
    /// The first n bytes (fewer, to end on a char boundary).
    Bytes(usize),
    /// The last n chars.
    LastChars(usize),
    /// The last n bytes (fewer, to start on a char boundary).
    LastBytes(usize),
}

/// How `clip` shapes the text after redacting it and before cutting it. Shaping comes after
/// redacting: picking one line of a multi-line secret, or joining its whitespace, would
/// leave a part that no longer matches.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    AsIs,
    /// All on one line, runs of whitespace as one space.
    OneLine,
    /// The first non-empty line, trimmed.
    FirstLine,
}

impl Secrets {
    /// A handle over `source`, with the app's API token (redacted wherever this handle is).
    pub fn new(source: Source, api_token: Option<String>) -> Secrets {
        Secrets {
            source,
            api_token,
            mcp: Mutex::new(HashMap::new()),
            mcp_gen: AtomicU64::new(0),
            cache: RwLock::new((u64::MAX, u64::MAX, Arc::new(SecretSet::new(&[], &[])))),
        }
    }

    /// A handle over a fixed vault list (tests).
    #[cfg(test)]
    pub fn fixed(vault: &[(&str, &str)], api_token: Option<&str>) -> Secrets {
        let vals = vault.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect();
        Secrets::new(Source::Fixed(vals), api_token.map(str::to_string))
    }

    /// The vault-only handle the `vault::redact*` helpers use: no token, no MCP secrets.
    pub fn global_vault_only() -> &'static Arc<Secrets> {
        static G: OnceLock<Arc<Secrets>> = OnceLock::new();
        G.get_or_init(|| Arc::new(Secrets::new(Source::Global, None)))
    }

    fn vault_gen(&self) -> u64 {
        match self.source {
            Source::Global => crate::vault::VAULT_GEN.load(Ordering::Acquire),
            #[cfg(test)] Source::Fixed(_) => 0,
        }
    }

    /// The current set, or None if a lock is poisoned. The generations are read before the
    /// data: a race can only tag the cache with an older generation (the next call
    /// rebuilds), never pair a current tag with stale values.
    pub fn snapshot(&self) -> Option<Arc<SecretSet>> {
        let vg = self.vault_gen();
        let mg = self.mcp_gen.load(Ordering::Acquire);
        {
            let c = self.cache.read().ok()?;
            if c.0 == vg && c.1 == mg {
                return Some(c.2.clone());
            }
        }
        let mut extras: Vec<String> = self.mcp.lock().ok()?.values().cloned().collect();
        extras.extend(self.api_token.clone());
        let set = Arc::new(match &self.source {
            Source::Global => SecretSet::new(&crate::vault::VALUES.read().ok()?, &extras),
            #[cfg(test)] Source::Fixed(v) => SecretSet::new(v, &extras),
        });
        *self.cache.write().ok()? = (vg, mg, set.clone());
        Some(set)
    }

    /// `s` with every secret replaced by its tag (`HIDDEN` if the scrubber is unavailable).
    pub fn redact(&self, s: &str) -> String {
        match self.snapshot() {
            Some(set) => set.redact(s),
            None => HIDDEN.to_string(),
        }
    }

    /// The longest form of any value this handle replaces (0 if unavailable: `redact`
    /// hides everything then).
    pub fn max_len(&self) -> usize {
        self.snapshot().map_or(0, |s| s.max_len())
    }

    /// The one place free text is cut: redact `s`, shape it, then cut it. Redacting comes
    /// first: a cut through a secret leaves a part that no longer matches, so redacting
    /// afterwards would leave that part in clear. (Cutting a tag is harmless.) Returns the
    /// text and how much was dropped, in the cut's unit (0: nothing was cut).
    pub fn clip(&self, s: &str, shape: Shape, cut: Cut) -> (String, usize) {
        let red = self.redact(s);
        let t = match shape {
            Shape::AsIs => red,
            Shape::OneLine => red.split_whitespace().collect::<Vec<_>>().join(" "),
            Shape::FirstLine => red.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string(),
        };
        let (keep, dropped) = match cut {
            Cut::Chars(n) => match t.char_indices().nth(n) {
                Some((at, _)) => (0..at, t[at..].chars().count()),
                None => (0..t.len(), 0),
            },
            Cut::LastChars(n) => {
                let skip = t.chars().count().saturating_sub(n);
                (t.char_indices().nth(skip).map_or(t.len(), |(i, _)| i)..t.len(), skip)
            }
            Cut::Bytes(n) => {
                let mut end = n.min(t.len());
                while !t.is_char_boundary(end) {
                    end -= 1;
                }
                (0..end, t.len() - end)
            }
            Cut::LastBytes(n) => {
                let mut start = t.len().saturating_sub(n);
                while !t.is_char_boundary(start) {
                    start += 1;
                }
                (start..t.len(), start)
            }
        };
        if dropped == 0 {
            return (t, 0);
        }
        (t[keep].to_string(), dropped)
    }

    /// `clip` to at most `max` chars, the last one an ellipsis when it was cut: a one-line
    /// title or summary.
    pub fn line(&self, s: &str, shape: Shape, max: usize) -> String {
        let (mut t, cut) = self.clip(s, shape, Cut::Chars(max));
        if cut > 0 {
            t.pop();
            t.push('…');
        }
        t
    }

    /// A new MCP secret for thread `key`'s next turn (replaces the last one). Stored, then
    /// the generation bumped, both under the map's lock: a snapshot tagged with the new
    /// generation always holds it.
    pub fn mcp_set(&self, key: &str) -> String {
        use rand::Rng;
        const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        let mut rng = rand::rng();
        let s: String = (0..40).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect();
        let mut m = self.mcp.lock().unwrap_or_else(|e| e.into_inner());
        m.insert(key.to_string(), s.clone());
        self.mcp_gen.fetch_add(1, Ordering::Release);
        s
    }

    /// Thread `key`'s MCP secret stops working (its turn ended, or the thread is gone).
    pub fn mcp_drop(&self, key: &str) {
        let mut m = self.mcp.lock().unwrap_or_else(|e| e.into_inner());
        if m.remove(key).is_some() {
            self.mcp_gen.fetch_add(1, Ordering::Release);
        }
    }

    /// Whether `given` is thread `key`'s MCP secret (constant time). No secret: refused.
    pub fn mcp_ok(&self, key: &str, given: &str) -> bool {
        let m = self.mcp.lock().unwrap_or_else(|e| e.into_inner());
        let Some(want) = m.get(key) else { return false };
        crate::api::auth::ct_eq(want.as_bytes(), given.as_bytes())
    }
}

/// Redaction across the deltas of a streamed turn, for one live feed (a /ws connection or
/// a v1 event stream; one scrubber per feed). Redacting each delta alone misses a secret
/// split across two of them. Here each delta's text is scrubbed together with the turn's
/// unsent tail, and the last `hold` bytes (the longest secret's length minus one) are held
/// back until the next delta or the turn's end. Then any secret that starts in the sent
/// part also ends in it, so it has already been replaced.
///
/// Fails closed: a turn's deltas are sent only while this feed has seen every one of
/// them, from `n = 1` with no gap. A turn that lost deltas (the feed lagged), was evicted
/// to keep the map bounded, or was joined mid-way sends nothing more until it ends, and
/// its held text is dropped, never sent without its context. Its whole text still
/// arrives in the saved `text` event, which is redacted whole.
#[derive(Default)]
pub struct StreamScrub {
    /// (ws, thread, turn_id) -> the turn's state.
    open: std::collections::HashMap<(String, String, String), OpenTurn>,
    tick: u64,
    /// Why turns stopped sending, for the feed's log (`take_notes`).
    notes: Vec<String>,
}

#[derive(Default)]
struct OpenTurn {
    /// Scrubbed text not sent yet.
    held: String,
    /// The first `ctx` bytes of `held` are from before a draft reset (the window began a
    /// new draft) or from the turn's previous part: never sent, kept only so a secret
    /// spanning the reset is still caught.
    ctx: usize,
    /// The last delta number seen.
    n: u64,
    /// The part (assistant message within the turn) of the last delta, for a feed that
    /// passes parts (`push_part`); 0 for one that doesn't.
    part: u64,
    used: u64,
}

/// At most this many turns are tracked per feed; past it the least recently used goes.
pub const SCRUB_TURNS_MAX: usize = 64;

type TurnKey = (String, String, String);

/// How many leading bytes of `buf` (the scrubbed held text plus what's new) are the
/// context `ctx` from before a draft reset: all of it if it came through unchanged, else
/// as much as did (a secret spanning the reset was replaced by its tag), on a char boundary.
fn skip_ctx(ctx: &str, buf: &str) -> usize {
    let mut skip = if buf.starts_with(ctx) { ctx.len() } else { ctx.bytes().zip(buf.bytes()).take_while(|(a, b)| a == b).count() };
    while !buf.is_char_boundary(skip) {
        skip -= 1;
    }
    skip
}

fn turn_key(ws: &str, thread: &str, turn: &str) -> TurnKey {
    (ws.to_string(), thread.to_string(), turn.to_string())
}

impl StreamScrub {
    /// Delta `n` of turn `turn` on `thread` in workspace `ws` (a feed whose thread keys are
    /// unique across workspaces may pass ""): the text to send now (possibly shorter,
    /// possibly empty), or None to drop the delta. `hold` is the longest secret's length
    /// minus one; `scrub` is the feed's redaction.
    #[allow(clippy::too_many_arguments)]
    pub fn push(&mut self, ws: &str, thread: &str, turn: &str, n: u64, text: &str, hold: usize, scrub: impl Fn(&str) -> String) -> Option<String> {
        self.push_part(ws, thread, turn, 0, n, text, hold, scrub)
    }

    /// `push` for a feed whose deltas say their `part` (v1's `turn_delta`): when the part
    /// changes, what the turn still holds from the last part becomes context only (as at a
    /// draft reset, for that turn alone): it belongs to the earlier bubble, and the stored
    /// message has it.
    #[allow(clippy::too_many_arguments)]
    pub fn push_part(&mut self, ws: &str, thread: &str, turn: &str, part: u64, n: u64, text: &str, hold: usize, scrub: impl Fn(&str) -> String) -> Option<String> {
        let key = turn_key(ws, thread, turn);
        let last = self.open.get(&key).map(|e| e.n);
        if n == 1 {
            // A new turn (n restarts at 1 per turn): nothing earlier belongs to it.
            self.open.remove(&key);
        } else if last != Some(n.wrapping_sub(1)) {
            if let Some(last) = last {
                self.notes.push(format!("turn {turn} skipped deltas (n {n} after {last}): it sends no more deltas on this feed"));
            }
            self.open.remove(&key);
            return None;
        }
        if !self.open.contains_key(&key) && self.open.len() >= SCRUB_TURNS_MAX {
            // With no entry, the evicted turn's next delta has a gap and is dropped.
            if let Some(old) = self.open.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone()) {
                self.notes.push(format!("over {SCRUB_TURNS_MAX} open turns: turn {} sends no more deltas on this feed", old.2));
                self.open.remove(&old);
            }
        }
        self.tick += 1;
        let e = self.open.entry(key).or_default();
        if part != e.part {
            e.ctx = e.held.len();
            e.part = part;
        }
        let buf = scrub(&format!("{}{text}", e.held));
        // The part from before a draft reset isn't sent: skip it, or as much of it as came
        // through unchanged (a secret spanning the reset was replaced by its tag).
        let skip = skip_ctx(&e.held[..e.ctx], &buf);
        let mut cut = buf.len().saturating_sub(hold);
        while !buf.is_char_boundary(cut) {
            cut -= 1;
        }
        let from = skip.min(cut);
        let sent = buf[from..cut].to_string();
        e.ctx = skip - from;
        e.held = buf[cut..].to_string();
        e.n = n;
        e.used = self.tick;
        Some(sent)
    }

    /// The feed's reader dropped its draft on `thread` (a new message began, or the saved
    /// text replaced the draft): what its open turn holds is never sent, only kept as
    /// context for the next delta.
    pub fn draft_reset(&mut self, ws: &str, thread: &str) {
        for ((w, t, _), e) in self.open.iter_mut() {
            if w == ws && t == thread {
                e.ctx = e.held.len();
            }
        }
    }

    /// The turn ended: its held text as a last delta `(part, n, text)`, in the last part,
    /// `n` one past the last, if this feed still tracks the turn and holds anything. The
    /// held text is scrubbed again (a secret added to the vault since the last delta is
    /// caught too).
    pub fn end(&mut self, ws: &str, thread: &str, turn: &str, scrub: impl Fn(&str) -> String) -> Option<(u64, u64, String)> {
        let e = self.open.remove(&turn_key(ws, thread, turn))?;
        let buf = scrub(&e.held);
        let text = &buf[skip_ctx(&e.held[..e.ctx], &buf)..];
        (!text.is_empty()).then(|| (e.part, e.n + 1, text.to_string()))
    }

    /// The feed lost lines: every open turn may have lost deltas, so none sends more (a
    /// turn not tracked here is caught by its gap in `n`).
    pub fn lagged(&mut self) {
        if !self.open.is_empty() {
            self.notes.push(format!("lagged: {} open turn(s) send no more deltas on this feed", self.open.len()));
        }
        self.open.clear();
    }

    /// What the feed should log since the last call.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    #[cfg(test)]
    pub fn tracked(&self) -> usize {
        self.open.len()
    }
}

/// A feed's view of the turns it streams (a /ws connection or a v1 event stream), after
/// the producer scrubbed them: it redacts nothing, it only decides what may be forwarded.
/// Fails closed like `StreamScrub`: a turn's deltas go out only while this feed has seen
/// every one from `n = 1` with no gap, and its flush (the producer's held text, sent just
/// before `turn_ended`) only if it is the very next delta. A turn joined mid-way, gapped,
/// lagged or evicted sends nothing more. `mark_dropped` (the window dropped its draft, or
/// the saved text replaced it) drops the rest of the current part, the flush included:
/// what the producer held then belongs to the dropped draft. At most `SCRUB_TURNS_MAX`
/// turns are tracked, the least recently used evicted.
#[derive(Default)]
pub struct GapTrack {
    open: HashMap<TurnKey, Track>,
    tick: u64,
    notes: Vec<String>,
}

#[derive(Clone, Copy)]
struct Track {
    last_n: u64,
    /// The part of the last delta.
    part: u64,
    /// The highest part whose rest is dropped (0: none).
    dropped_upto: u64,
    used: u64,
}

impl GapTrack {
    /// Delta `n` (not a flush) of a turn, in `part`: whether to forward it.
    pub fn delta(&mut self, ws: &str, thread: &str, turn: &str, part: u64, n: u64) -> bool {
        let key = turn_key(ws, thread, turn);
        let last = self.open.get(&key).map(|e| e.last_n);
        if n == 1 {
            // A new turn (n restarts at 1 per turn): nothing earlier belongs to it.
            self.open.remove(&key);
        } else if last != Some(n.wrapping_sub(1)) {
            if let Some(last) = last {
                self.notes.push(format!("turn {turn} skipped deltas (n {n} after {last}): it sends no more deltas on this feed"));
            }
            self.open.remove(&key);
            return false;
        }
        if !self.open.contains_key(&key) && self.open.len() >= SCRUB_TURNS_MAX {
            if let Some(old) = self.open.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone()) {
                self.notes.push(format!("over {SCRUB_TURNS_MAX} open turns: turn {} sends no more deltas on this feed", old.2));
                self.open.remove(&old);
            }
        }
        self.tick += 1;
        let e = self.open.entry(key).or_insert(Track { last_n: 0, part, dropped_upto: 0, used: 0 });
        e.last_n = n;
        e.part = part;
        e.used = self.tick;
        part > e.dropped_upto
    }

    /// The flush delta `n` of a turn, in `part`: forward it only if the turn is tracked, it
    /// is the next delta, and its part wasn't dropped. The turn is forgotten either way.
    pub fn flush(&mut self, ws: &str, thread: &str, turn: &str, part: u64, n: u64) -> bool {
        self.open.remove(&turn_key(ws, thread, turn)).is_some_and(|e| n == e.last_n + 1 && part > e.dropped_upto)
    }

    /// The reader dropped its draft on `thread` (a new message began, or the saved text
    /// replaced it): the rest of each open turn's current part is never forwarded.
    pub fn mark_dropped(&mut self, ws: &str, thread: &str) {
        for ((w, t, _), e) in self.open.iter_mut() {
            if w == ws && t == thread {
                e.dropped_upto = e.part;
            }
        }
    }

    /// The turn ended: forget it.
    pub fn end(&mut self, ws: &str, thread: &str, turn: &str) {
        self.open.remove(&turn_key(ws, thread, turn));
    }

    /// The feed lost lines: no open turn sends more.
    pub fn lagged(&mut self) {
        if !self.open.is_empty() {
            self.notes.push(format!("lagged: {} open turn(s) send no more deltas on this feed", self.open.len()));
        }
        self.open.clear();
    }

    /// What the feed should log since the last call.
    pub fn take_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notes)
    }

    #[cfg(test)]
    pub fn tracked(&self) -> usize {
        self.open.len()
    }
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod sink_tests;
