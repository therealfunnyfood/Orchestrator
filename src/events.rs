//! Transcripts: CLI stream-json lines become UI events, saved per thread as
//! JSONL and pushed live to the window over the websocket. Images that tools
//! return are written to the media folder and referenced by path.

use crate::store::now;
use base64::Engine;
use serde_json::{json, Value};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::broadcast;

/// The most bytes of one text field in an event or a preview (`clip`).
pub const MAX_FIELD: usize = 8000;

pub struct Hub {
    dir: PathBuf,
    pub media_dir: PathBuf,
    pub tx: broadcast::Sender<String>,
    counter: AtomicU64,
    /// Per transcript: where each line starts, so v1 reads messages by `mid` without
    /// scanning the whole file each call (design §4 build note).
    index: std::sync::Mutex<std::collections::HashMap<String, MsgIndex>>,
    /// The turn running on each key: its turn_id, the last delta number (§4), and the
    /// assistant message (`part`, from 1) its deltas belong to (0.7.2b, C6).
    turns: std::sync::Mutex<std::collections::HashMap<String, (String, u64, u64)>>,
    /// What each key sent with tell_user in its running turn, so a final reply that only
    /// restates it is marked `restates_tell_user` (see `restates`).
    told: std::sync::Mutex<std::collections::HashMap<String, Vec<String>>>,
    /// Open v1 event streams: `message_created` is worked out only while one listens.
    pub v1_subs: std::sync::atomic::AtomicUsize,
    /// Held while a line is written and numbered, so `message_created` gets its own mid.
    write_lock: std::sync::Mutex<()>,
    /// Which transcripts each saved file belongs to (media an agent sent, files attached
    /// to a user message): a v1 client may attach only its workspace's (normalized path ->
    /// keys). Kept in `<media>/index.jsonl`.
    media_keys: std::sync::Mutex<std::collections::HashMap<String, Vec<String>>>,
}

/// A file path as the media index keys it: canonical, without Windows' `\\?\`, lowercase.
pub fn media_id(path: &std::path::Path) -> String {
    let full = path.canonicalize().map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| path.to_string_lossy().to_string());
    full.strip_prefix(r"\\?\").map(str::to_string).unwrap_or(full).to_lowercase()
}

/// A transcript's line offsets. `mid` n is line n (from 1): transcripts are append-only,
/// so a line's number never changes. A file removed and made again (reset, a thread
/// deleted and recreated) has a different first line, hence a new `thread_epoch`.
#[derive(Default)]
struct MsgIndex {
    epoch: String,
    offsets: Vec<u64>,
    end: u64,
}

/// A page of a transcript for v1: its epoch, the latest mid, and the messages asked for.
pub struct Page {
    pub epoch: String,
    pub latest: u64,
    pub messages: Vec<Value>,
}

/// The epoch of a transcript whose file doesn't exist yet or is empty.
pub const EMPTY_EPOCH: &str = "00000000";

impl Hub {
    pub fn new(dir: PathBuf, media_dir: PathBuf) -> Hub {
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::create_dir_all(&media_dir);
        let (tx, _) = broadcast::channel(8192);
        let mut keys: std::collections::HashMap<String, Vec<String>> = Default::default();
        for l in std::fs::read_to_string(media_dir.join("index.jsonl")).unwrap_or_default().lines() {
            let Ok(v) = serde_json::from_str::<Value>(l) else { continue };
            if let (Some(p), Some(k)) = (v["p"].as_str(), v["k"].as_str()) {
                let e = keys.entry(p.to_string()).or_default();
                if !e.iter().any(|x| x == k) {
                    e.push(k.to_string());
                }
            }
        }
        Hub { dir, media_dir, tx, counter: AtomicU64::new(0), index: Default::default(), turns: Default::default(), told: Default::default(), v1_subs: Default::default(), write_lock: Default::default(), media_keys: std::sync::Mutex::new(keys) }
    }

