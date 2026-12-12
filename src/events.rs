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
    /// The bus. Private: only `emit`, `broadcast` and the stream sink send on it, so every
    /// line on it is redacted (scrub plan §2.2).
    tx: broadcast::Sender<String>,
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
    /// The secret set every line sent or saved is redacted with (the app's: vault, API
    /// token and MCP secrets).
    secrets: std::sync::Arc<crate::scrub::Secrets>,
    /// The producer's stream scrubber: a delta goes on the bus only as the safe prefix of
    /// its turn's text so far (a secret split across deltas is caught here, once, for
    /// every subscriber).
    stream: std::sync::Mutex<crate::scrub::StreamScrub>,
    /// The scoped bus (A4, W3): every line sent, with its workspace stamp, for
    /// `subscribe_ws`. Private like `tx`: only `put` sends on it.
    #[cfg(test)] // V2 removes this cfg(test)
    scoped: broadcast::Sender<HubEvent>,
    /// Conversation key → workspace id, rebuilt by `Store::save` (`workspaces::Scopes`).
    #[cfg(test)] // V2 removes this cfg(test)
    scopes: std::sync::Arc<crate::workspaces::Scopes>,
}

/// One line on the scoped bus: the redacted line and the workspace it belongs to, stamped
/// once by the producer (`emit`, `broadcast`, the stream sink). None = no workspace known:
/// such an event never reaches a workspace subscriber.
#[cfg(test)] // V2 removes this cfg(test)
#[derive(Clone, Debug)]
pub struct HubEvent {
    pub ws: Option<crate::workspaces::WorkspaceId>,
    pub line: String,
}

/// Does an event stamped `stamp` belong to a subscriber of `want`? Only an equal stamp
/// does: an unstamped event matches no workspace (I6).
#[cfg(test)] // V2 removes this cfg(test)
fn in_scope(stamp: &Option<crate::workspaces::WorkspaceId>, want: &crate::workspaces::WorkspaceId) -> bool {
    stamp.as_ref() == Some(want)
}

/// A receiver of one workspace's events (`Hub::subscribe_ws`): yields the lines stamped with
/// that workspace, skipping every other line; a lag is reported as broadcast's is.
#[cfg(test)] // V2 removes this cfg(test)
pub struct WsReceiver {
    rx: broadcast::Receiver<HubEvent>,
    ws: crate::workspaces::WorkspaceId,
}

#[cfg(test)] // V2 removes this cfg(test)
impl WsReceiver {
    pub async fn recv(&mut self) -> Result<String, broadcast::error::RecvError> {
        loop {
            let ev = self.rx.recv().await?;
            if in_scope(&ev.ws, &self.ws) {
                return Ok(ev.line);
            }
        }
    }

    pub fn try_recv(&mut self) -> Result<String, broadcast::error::TryRecvError> {
        loop {
            let ev = self.rx.try_recv()?;
            if in_scope(&ev.ws, &self.ws) {
                return Ok(ev.line);
            }
        }
    }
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
    /// A hub redacting with the vault only (tests).
    #[cfg(test)]
    pub fn new(dir: PathBuf, media_dir: PathBuf) -> Hub {
        Hub::with_secrets(dir, media_dir, crate::scrub::Secrets::global_vault_only().clone())
    }

    /// A hub redacting every event with `secrets`.
    pub fn with_secrets(dir: PathBuf, media_dir: PathBuf, secrets: std::sync::Arc<crate::scrub::Secrets>) -> Hub {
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
        Hub {
            dir, media_dir, tx, counter: AtomicU64::new(0), index: Default::default(), turns: Default::default(), told: Default::default(), v1_subs: Default::default(), write_lock: Default::default(), media_keys: std::sync::Mutex::new(keys), secrets, stream: Default::default(),
            #[cfg(test)] // V2 removes this cfg(test)
            scoped: broadcast::channel(8192).0,
            #[cfg(test)] // V2 removes this cfg(test)
            scopes: Default::default(),
        }
    }

    /// This hub, stamping events from `scopes` (the store's index; App::new).
    #[cfg(test)] // V2 removes this cfg(test)
    pub fn scoped_by(mut self, scopes: std::sync::Arc<crate::workspaces::Scopes>) -> Hub {
        self.scopes = scopes;
        self
    }

    /// The secret set this hub redacts with.
    pub fn secrets(&self) -> &std::sync::Arc<crate::scrub::Secrets> {
        &self.secrets
    }

    /// A new receiver of every line on the bus, any workspace or none (every line on it is
    /// redacted): the window, the business feed and loopback v1.
    pub fn subscribe_all(&self) -> broadcast::Receiver<String> {
        self.tx.subscribe()
    }

    /// A new receiver of the lines stamped with workspace `ws` only (an unstamped line never
    /// matches): what a guest's event stream reads, before `share::guest_events::filter`.
    #[cfg(test)] // V2 removes this cfg(test)
    pub fn subscribe_ws(&self, ws: &crate::workspaces::WorkspaceId) -> WsReceiver {
        WsReceiver { rx: self.scoped.subscribe(), ws: ws.clone() }
    }