    /// Note that file `path` belongs to transcript `key`.
    pub fn record_media(&self, key: &str, path: &str) {
        let id = media_id(std::path::Path::new(path));
        let mut m = self.media_keys.lock().unwrap();
        let e = m.entry(id.clone()).or_default();
        if e.iter().any(|k| k == key) {
            return;
        }
        e.push(key.to_string());
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.media_dir.join("index.jsonl")) {
            let _ = writeln!(f, "{}", json!({"p": id, "k": key}));
        }
    }

    /// The transcripts file `path` belongs to.
    pub fn media_keys_of(&self, path: &std::path::Path) -> Vec<String> {
        self.media_keys.lock().unwrap().get(&media_id(path)).cloned().unwrap_or_default()
    }

    pub fn path(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.jsonl"))
    }

    /// Record an event in a thread's transcript and send it to live windows. Returns its
    /// time stamp (the chat anchor for "Jump to chat").
    pub fn emit(&self, key: &str, mut event: Value) -> f64 {
        let ts = now();
        event["ts"] = json!(ts);
        event["thread"] = json!(key);
        // Files attached to a user message belong to this transcript (the media index).
        if event.get("kind").and_then(Value::as_str) == Some("user") {
            if let Some(a) = event.get("attachments").and_then(Value::as_array) {
                for p in a.iter().filter_map(Value::as_str) {
                    self.record_media(key, p);
                }
            }
        }
        // A new transcript's first line carries a random seed, so its thread_epoch (a hash
        // of that line) differs from any earlier transcript of the same name (§4).
        if !self.path(key).exists() {
            event["epoch_seed"] = json!(format!("{:016x}", rand::random::<u64>()));
        }
        // An agent's replies carry the turn_id they answer (§4).
        if event.get("turn_id").is_none() && event.get("kind").and_then(Value::as_str) != Some("user") {
            if let Some((t, ..)) = self.turns.lock().unwrap().get(key) {
                event["turn_id"] = json!(t);
            }
        }
        // Secret values never reach a transcript or the window.
        let line = crate::vault::redact(&event.to_string());
        let guard = self.write_lock.lock().unwrap();
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(self.path(key)) {
            let _ = writeln!(f, "{line}");
        }
        let created = (self.v1_subs.load(Ordering::Relaxed) > 0).then(|| {
            let p = self.page(key, None, None, 1);
            json!({"kind": "v1", "event": "message_created", "thread": key, "mid": p.latest, "thread_epoch": p.epoch,
                "turn_id": event.get("turn_id"), "origin": origin_of(&event), "tainted": tainted(&origin_of(&event)), "message_kind": event.get("kind")})
        });
        drop(guard);
        let _ = self.tx.send(line);
        if let Some(c) = created {
            self.broadcast(c);
        }
        ts
    }

    /// A turn starts on `key` (its replies and deltas carry `turn_id`).
    pub fn turn_start(&self, key: &str, turn_id: &str) {
        self.turns.lock().unwrap().insert(key.to_string(), (turn_id.to_string(), 0, 0));
        self.told.lock().unwrap().remove(key);
    }

    /// The turn id running on `key`, if any.
    pub fn current_turn(&self, key: &str) -> Option<String> {
        self.turns.lock().unwrap().get(key).map(|(t, ..)| t.clone())
    }

    /// Forget the tell_user texts tracked for `key` (a new turn, or an imported history).
    pub fn forget_told(&self, key: &str) {
        self.told.lock().unwrap().remove(key);
    }

    /// The turn on `key` ended: `turn_ended {thread, turn_id}` (§3.9).
    pub fn turn_end(&self, key: &str) {
        self.told.lock().unwrap().remove(key);
        if let Some((t, ..)) = self.turns.lock().unwrap().remove(key) {
            self.broadcast(json!({"kind": "v1", "event": "turn_ended", "thread": key, "turn_id": t}));
        }
    }

    /// Send a transient event (not saved): state changes, streaming text. This redacts
    /// each event alone; a live feed also runs streamed deltas through a `TurnScrub`,
    /// which catches a secret split across them.
    pub fn broadcast(&self, event: Value) {
        let _ = self.tx.send(crate::vault::redact(&event.to_string()));
    }

    /// Messages by `mid` (§4): `after` gives the first `limit` after it, `before` the last
    /// `limit` before it, neither the last `limit`. Each message carries its `mid`.
    pub fn page(&self, key: &str, after: Option<u64>, before: Option<u64>, limit: usize) -> Page {
        use std::io::{BufRead, Read, Seek, SeekFrom};
        let empty = |latest| Page { epoch: EMPTY_EPOCH.into(), latest, messages: vec![] };
        let Ok(mut f) = std::fs::File::open(self.path(key)) else { return empty(0) };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let mut first = String::new();
        if std::io::BufReader::new(&mut f).read_line(&mut first).is_err() || !first.ends_with('\n') {
            return empty(0);
        }
        let epoch: String = crate::phone::sha256_hex(first.trim_end()).chars().take(8).collect();
        let mut all = self.index.lock().unwrap();
        let ix = all.entry(key.to_string()).or_default();
        if ix.epoch != epoch || len < ix.end {
            *ix = MsgIndex { epoch: epoch.clone(), offsets: vec![], end: 0 };
        }
        if len > ix.end && f.seek(SeekFrom::Start(ix.end)).is_ok() {
            let mut buf = vec![];
            let _ = (&mut f).take(len - ix.end).read_to_end(&mut buf);
            let mut at = 0usize;
            while let Some(nl) = buf[at..].iter().position(|&b| b == b'\n') {
                ix.offsets.push(ix.end + at as u64);
                at += nl + 1;
            }
            ix.end += at as u64;
        }
        let latest = ix.offsets.len() as u64;
        let limit = limit.max(1) as u64;
        let (lo, hi) = match (after, before) {
            (Some(a), b) => (a.saturating_add(1), a.saturating_add(limit).min(b.map_or(latest, |b| b.saturating_sub(1)).min(latest))),
            (None, Some(b)) => (b.saturating_sub(limit).max(1), b.saturating_sub(1).min(latest)),
            (None, None) => (latest.saturating_sub(limit - 1).max(1), latest),
        };
        let mut messages = vec![];
        if lo <= hi && lo >= 1 {
            let start = ix.offsets[(lo - 1) as usize];
            let stop = ix.offsets.get(hi as usize).copied().unwrap_or(ix.end);
            let mut buf = vec![0u8; (stop - start) as usize];
            if f.seek(SeekFrom::Start(start)).is_ok() && f.read_exact(&mut buf).is_ok() {
                for (i, line) in buf.split(|&b| b == b'\n').filter(|l| !l.is_empty()).enumerate() {
                    if let Ok(mut v) = serde_json::from_slice::<Value>(line) {
                        v["mid"] = json!(lo + i as u64);
                        messages.push(v);
                    }
                }
            }
        }
        Page { epoch, latest, messages }
    }

    pub fn history(&self, key: &str, limit: usize) -> Vec<Value> {
        let Ok(text) = std::fs::read_to_string(self.path(key)) else { return vec![] };
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(limit);
        lines[start..].iter().filter_map(|l| serde_json::from_str(l).ok()).collect()
    }

    /// Search one chat's transcript (case-insensitive) for `q`; hits newest first.
    pub fn search(&self, key: &str, thread: &str, q: &str, limit: usize) -> Vec<Value> {
        let Ok(text) = std::fs::read_to_string(self.path(key)) else { return vec![] };
        search_lines(&text, key, thread, q, limit)
    }

    pub fn remove(&self, key: &str) {
        let _ = std::fs::remove_file(self.path(key));
    }

    /// Save base64 data as a file in the media folder; returns its path.
    pub fn save_media(&self, key: &str, data_b64: &str, ext: &str) -> Option<String> {
        let bytes = base64::engine::general_purpose::STANDARD.decode(data_b64.trim()).ok()?;
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        let path = self.media_dir.join(format!("{}-{n}.{ext}", (now() * 1000.0) as u64));
        std::fs::write(&path, bytes).ok()?;
        let path = path.to_string_lossy().into_owned();
        self.record_media(key, &path);
        Some(path)
    }

    /// Translate one line of `claude --output-format stream-json` into UI events.
    /// Streaming deltas are broadcast directly (not saved); the rest are returned.
    pub fn translate(&self, key: &str, line: &Value) -> Vec<Value> {
        let mut out = vec![];
        let sub = !line.get("parent_tool_use_id").map_or(true, Value::is_null);
        match line.get("type").and_then(Value::as_str) {
            Some("stream_event") if !sub => {
                let ev = line.get("event").unwrap_or(&Value::Null);
                match ev.get("type").and_then(Value::as_str) {
                    Some("content_block_delta") => {
                        if let Some(t) = ev.pointer("/delta/text").and_then(Value::as_str) {
                            // n counts from 1 per turn, so a client drops repeats (§4); part
                            // counts the turn's assistant messages from 1 (C6).
                            let tn = self.turns.lock().unwrap().get_mut(key).map(|(id, n, part)| {
                                *n += 1;
                                (id.clone(), *n, (*part).max(1))
                            });
                            let mut d = json!({"kind": "delta", "thread": key, "text": t});
                            if let Some((id, n, part)) = tn {
                                d["turn_id"] = json!(id);
                                d["n"] = json!(n);
                                d["part"] = json!(part);
                            }
                            self.broadcast(d);
                        }
                    }
                    Some("message_start") => {
                        if let Some((.., part)) = self.turns.lock().unwrap().get_mut(key) {
                            *part += 1;
                        }
                        self.broadcast(json!({"kind": "draft_reset", "thread": key}));
                    }
                    _ => {}
                }
            }
            Some("assistant") => {
                let blocks = line.pointer("/message/content").and_then(Value::as_array);
                for b in blocks.into_iter().flatten() {
                    match b.get("type").and_then(Value::as_str) {
                        Some("text") => {
                            let text = b.get("text").and_then(Value::as_str).unwrap_or("");
                            if !text.trim().is_empty() {
                                let mut ev = json!({"kind": "text", "text": text, "sub": sub});
                                if !sub && self.told.lock().unwrap().get(key).is_some_and(|t| restates(text, t)) {
                                    ev["restates_tell_user"] = json!(true);
                                }
                                out.push(ev);
                            }
                        }
                        // Progress notes between tool calls can arrive as `thinking` blocks
                        // (empty unless the model writes one); show the non-empty ones in
                        // order, so a long turn doesn't go silent before its next tool call.
                        Some("thinking") => {
                            let text = b.get("thinking").and_then(Value::as_str).unwrap_or("");
                            if !text.trim().is_empty() {
                                out.push(json!({"kind": "thinking", "text": text, "sub": sub}));
                            }
                        }
                        Some("tool_use") => {
                            if !sub && b.get("name").and_then(Value::as_str) == Some("mcp__app__tell_user") {
                                if let Some(t) = b.pointer("/input/text").and_then(Value::as_str) {
                                    self.told.lock().unwrap().entry(key.to_string()).or_default().push(t.to_string());
                                }
                            }
                            let input = serde_json::to_string_pretty(b.get("input").unwrap_or(&Value::Null)).unwrap_or_default();
                            out.push(json!({
                                "kind": "tool_use", "id": b.get("id"), "name": b.get("name"),
                                "input": clip(&input), "sub": sub,
                            }));
                        }
                        _ => {}
                    }
                }
            }
            Some("user") => {
                let blocks = line.pointer("/message/content").and_then(Value::as_array);
                for b in blocks.into_iter().flatten() {
                    if b.get("type").and_then(Value::as_str) == Some("tool_result") {
                        let (text, images) = self.tool_result_parts(key, b.get("content").unwrap_or(&Value::Null));
                        out.push(json!({
                            "kind": "tool_result", "id": b.get("tool_use_id"), "text": clip(&text), "images": images,
                            "is_error": b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                        }));
                    }
                }
            }
            Some("result") => {
                self.told.lock().unwrap().remove(key);
                out.push(json!({
                    "kind": "result",
                    "subtype": line.get("subtype"),
                    "is_error": line.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                    "turns": line.get("num_turns"),
                    "cost": line.get("turn_cost_usd").or(line.get("total_cost_usd")).and_then(Value::as_f64).unwrap_or(0.0),
                    "duration_ms": line.get("duration_ms"),
                }));
            }
            _ => {}
        }
        out
    }

    fn tool_result_parts(&self, key: &str, content: &Value) -> (String, Vec<String>) {
        match content {
            Value::String(s) => (s.clone(), vec![]),
            Value::Array(items) => {
                let mut texts = vec![];
                let mut images = vec![];
                for i in items {
                    match i.get("type").and_then(Value::as_str) {
                        Some("text") => texts.push(i.get("text").and_then(Value::as_str).unwrap_or("").to_string()),
                        Some("image") => {
                            let mime = i.pointer("/source/media_type").and_then(Value::as_str).unwrap_or("image/png");
                            let ext = mime.rsplit('/').next().unwrap_or("png").replace("jpeg", "jpg");
                            match i.pointer("/source/data").and_then(Value::as_str).and_then(|d| self.save_media(key, d, &ext)) {
                                Some(path) => images.push(path),
                                None => texts.push("[image]".into()),
                            }
                        }
                        Some(other) => texts.push(format!("[{other}]")),
                        None => {}
                    }
                }
                (texts.join("\n"), images)
            }
            Value::Null => (String::new(), vec![]),
            other => (other.to_string(), vec![]),
        }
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
pub struct TurnScrub {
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

impl TurnScrub {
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
}

/// The app's fixed notice texts: the only notices whose origin is `system` (0.7.2b "Origin
/// and taint"). Every notice with variable text may hold agent text, so it's `agent`.
pub const NOTICE_STOPPED: &str = "stopped";
pub const NOTICE_NEW_CONVERSATION: &str = "new conversation";
pub const NOTICE_REOPENED: &str = "reopened: it has new work";
pub const NOTICE_NO_AUTO_RESUME: &str = "won't continue by itself after the usage limit resets";
pub const NOTICE_INTERRUPTED: &str = "interrupted: the app closed in the middle of this turn";
const SYSTEM_NOTICES: [&str; 5] = [NOTICE_STOPPED, NOTICE_NEW_CONVERSATION, NOTICE_REOPENED, NOTICE_NO_AUTO_RESUME, NOTICE_INTERRUPTED];

/// The sender of a note the app writes to a thread about a Needs you entry, a question or a
/// setting revert (`tell_agent`). It quotes agent text (titles, step and question text), so
/// it's never "you" (review-072s2a MED 2): its origin is `agent`.
pub const SENDER_APP_NOTE: &str = "app-note";
/// The sender of a user turn imported from a Claude Code session file (an agent can have
/// one imported, and the file is agent-writable): origin `agent`.
pub const SENDER_IMPORTED: &str = "imported";

/// Who wrote a stored message, for v1 (0.7.2b "Origin and taint"): `you` (the window or a
/// phone-signed chat), `client:<fp>` ("via"), `xws:<workspace>`, `system` (a fixed notice)
/// or `agent` (everything else, app relays of agent text included). Worked out from the
/// stored `kind` and `sender`, never from a stored `origin`. Fails closed: anything not
/// recognised is `agent`. Nothing stores buyer text as such yet, so `buyer` never appears.
/// Anything marked `imported` (any value but `false`) is `agent` whatever its sender: imports
/// made before 0.7.2b are stored as sender "you" with `imported: true` (review-072b2-s2b MED 1).
pub fn origin_of(ev: &Value) -> String {
    let s = |k: &str| ev.get(k).and_then(Value::as_str).unwrap_or("");
    if ev.get("imported").is_some_and(|v| !matches!(v, Value::Bool(false) | Value::Null)) {
        return "agent".into();
    }
    match s("kind") {
        "user" => match s("sender") {
            "you" => "you".into(),
            c if c.starts_with("client:") && c.len() > 7 => c.into(),
            x => match x.strip_prefix("xws:").and_then(|r| r.split('/').next()).filter(|w| !w.is_empty()) {
                Some(w) => format!("xws:{w}"),
                None => "agent".into(),
            },
        },
        "notice" if SYSTEM_NOTICES.contains(&s("text")) => "system".into(),
        _ => "agent".into(),
    }
}

/// Set `origin` and `tainted` on a message served over v1: `tainted` is false only for
/// `you` and `system`.
pub fn tag_origin(ev: &mut Value) {
    let o = origin_of(ev);
    ev["tainted"] = json!(tainted(&o));
    ev["origin"] = json!(o);
}

/// A stored message's `text` is served whole up to this many bytes; a longer one is cut
/// to its first `MESSAGE_TEXT_MAX` with `text_clipped: true`, and the text route serves
/// the rest (0.7.2b "Response size caps").
pub const MESSAGE_TEXT_MAX: usize = 256 * 1024;
/// The most bytes a served `text` (or a text-route piece) takes once JSON-escaped: control
/// characters (ANSI colours) take six bytes each, so the raw bytes alone don't bound it.
pub const MESSAGE_TEXT_ESCAPED_MAX: usize = 512 * 1024;
/// A message still over this once clipped keeps only its core fields
/// (`fields_clipped: true`): a page always holds its first entry, so each one is bounded.
pub const MESSAGE_SERVED_MAX: usize = 640 * 1024;

/// The bytes `s` takes inside a JSON string (serde_json's escaping).
pub fn json_len(s: &str) -> usize {
    s.chars().map(|ch| match ch {
        '"' | '\\' | '\n' | '\r' | '\t' | '\u{8}' | '\u{c}' => 2,
        c if (c as u32) < 0x20 => 6,
        c => c.len_utf8(),
    }).sum()
}

/// The byte length of the longest prefix of `s` whose JSON-escaped form is at most `max`
/// bytes (on a char boundary).
pub fn escaped_prefix(s: &str, max: usize) -> usize {
    let mut esc = 0;
    for (i, ch) in s.char_indices() {
        esc += json_len(ch.encode_utf8(&mut [0; 4]));
        if esc > max {
            return i;
        }
    }
    s.len()
}

/// The text a v1 client is served for a message: scrubbed for v1 (`scrub`, the app's
/// `v1_scrub`), then redacted (the one pipeline the list and the text route share, so a
/// clipped `text` is a prefix of it).
pub fn served_text(s: &str, scrub: &dyn Fn(&str) -> String) -> String {
    crate::vault::redact_clip(&scrub(s), crate::vault::Shape::AsIs, crate::vault::Cut::Bytes(usize::MAX)).0
}

/// The longest prefix of the served text `t` with at most `max` raw bytes and
/// `max_escaped` escaped ones, and whether it is all of `t`. Cut through `redact_clip`.
pub fn text_prefix(t: &str, max: usize, max_escaped: usize) -> (String, bool) {
    use crate::vault::{redact_clip, Cut, Shape};
    let (head, _) = redact_clip(t, Shape::AsIs, Cut::Bytes(max));
    let at = escaped_prefix(&head, max_escaped);
    let (head, _) = redact_clip(&head, Shape::AsIs, Cut::Bytes(at));
    let whole = head.len() == t.len();
    (head, whole)
}

/// Cut every string in `x`, at any depth, over `MAX_FIELD` bytes by `clip_cut`, scrubbed
/// (`scrub`) first so no cut splits a secret. Whether anything was cut.
pub fn clip_fields(x: &mut Value, scrub: &dyn Fn(&str) -> String) -> bool {
    match x {
        Value::String(s) if s.len() > MAX_FIELD => match clip_cut(&scrub(s)) {
            (c, true) => {
                *s = c;
                true
            }
            _ => false,
        },
        Value::Array(a) => a.iter_mut().fold(false, |acc, e| clip_fields(e, scrub) | acc),
        Value::Object(o) => o.iter_mut().fold(false, |acc, (_, e)| clip_fields(e, scrub) | acc),
        _ => false,
    }
}

/// Clip a message for a v1 list (0.7.2b caps, the orchestrator's decision 2): `text` over
/// `MESSAGE_TEXT_MAX` (or `MESSAGE_TEXT_ESCAPED_MAX` escaped) is cut with
/// `text_clipped: true`; every other string, at any depth, over `MAX_FIELD` bytes is cut
/// by `clip_cut` with `fields_clipped: true`. Each is scrubbed (`scrub`) before the cut, so
/// no cut splits a secret. A message still over `MESSAGE_SERVED_MAX` keeps only its core
/// fields.
pub fn clip_message(m: &mut Value, scrub: &dyn Fn(&str) -> String) {
    let Value::Object(o) = m else { return };
    let mut text_clipped = false;
    let mut fields_clipped = false;
    for (k, x) in o.iter_mut() {
        match (k.as_str(), &mut *x) {
            ("text", Value::String(s)) => {
                if s.len() > MESSAGE_TEXT_MAX || json_len(s) > MESSAGE_TEXT_ESCAPED_MAX {
                    let (head, whole) = text_prefix(&served_text(s, scrub), MESSAGE_TEXT_MAX, MESSAGE_TEXT_ESCAPED_MAX);
                    text_clipped = !whole;
                    *s = head;
                }
            }
            _ => fields_clipped |= clip_fields(x, scrub),
        }
    }
    if Value::Object(o.clone()).to_string().len() > MESSAGE_SERVED_MAX {
        o.retain(|k, _| matches!(k.as_str(), "mid" | "kind" | "sender" | "ts" | "text" | "turn_id" | "origin" | "tainted" | "text_clipped"));
        fields_clipped = true;
    }
    if text_clipped {
        o.insert("text_clipped".into(), json!(true));
    }
    if fields_clipped {
        o.insert("fields_clipped".into(), json!(true));
    }
}

/// Is text from `origin` tainted? False only for `you` and `system`.
pub fn tainted(origin: &str) -> bool {
    !matches!(origin, "you" | "system")
}

/// Redact `s`, then cut it to `MAX_FIELD` bytes. Redacting comes first: a secret cut in
/// two no longer matches, so redacting the clipped text would leave its first part in
/// clear. (Cutting a `[secret:NAME]` tag is harmless.)
pub fn clip(s: &str) -> String {
    clip_cut(s).0
}

/// `clip`, and whether it cut: the one rule for "was this preview clipped" (from the cut
/// itself, never from the preview's text, which an agent can write a marker into).
pub fn clip_cut(s: &str) -> (String, bool) {
    use crate::vault::{redact_clip, Cut, Shape};
    match redact_clip(s, Shape::AsIs, Cut::Bytes(MAX_FIELD)) {
        (s, 0) => (s, false),
        (s, more) => (format!("{s}\n…[{more} more chars]"), true),
    }
}

impl Hub {
    /// After a restart: mark conversations whose last turn never finished (the app
    /// was closed or crashed mid-turn) so the UI can offer to continue them.
    pub fn mark_interrupted(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else { return };
        for path in entries.filter_map(Result::ok).map(|e| e.path()) {
            if path.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else { continue };
            let Some(last) = text.lines().rev().find(|l| !l.trim().is_empty()) else { continue };
            let Ok(v) = serde_json::from_str::<Value>(last) else { continue };
            let kind = v.get("kind").and_then(Value::as_str).unwrap_or("");
            // A finished turn ends with its result (or a notice); anything else means it was cut off.
            if kind == "result" || kind == "notice" || !text.contains("\"kind\":\"user\"") {
                continue;
            }
            let key = path.file_stem().unwrap().to_string_lossy().into_owned();
            self.emit(&key, json!({"kind": "notice", "text": NOTICE_INTERRUPTED, "interrupted": true}));
        }
    }
}

/// The searchable words of a saved chat event: what the user, an agent or a question said.
fn event_text(ev: &Value) -> Option<String> {
    match ev.get("kind").and_then(Value::as_str)? {
        "user" | "text" => ev.get("text").and_then(Value::as_str).map(str::to_string),
        "question" => Some(
            ev.get("questions").and_then(Value::as_array)?.iter()
                .filter_map(|q| q.get("question").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join(" "),
        ),
        "answer" => ev.get("answers").filter(|a| !a.is_null()).map(|a| match a {
            Value::Object(m) => m.iter().map(|(k, v)| format!("{k} {}", v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string()))).collect::<Vec<_>>().join(" "),
            v => v.to_string(),
        }),
        _ => None,
    }
}

/// About 60 characters either side of the first match, on one line.
fn snippet(text: &str, lower: &str, q: &str) -> String {
    let one = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let Some(at) = lower.find(q) else { return one(&text.chars().take(120).collect::<String>()) };
    // Lowercasing can change byte lengths; go through char counts to stay on boundaries.
    let at_chars = lower[..at].chars().count();
    let q_chars = q.chars().count();
    let chars: Vec<char> = text.chars().collect();
    let start = at_chars.saturating_sub(60).min(chars.len());
    let end = (at_chars + q_chars + 60).min(chars.len());
    let mut s = one(&chars[start..end].iter().collect::<String>());
    if start > 0 {
        s = format!("…{s}");
    }
    if end < chars.len() {
        s.push('…');
    }
    s
}

/// Search JSONL transcript text; newest hits first, at most `limit`.
pub fn search_lines(text: &str, key: &str, thread: &str, q: &str, limit: usize) -> Vec<Value> {
    let q = q.trim().to_lowercase();
    if q.chars().count() < 2 {
        return vec![];
    }
    let mut out = vec![];
    for line in text.lines().rev() {
        if out.len() >= limit {
            break;
        }
        let Ok(ev) = serde_json::from_str::<Value>(line) else { continue };
        // Redacted before `snippet` cuts it: a secret added to the vault after this line
        // was saved is still in clear here.
        let Some(t) = event_text(&ev).map(|t| crate::vault::redact(&t)) else { continue };
        let lower = t.to_lowercase();
        if !lower.contains(&q) {
            continue;
        }
        out.push(json!({
            "key": key, "thread": thread, "ts": ev.get("ts").cloned().unwrap_or(Value::Null),
            "kind": ev.get("kind"), "sender": ev.get("sender").cloned().unwrap_or(Value::Null),
            "snippet": snippet(&t, &lower, &q),
        }));
    }
    out
}

/// Thread report flags for an orchestrator chat message the threads sent: the names in
/// its "[from thread X]" / "[from the X]" headers ("@X" for the app's own news).
pub fn report_from(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for l in text.lines() {
        let Some(inner) = l.trim().strip_prefix("[from ").and_then(|r| r.strip_suffix(']')) else { continue };
        let name = match inner.strip_prefix("thread ") {
            Some(n) => n.to_string(),
            None => format!("@{}", inner.strip_prefix("the ").unwrap_or(inner)),
        };
        if !out.contains(&name) {
            out.push(name);
        }
    }
    out
}

/// The scrubber's own rules that a live feed can't easily reach (the /ws tests in
/// web/ws_tests.rs run the rest end to end).
#[cfg(test)]
mod scrub_tests {
    use super::*;

    fn scrub(s: &str) -> String {
        s.replace("SECRETVALUE", "[x]")
    }

    /// A turn that starts again at n = 1 (same thread and turn id, its end never seen)
    /// drops what it held: the old text isn't sent as part of the new turn.
    #[test]
    fn a_turn_restarting_at_one_drops_the_old_held_text() {
        let mut sc = TurnScrub::default();
        assert_eq!(sc.push("", "t", "r", 1, "old text", 20, scrub).as_deref(), Some(""));
        assert_eq!(sc.push("", "t", "r", 1, "new", 20, scrub).as_deref(), Some(""));
        assert_eq!(sc.end("", "t", "r", scrub), Some((0, 2, "new".to_string())));
        assert_eq!(sc.end("", "t", "r", scrub), None, "ended once");
    }

    /// Turns are told apart by workspace too: the same thread and turn id in another
    /// workspace is another turn, so its half of a secret isn't joined to this one's.
    #[test]
    fn the_same_turn_id_in_another_workspace_is_another_turn() {
        let mut sc = TurnScrub::default();
        assert_eq!(sc.push("w1", "orchestrator", "t-1", 1, "a SECRE", 20, scrub).as_deref(), Some(""));
        assert_eq!(sc.push("w2", "orchestrator", "t-1", 2, "TVALUE b", 20, scrub), None, "w2 never saw n = 1");
        assert_eq!(sc.end("w2", "orchestrator", "t-1", scrub), None);
        assert_eq!(sc.end("w1", "orchestrator", "t-1", scrub), Some((0, 2, "a SECRE".to_string())));
    }

    /// A gap forward in `n` (a delta lost) stops the turn: the next deltas and the end
    /// send nothing, so the secret's first half held before the gap never goes out.
    #[test]
    fn a_forward_gap_in_n_stops_the_turn() {
        let mut sc = TurnScrub::default();
        assert_eq!(sc.push("", "t", "g", 1, "x SECRETV", 20, scrub).as_deref(), Some(""));
        assert_eq!(sc.push("", "t", "g", 3, "ALUE_K7 y", 20, scrub), None, "n 2 was lost");
        assert_eq!(sc.push("", "t", "g", 4, " more", 20, scrub), None);
        assert_eq!(sc.end("", "t", "g", scrub), None);
    }

    /// The hold rule alone, with this test's own redaction (no shared vault): holding
    /// back `len - 1` bytes catches the secret at every split into 2 and 3 deltas, and
    /// holding back one byte less lets part of it out.
    #[test]
    fn holding_back_len_minus_one_catches_every_split_and_one_less_does_not() {
        let whole = "before SECRETVALUE after";
        let hold = "SECRETVALUE".len() - 1;
        let run = |parts: &[&str], hold: usize| {
            let mut sc = TurnScrub::default();
            let mut out = String::new();
            for (i, p) in parts.iter().enumerate() {
                out += &sc.push("", "t", "h", i as u64 + 1, p, hold, scrub).unwrap();
            }
            out + &sc.end("", "t", "h", scrub).map(|(_, _, s)| s).unwrap_or_default()
        };
        let mut short_leaks = false;
        for i in 1..whole.len() {
            assert_eq!(run(&[&whole[..i], &whole[i..]], hold), "before [x] after", "split at {i}");
            short_leaks |= run(&[&whole[..i], &whole[i..]], hold - 1) != "before [x] after";
            for j in i + 1..whole.len() {
                assert_eq!(run(&[&whole[..i], &whole[i..j], &whole[j..]], hold), "before [x] after", "split at {i}, {j}");
            }
        }
        assert!(short_leaks, "with one byte less held, some split must leak");
    }

    /// The end scrubs the held text again: a secret that only the end's redaction knows
    /// (added to the vault since the last delta) is still replaced.
    #[test]
    fn the_end_scrubs_the_held_text_again() {
        let mut sc = TurnScrub::default();
        assert_eq!(sc.push("", "t", "e", 1, "tail SECRETVALUE", 20, |s: &str| s.to_string()).as_deref(), Some(""));
        assert_eq!(sc.end("", "t", "e", scrub), Some((0, 2, "tail [x]".to_string())));
    }

    /// review-072s2a MED 4: v1's streams use this scrubber with parts (`push_part`). A part
    /// change makes what that turn still holds context only (never sent in the new bubble),
    /// leaves another turn on the same thread alone, still catches a secret across the
    /// change, and `end` names the last part.
    #[test]
    fn a_part_change_keeps_the_old_tail_as_context_for_that_turn_only() {
        let mut sc = TurnScrub::default();
        let hold = 10;
        assert_eq!(sc.push_part("w", "t", "a", 1, 1, "first part text", hold, scrub).as_deref(), Some("first"));
        assert_eq!(sc.push_part("w", "t", "b", 1, 1, "other turn text!", hold, scrub).as_deref(), Some("other "));
        assert_eq!(sc.push_part("w", "t", "a", 2, 2, " second", hold, scrub).as_deref(), Some(""));
        assert_eq!(sc.end("w", "t", "a", scrub), Some((2, 3, " second".to_string())));
        assert_eq!(sc.push_part("w", "t", "b", 1, 2, " more", hold, scrub).as_deref(), Some("turn "));
        assert_eq!(sc.end("w", "t", "b", scrub), Some((1, 3, "text! more".to_string())));
        assert_eq!(sc.push_part("w", "t", "c", 1, 1, "aa SECRE", hold, scrub).as_deref(), Some(""));
        assert_eq!(sc.push_part("w", "t", "c", 2, 2, "TVALUE bb", hold, scrub).as_deref(), Some(""));
        assert_eq!(sc.end("w", "t", "c", scrub), Some((2, 3, "[x] bb".to_string())));
    }
}

/// review-072s2a MED 2: a message is `origin: "you"` only when its sender is "you", so
/// only the window's and the phone's own sends may make one. This lists every `"you"` in
/// the code (outside `*_tests.rs`): a new one fails here until it's added with a reason.
#[cfg(test)]
mod you_sender_scan {
    /// (file under src/, a substring of the line, why it's allowed). Every entry must
    /// still match a line.
    const ALLOWED: &[(&str, &str, &str)] = &[
        // The places a "you" sender is made: the user's own sends.
        ("main.rs", "app.send_to_thread(&target, &text, \"you\", attach, now)", "the window's send to a thread (IPC)"),
        ("main.rs", "app.send_to_thread(&name, &task, \"you\", vec![], false)", "the window's new thread with a task (IPC)"),
        ("app.rs", "text: text.into(), sender: \"you\".into(), attach, fork: None", "submit_orchestrator: the window's send to an orchestrator (main.rs, and pipeline_decide's redo below)"),
        ("app/pipeline_app.rs", "self.send_to_thread(&t, &text, \"you\", vec![], false)", "pipeline_decide: the window's Redo note (takes a WindowSeal; IPC only)"),
        ("app/v1_app.rs", "Queued { text: text.into(), sender: \"you\".into(), attach, turn_id", "v1_send_you: a phone-signed chat (takes ClientProof<Chat>)"),
        ("app.rs", "original.get(\"sender\").and_then(Value::as_str).unwrap_or(\"you\")", "edit_message (window or phone-signed edit): keeps the edited message's own sender"),
        // Checks of a sender, never a sender made.
        ("app.rs", "m.sender == \"you\" || m.paused_ok", "the paused-workspace gate"),
        ("app.rs", "msg.sender == \"you\"", "what a user message does (inject, lessons, the owed reply)"),
        ("app/v1b_app.rs", "m[\"sender\"].as_str() == Some(\"you\")", "a check"),
        ("app/auto_handoff_app.rs", "m.sender == \"you\" || m.sender.starts_with(\"client:\")", "auto handoff: is the user waiting (a check)"),
        ("app/auto_handoff_app.rs", "role: \"you\",", "test: the decision's input"),
        ("events.rs", "\"you\" => \"you\".into()", "origin_of: the rule"),
        ("events.rs", "matches!(origin, \"you\" | \"system\")", "tainted: the rule"),
        // A `by` label or a word, not a sender.
        ("main.rs", "set_resolved(&s(\"name\"), resolved, &s(\"note\"), \"you\")", "the window's resolve: who, in the audit"),
        ("api/v1_intents.rs", "c.app.set_resolved(&key, b.resolved, &b.note, \"you\")", "a phone-signed resolve: who, in the audit"),
        ("app.rs", "{ \"the orchestrator\" } else { \"you\" }", "a word in a notice"),
        // Tests inside non-test files.
        ("app/v1_app.rs", "assert_ne!(ev[\"sender\"], \"you\")", "test"),
        ("app/v1_app.rs", "let you = Queued { text: \"hi\".into(), sender: \"you\".into()", "test"),
        ("app.rs", "user_event(&q(\"you\", \"[from thread alpha] typed by the user\")", "test"),
        ("events.rs", "\"text\": \"Please post the Fiverr gig\", \"sender\": \"you\"", "test"),
        ("events.rs", "assert_eq!(hits[3][\"sender\"], \"you\")", "test"),
        ("api/taint.rs", "\"origin\": \"you\"", "test: forged origins"),
        ("api/v1_events.rs", "\"turn_id\": \"t-1\", \"origin\": \"you\"", "test"),
    ];

    fn files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                files(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") && !p.to_string_lossy().ends_with("_tests.rs") {
                out.push(p);
            }
        }
    }

    #[test]
    fn every_you_in_the_code_is_listed() {
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut all = vec![];
        files(&src, &mut all);
        let mut used = vec![false; ALLOWED.len()];
        let mut unlisted = vec![];
        for p in all {
            let rel = p.strip_prefix(&src).unwrap().to_string_lossy().replace('\\', "/");
            let text = std::fs::read_to_string(&p).unwrap();
            for (i, line) in text.lines().enumerate() {
                if !line.contains("\"you\"") || line.trim_start().starts_with("//") {
                    continue;
                }
                match ALLOWED.iter().position(|(f, s, _)| *f == rel && line.contains(s)) {
                    Some(k) => used[k] = true,
                    None => unlisted.push(format!("{rel}:{}: {}", i + 1, line.trim())),
                }
            }
        }
        assert!(unlisted.is_empty(), "a \"you\" not in the list (a new place that could make a message the user's?):\n{}", unlisted.join("\n"));
        let stale: Vec<_> = ALLOWED.iter().zip(&used).filter(|(_, u)| !**u).map(|(a, _)| a.1).collect();
        assert!(stale.is_empty(), "entries that match no line: {stale:?}");
    }
}

#[cfg(test)]
mod search_tests {
    use super::*;

    #[test]
    fn search_finds_chat_words_newest_first() {
        let lines = [
            json!({"kind": "user", "text": "Please post the Fiverr gig", "sender": "you", "ts": 1.0}),
            json!({"kind": "tool_use", "name": "x", "input": "fiverr in a tool call is not chat", "ts": 2.0}),
            json!({"kind": "text", "text": "Done: the FIVERR gig is live. ".repeat(10), "ts": 3.0}),
            json!({"kind": "question", "questions": [{"question": "Which Fiverr tier?"}], "ts": 4.0}),
            json!({"kind": "answer", "answers": {"Which Fiverr tier?": "Basic"}, "ts": 5.0}),
            json!({"kind": "notice", "text": "fiverr notice", "ts": 6.0}),
        ];
        let text = lines.iter().map(|l| l.to_string()).collect::<Vec<_>>().join("\n") + "\nnot json fiverr";
        let hits = search_lines(&text, "k1", "orchestrator", "fiverr", 50);
        let ts: Vec<f64> = hits.iter().map(|h| h["ts"].as_f64().unwrap()).collect();
        assert_eq!(ts, vec![5.0, 4.0, 3.0, 1.0]);
        assert_eq!(hits[3]["sender"], "you");
        assert_eq!(hits[3]["key"], "k1");
        let long = hits[2]["snippet"].as_str().unwrap();
        assert!(long.to_lowercase().contains("fiverr") && long.ends_with('…') && long.chars().count() < 140, "{long}");
        // Capped, and too-short queries find nothing.
        assert_eq!(search_lines(&text, "k1", "o", "fiverr", 2).len(), 2);
        assert!(search_lines(&text, "k1", "o", "f", 50).is_empty());
        assert!(search_lines(&text, "k1", "o", "nothing here", 50).is_empty());
        // Non-ASCII text near the match doesn't break the snippet.
        let t = json!({"kind": "text", "text": "ÄÖÜ café straße — Größe gig", "ts": 9.0}).to_string();
        assert_eq!(search_lines(&t, "k", "o", "größe", 5)[0]["snippet"], "ÄÖÜ café straße — Größe gig");
    }