    /// The workspace an event belongs to: its thread's (`thread`), a business event's
    /// (`ws`, an orchestrator key) or a pipeline's (`workspace`, a folder), from the index;
    /// None for anything else or a key the index doesn't hold.
    #[cfg(test)] // V2 removes this cfg(test)
    fn stamp(&self, event: &Value) -> Option<crate::workspaces::WorkspaceId> {
        let s = |k: &str| event.get(k).and_then(Value::as_str);
        if let Some(t) = s("thread") {
            return self.scopes.get(t);
        }
        match s("kind")? {
            "business" => self.scopes.get(s("ws")?),
            "pipeline" => self.scopes.get(&crate::app::orch_key(s("workspace")?)),
            _ => None,
        }
    }

    /// Put one redacted line on the bus, and with its stamp on the scoped bus.
    fn put(&self, event: &Value, line: String) {
        #[cfg(test)] // V2 removes this cfg(test)
        if self.scoped.receiver_count() > 0 {
            let _ = self.scoped.send(HubEvent { ws: self.stamp(event), line: line.clone() });
        }
        #[cfg(not(test))] // V2 removes this line (the scoped bus above reads `event`)
        let _ = event;
        let _ = self.tx.send(line);
    }

    #[cfg(test)]
    pub fn receiver_count(&self) -> usize {
        self.tx.receiver_count()
    }

    /// Put a raw line on the bus (a test of what a feed does with a line it can't parse).
    #[cfg(test)]
    pub fn inject_raw_for_test(&self, line: String) {
        let _ = self.tx.send(line);
    }

    /// How many turns the producer's scrubber tracks.
    #[cfg(test)]
    pub fn stream_tracked(&self) -> usize {
        self.stream.lock().unwrap().tracked()
    }

    /// Run delta `n` of `turn` on `key` through the producer's scrubber: the text to send
    /// (possibly empty), or None to drop it. Fails closed: a poisoned scrubber drops the
    /// delta, and every later delta for the hub's lifetime (a poisoned lock stays poisoned;
    /// `turn_end` then sends no flush either).
    fn stream_push(&self, key: &str, turn: &str, part: u64, n: u64, text: &str) -> Option<String> {
        let hold = self.secrets.max_len().saturating_sub(1);
        let mut sc = self.stream.lock().ok()?;
        let out = sc.push_part("", key, turn, part, n, text, hold, |t| self.secrets.redact(t));
        self.log_stream_notes(&mut sc);
        out
    }

    fn log_stream_notes(&self, sc: &mut crate::scrub::StreamScrub) {
        let notes = sc.take_notes();
        if let (false, Some(data)) = (notes.is_empty(), self.dir.parent()) {
            for note in notes {
                crate::config::log_line(data, &format!("hub stream: {note}"));
            }
        }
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
        let line = self.secrets.redact(&event.to_string());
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
        self.put(&event, line);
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
    /// First the text the producer still holds for the turn goes out as a last delta
    /// (`flush: true`), then `turn_ended`.
    pub fn turn_end(&self, key: &str) {
        self.told.lock().unwrap().remove(key);
        let turn = self.turns.lock().unwrap().remove(key);
        if let Some((t, ..)) = turn {
            let held = self.stream.lock().ok().and_then(|mut sc| sc.end("", key, &t, |x| self.secrets.redact(x)));
            if let Some((part, n, text)) = held {
                self.send(json!({"kind": "delta", "thread": key, "turn_id": t, "n": n, "part": part, "text": text, "flush": true}));
            }
            self.broadcast(json!({"kind": "v1", "event": "turn_ended", "thread": key, "turn_id": t}));
        }
    }

    /// Send a transient event (not saved): state changes, notices. Redacted with the hub's
    /// set. A `delta` is refused: streamed text goes on the bus only through the stream sink
    /// (`translate`, `turn_end`), which holds back a secret split across deltas.
    pub fn broadcast(&self, event: Value) {
        if event.get("kind").and_then(Value::as_str) == Some("delta") {
            return;
        }
        self.send(event);
    }

    /// The one place a line goes on the bus, redacted with the hub's set.
    fn send(&self, event: Value) {
        let line = self.secrets.redact(&event.to_string());
        self.put(&event, line);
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
                            // The first part is 1 even with no message_start before it, so the
                            // next message_start always starts a new part (the producer's held
                            // tail of the last part becomes context only, never sent).
                            let tn = self.turns.lock().unwrap().get_mut(key).map(|(id, n, part)| {
                                *n += 1;
                                *part = (*part).max(1);
                                (id.clone(), *n, *part)
                            });
                            // A delta with no running turn can't be tracked: never sent.
                            if let Some((id, n, part)) = tn {
                                if let Some(sent) = self.stream_push(key, &id, part, n, t) {
                                    self.send(json!({"kind": "delta", "thread": key, "text": sent, "turn_id": id, "n": n, "part": part}));
                                }
                            }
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
        ("share/guest_events.rs", "\"you\" => \"host\",", "reads an origin to map it for a guest (SW2 A4); never makes a message the user's"),
        // Tests inside non-test files.
        ("app/v1_app.rs", "assert_ne!(ev[\"sender\"], \"you\")", "test"),
        ("app/v1_app.rs", "let you = Queued { text: \"hi\".into(), sender: \"you\".into()", "test"),
        ("app/brain_compress_app.rs", "for sender in [\"orchestrator\", \"you\", \"app\"]", "test: a compress thread refuses every sender's message"),
        ("app/brain_compress_app.rs", "steer(\"you\")", "test: a \"you\" message to a compress thread is refused at the queue"),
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

#[cfg(test)]
mod scope_tests;