    #[test]
    fn report_headers_name_their_threads() {
        let t = "[from thread alpha]\nalpha finished.\n\n[from the approval queue]\nq1 approved\n\n[from thread beta]\nhi";
        assert_eq!(report_from(t), vec!["alpha", "@approval queue", "beta"]);
        assert!(report_from("plain text").is_empty());
    }
}

/// Whether a turn's final reply `text` only restates what that turn already sent with
/// tell_user (`told`), so the window can fold it instead of showing a second bubble.
/// Compared as lowercase words (letters and digits only). It restates when either
/// (a) its words appear word-for-word, in order, inside ONE tell_user message, starting
///     at the message's start or right after . ! ? : or a newline, with no negation word
///     just before the run (so a fragment can't drop a "not"), or
/// (b) it adds nothing to one tell_user message: its words are a subsequence of that
///     message's words, the message has at most max(1, 10% of its words) extra words, and
///     no extra word is a negation or contains a digit; and the reply doesn't end in "?".
/// Text with no words never counts, and tell_user messages with no words are ignored.
/// Anything else is kept, so a reply with a word the user hasn't seen is never hidden.
pub fn restates(text: &str, told: &[String]) -> bool {
    // Words are runs of letters and digits; a '-' that starts a word and comes right before
    // a digit stays attached, so "-5" is not "5" (in "3-5" it follows a digit: two words).
    fn tokens(s: &str) -> Vec<(String, bool)> {
        let cs: Vec<char> = s.chars().collect();
        let mut out: Vec<(String, bool)> = vec![];
        let (mut at_start, mut cur) = (true, String::new());
        for (i, &c) in cs.iter().enumerate() {
            let minus = c == '-' && cur.is_empty() && cs.get(i + 1).is_some_and(|d| d.is_ascii_digit());
            if c.is_alphanumeric() || minus {
                if cur.is_empty() {
                    out.push((String::new(), at_start));
                    at_start = false;
                }
                cur.extend(c.to_lowercase());
                out.last_mut().unwrap().0 = cur.clone();
            } else {
                cur.clear();
                if matches!(c, '.' | '!' | '?' | ':' | '\n') {
                    at_start = true;
                }
            }
        }
        out
    }
    fn words(s: &str) -> Vec<String> {
        tokens(s).into_iter().map(|t| t.0).collect()
    }
    let w = words(text);
    if w.is_empty() || told.is_empty() {
        return false;
    }
    // Each tell_user's words, and whether each one starts a sentence.
    fn starts(s: &str) -> Vec<bool> {
        tokens(s).into_iter().map(|t| t.1).collect()
    }
    let is_neg = |w: &str| matches!(w, "not" | "no" | "never" | "none" | "nothing" | "neither" | "nor" | "cannot" | "without" | "t");
    let told: Vec<&String> = told.iter().filter(|t| !words(t).is_empty()).collect();
    let flags: Vec<Vec<bool>> = told.iter().map(|t| starts(t)).collect();
    let told: Vec<Vec<String>> = told.iter().map(|t| words(t)).collect();
    if told.iter().zip(&flags).any(|(t, f)| {
        t.windows(w.len()).enumerate().any(|(k, win)| win == w.as_slice() && f[k] && (k == 0 || !is_neg(&t[k - 1])))
    }) {
        return true;
    }
    if text.trim_end().ends_with('?') {
        return false;
    }
    told.iter().any(|t| {
        // The reply's words must be a subsequence of the message's words.
        let mut it = t.iter();
        if !w.iter().all(|x| it.any(|y| y == x)) {
            return false;
        }
        // Few extra words, and none that changes the meaning when left out: a negation
        // or a number the reply doesn't repeat as often as the message has it.
        if t.len() - w.len() > 1usize.max(t.len() / 10) {
            return false;
        }
        let count = |v: &[String], x: &str| v.iter().filter(|y| *y == x).count();
        !t.iter().any(|x| (is_neg(x) || x.chars().any(|c| c.is_ascii_digit())) && count(t, x) > count(&w, x))
    })
}

#[cfg(test)]
mod thinking_tests {
    use super::Hub;
    use serde_json::{json, Value};

    /// harness-audit H4: a non-empty `thinking` block is shown, in order before the tool call
    /// that follows it; an empty one (the default) adds nothing.
    #[test]
    fn non_empty_thinking_blocks_are_shown_before_the_next_tool_use() {
        let dir = std::env::temp_dir().join(format!("orch-thinking-{}", std::process::id()));
        let hub = Hub::new(dir.join("t"), dir.join("m"));
        let line = json!({"type": "assistant", "message": {"content": [
            {"type": "thinking", "thinking": "", "signature": "s0"},
            {"type": "thinking", "thinking": "Checking the config before the build.", "signature": "s1"},
            {"type": "tool_use", "id": "tu1", "name": "Bash", "input": {"command": "cargo build"}},
            {"type": "thinking", "thinking": "  \n ", "signature": "s2"},
        ]}});
        let out = hub.translate("w1", &line);
        let kinds: Vec<&str> = out.iter().map(|e| e["kind"].as_str().unwrap_or("")).collect();
        assert_eq!(kinds, ["thinking", "tool_use"], "{out:?}");
        assert_eq!(out[0]["text"], "Checking the config before the build.");
        assert_eq!(out[0]["sub"], Value::Bool(false));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod restates_tests {
    use super::restates;

    fn t(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn same_or_contained_text_is_a_restatement() {
        let told = t(&["Done: the fix is merged on main. Tests pass (412)."]);
        assert!(restates("done — the fix is merged on main; tests pass (412)", &told));
        assert!(restates("The fix is merged on main.", &told));
    }

    #[test]
    fn near_equal_text_is_a_restatement() {
        let told = t(&["Two threads are running: dup-reply builds the fix and local-backend tests the model, about twenty minutes from now, then I report back here with results for both of them."]);
        // one word fewer than the message (a 31-word one): within 10%
        assert!(restates("Two threads are running: dup-reply builds the fix and local-backend tests the model, about twenty minutes from now, then I report back here with results for both.", &told));
    }

    #[test]
    fn replies_with_new_information_stay_unfolded() {
        let long = t(&["Merged the fix on main and rebuilt everything. The installer crate is updated too. I'll start the release build next and tell you when it's published."]);
        assert!(!restates("Done, all 3 passed.", &long));
        assert!(!restates("Release is ready.", &t(&["The release is not ready yet."])));
        assert!(!restates("The release is ready.", &t(&["The release is not ready."])), "negation dropped");
        let rep = "Merged the fix on main and rebuilt everything.";
        assert!(!restates(&format!("{rep} I need you to approve the release."), &t(&[rep])));
        assert!(!restates("2 passed, 3 failed.", &t(&["3 passed, 2 failed."])));
        assert!(!restates("The deploy succeeded.", &t(&["The deploy crashed."])), "swap counts both sides");
        assert!(!restates("Please approve the release.", &t(&["Please reject the release."])), "swap counts both sides");
        assert!(!restates("All tests passed.", &t(&["Not all tests passed."])), "fragment drops a not");

        let q = "Tests pass for all of the modules we built today including the installer and the app and the docs now";
        assert!(restates(&q.replace(" the app", ""), &t(&[q])), "same without the question mark folds");
        assert!(!restates(&format!("{}?", q.replace(" the app", "")), &t(&[q])), "question");
        let twenty = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango";
        let swap = |x: &str| twenty.replace("juliet", x);
        assert!(!restates(&swap("zed"), &t(&[twenty])), "a swapped word is never folded");
        assert!(!restates(&swap("10"), &t(&[twenty])), "number differs");
        assert!(!restates(&swap("zed").replace("kilo", "yak").replace("lima", "elk").replace("mike", "owl"), &t(&[twenty])), "over the 10% limit");
        assert!(!restates(&swap("not"), &t(&[twenty])), "negation differs");
    }

    #[test]
    fn a_fragment_folds_only_from_a_sentence_start() {
        let told = t(&["Release built. Tests pass: all green, then I publish."]);
        assert!(restates("Tests pass: all green, then I publish.", &told));
        assert!(!restates("Green, then I publish.", &told), "starts mid-sentence");
        assert!(!restates("All tests passed.", &t(&["No. All tests passed."])), "negation right before the run");
    }

    #[test]
    fn near_equal_folds_only_when_the_reply_adds_nothing() {
        let twenty = "alpha bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec romeo sierra tango";
        assert!(restates(&twenty.replace("kilo ", ""), &t(&[twenty])), "one harmless word dropped from 20");
        assert!(!restates(&twenty.replace("kilo ", "").replace("lima ", "").replace("mike ", ""), &t(&[twenty])), "three dropped: over 10%");
        assert!(!restates(&format!("{twenty} extra"), &t(&[twenty])), "an extra word the user hasn't seen");
        let long = "The nightly job ran through every stage and the deploy succeeded on the first try with no retries needed anywhere today";
        assert!(!restates(&long.replace("succeeded", "crashed"), &t(&[long])), "swap in a long message");
        let neg = "The deploy did not succeed";
        assert!(!restates("The deploy did succeed.", &t(&[neg])), "dropped negation");
        let num = "Everything is merged and the release candidate build 7 is ready for you to look at when you are back at the desk";
        assert!(!restates(&num.replace(" 7", ""), &t(&[num])), "dropped number");
        assert!(!restates("Blocked.", &t(&[""])), "empty tell_user ignored");
    }

    #[test]
    fn copies_of_a_negation_are_counted_and_short_messages_get_no_slack() {
        let two = "alpha not bravo charlie delta echo foxtrot golf hotel india juliet kilo lima mike november oscar papa quebec not romeo sierra";
        assert!(!restates(&two.replace(" quebec not", " quebec"), &t(&[two])), "one of two nots dropped");
        let one = two.replace("alpha not", "alpha");
        assert!(restates(&one.replace(" quebec", ""), &t(&[&one])), "a harmless drop in the same text folds");
        let short = "alpha bravo charlie delta echo foxtrot";
        assert!(restates("alpha bravo charlie delta foxtrot", &t(&[short])), "1 dropped of 6 folds");
        assert!(!restates("alpha bravo delta foxtrot", &t(&[short])), "2 dropped of 6 doesn't");
    }

    #[test]
    fn a_minus_sign_stays_with_its_number() {
        assert!(!restates("The score is 5.", &t(&["The score is -5."])));
        assert!(!restates("Offset is 5 now", &t(&["Offset is -5 now"])));
        assert!(restates("The score is -5.", &t(&["The score is -5. Next, review."])));
        assert!(restates("well-known 5", &t(&["well-known 5"])), "a hyphen inside a word is a split, not a sign");
    }

    #[test]
    fn genuinely_different_text_is_kept() {
        let told = t(&["Starting the build now, back in about 10 minutes."]);
        assert!(!restates("The build failed: the installer crate is missing a dependency. I'll add it and retry.", &told));
    }

    #[test]
    fn no_tell_user_keeps_the_text() {
        assert!(!restates("All done, merged on main.", &[]));
    }

    #[test]
    fn translate_marks_only_a_final_reply_that_restates_tell_user() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("orch-restates-{:016x}", rand::random::<u64>()));
        let hub = super::Hub::new(dir.join("t"), dir.join("m"));
        let msg = |c: serde_json::Value| json!({"type": "assistant", "message": {"content": c}});
        let tell = msg(json!([{"type": "tool_use", "id": "u1", "name": "mcp__app__tell_user", "input": {"text": "Merged on main, tests pass."}}]));
        let say = |s: &str| hub.translate("orch", &msg(json!([{"type": "text", "text": s}])))[0].get("restates_tell_user").cloned();
        assert_eq!(say("Merged on main, tests pass."), None, "no tell_user yet: kept");
        hub.translate("orch", &tell);
        assert_eq!(say("Merged on main; tests pass."), Some(json!(true)));
        assert_eq!(say("Next I'll start the release build."), None);
        assert!(hub.translate("other", &msg(json!([{"type": "text", "text": "Merged on main, tests pass."}])))[0].get("restates_tell_user").is_none(), "per key");
        hub.translate("orch", &json!({"type": "result"}));
        assert_eq!(say("Merged on main, tests pass."), None, "a new turn forgets the old tell_user");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sub_agent_text_neither_folds_nor_is_tracked() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("orch-restates-{:016x}", rand::random::<u64>()));
        let hub = super::Hub::new(dir.join("t"), dir.join("m"));
        let main = |c: serde_json::Value| json!({"type": "assistant", "message": {"content": c}});
        let sub = |c: serde_json::Value| json!({"type": "assistant", "parent_tool_use_id": "p1", "message": {"content": c}});
        let tell = |x: &str| json!([{"type": "tool_use", "id": "u1", "name": "mcp__app__tell_user", "input": {"text": x}}]);
        let txt = |x: &str| json!([{"type": "text", "text": x}]);
        // a sub-agent's tell_user is not tracked: main text equal to it stays
        hub.translate("k", &sub(tell("Merged on main, tests pass.")));
        assert!(hub.translate("k", &main(txt("Merged on main, tests pass.")))[0].get("restates_tell_user").is_none());
        // a sub-agent's text is never folded, even when it repeats a main tell_user
        hub.translate("k", &main(tell("Merged on main, tests pass.")));
        assert!(hub.translate("k", &sub(txt("Merged on main, tests pass.")))[0].get("restates_tell_user").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn turn_boundaries_and_import_clear_tracked_tell_user() {
        use serde_json::json;
        let dir = std::env::temp_dir().join(format!("orch-restates-{:016x}", rand::random::<u64>()));
        let hub = super::Hub::new(dir.join("t"), dir.join("m"));
        let tell = json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "u1", "name": "mcp__app__tell_user", "input": {"text": "Merged on main, tests pass."}}]}});
        let text = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "Merged on main, tests pass."}]}});
        let folded = |hub: &super::Hub| hub.translate("k", &text)[0].get("restates_tell_user").is_some();
        hub.translate("k", &tell);
        assert!(folded(&hub));
        hub.turn_start("k", "t2"); // no result line came
        assert!(!folded(&hub), "turn_start clears");
        hub.translate("k", &tell);
        hub.turn_end("k"); // no result line came
        assert!(!folded(&hub), "turn_end clears");
        hub.translate("k", &tell);
        hub.forget_told("k");
        assert!(!folded(&hub), "forget_told clears");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wordless_text_is_kept() {
        assert!(!restates("👍", &t(&["👍 ok"])));
    }

    #[test]
    fn a_range_is_two_numbers_not_a_negative() {
        // "3-5" must not fold into a reply that names only one end of the range.
        assert!(!restates("Tests 5 failed.", &t(&["Tests 3-5 failed."])));
        // "3-5" reads as the words 3 and 5 (the '-' follows a digit, so it is no minus sign).
        assert!(restates("Tests 3 5 failed.", &t(&["Tests 3-5 failed."])));
        // A real minus sign stays attached: "-5" is not "5".
        assert!(!restates("Tests 5 failed.", &t(&["Tests -5 failed."])));
    }
}
