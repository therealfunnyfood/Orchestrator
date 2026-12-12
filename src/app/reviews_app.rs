//! Review packets, the wiring (reviews.rs; docs/review-packet-protocol.md). The store is the
//! only authority: `review_open` adds an open, unbound packet; `create_thread_as` binds it to
//! the new reviewer's row (name, created_at) in the same store lock that adds the row;
//! `review_verdict` records the verdict and closes the packet, then writes the people copies.

use super::App;
use crate::reviews::{self, Packet};
use crate::store::{now, Store};
use serde_json::Value;
use std::path::Path;

fn s<'a>(args: &'a Value, k: &str) -> &'a str {
    args.get(k).and_then(Value::as_str).unwrap_or("")
}

/// Bind packet `id` of workspace `ws` to the thread (name, created_at) being created. Called
/// under the store lock that adds the row: a packet already bound, closed, unknown or of
/// another workspace is refused.
pub(crate) fn bind(st: &mut Store, ws: &str, id: &str, name: &str, created_at: f64) -> Result<(), String> {
    let p = st.reviews.get_mut(id).filter(|p| crate::store::same_path(&p.workspace, ws)).ok_or_else(|| format!("no review packet {id} in this workspace"))?;
    if p.closed {
        return Err(format!("review packet {id} is closed; open a new one with review_open"));
    }
    if p.bound() {
        return Err(format!("review packet {id} is already bound to thread {}; open a new one with review_open", p.bound_name));
    }
    p.bound_name = name.into();
    p.bound_created_at = created_at;
    Ok(())
}

/// The packet bound to the caller's row, if any (open or closed).
fn bound_packet<'s>(st: &'s Store, key: &str) -> Option<&'s Packet> {
    let row = st.get(key)?;
    st.reviews.values().find(|p| p.bound_to(&row.name, row.created_at))
}

impl App {
    /// review_open: a new open, unbound packet; writes its CONTEXT.md. Returns the id.
    pub(crate) fn review_open(&self, key: &str, args: &Value) -> Result<String, String> {
        let ws = self.ws_of(key);
        let mut p = reviews::new_packet(args)?;
        {
            let mut st = self.store.lock().unwrap();
            st.review_seq += 1;
            p.id = format!("rv-{}", st.review_seq);
            p.workspace = ws.clone();
            p.opened_at = now();
            st.reviews.insert(p.id.clone(), p.clone());
            prune(&mut st);
            st.save();
        }
        let rel = format!("{}/CONTEXT.md", p.rel_dir());
        let wrote = reviews::safe_write(Path::new(&ws), &rel, reviews::render(&p).as_bytes());
        let note = match wrote {
            Ok(()) => format!("wrote {rel}"),
            Err(e) => format!("the packet is open in the app, but {e}"),
        };
        Ok(format!("opened review packet {} ({note}). Next: spawn_thread with review=\"{}\"; the verdict shows in [context].", p.id, p.id))
    }

    /// Is session `key` a thread bound to a packet (open or closed)? Fixed for the session, so
    /// its tool list never changes.
    pub(crate) fn is_review_bound(&self, key: &str) -> bool {
        bound_packet(&self.store.lock().unwrap(), key).is_some()
    }

    /// The role a spawn with `review=<id>` gets, or why it can't.
    pub(crate) fn review_role(&self, key: &str, id: &str) -> Result<&'static str, String> {
        let ws = self.ws_of(key);
        let st = self.store.lock().unwrap();
        let p = st.reviews.get(id).filter(|p| crate::store::same_path(&p.workspace, &ws)).ok_or_else(|| format!("no review packet {id} in this workspace"))?;
        Ok(p.role())
    }

    /// review_verdict: the caller must be the thread bound to packet `id`, which must be open.
    /// The store records the verdict and closes the packet first; then verdict.md and the log
    /// line are written as copies.
    pub(crate) fn review_verdict(&self, key: &str, args: &Value) -> Result<String, String> {
        let id = s(args, "id").trim();
        if id.is_empty() {
            return Err("id is required (the packet id, rv-<n>)".into());
        }
        let (verdict, text) = reviews::parse_verdict(s(args, "verdict"))?;
        let p = {
            let mut st = self.store.lock().unwrap();
            let row = st.get(key).map(|r| (r.name.clone(), r.created_at)).ok_or("only a review thread may record a verdict")?;
            let p = st.reviews.get_mut(id).ok_or_else(|| format!("no review packet {id}"))?;
            if !p.bound_to(&row.0, row.1) {
                return Err(format!("review packet {id} isn't bound to this thread"));
            }
            if p.closed {
                return Err(format!("review packet {id} already has a verdict ({}); reviewers are single-turn", p.verdict));
            }
            p.verdict = verdict.into();
            p.verdict_text = text;
            p.closed = true;
            p.closed_at = now();
            let p = p.clone();
            st.save();
            p
        };
        self.touch();
        let ws = Path::new(&p.workspace);
        let mut notes = vec![];
        let rel = format!("{}/verdict.md", p.rel_dir());
        match reviews::safe_write(ws, &rel, reviews::render_verdict(&p, key).as_bytes()) {
            Ok(()) => notes.push(format!("wrote {rel}")),
            Err(e) => notes.push(e),
        }
        if !p.log.is_empty() {
            let date = chrono::Local::now().format("%Y-%m-%d").to_string();
            match reviews::safe_append(ws, &p.log, &reviews::log_line(&p, key, &date)) {
                Ok(()) => notes.push(format!("appended to {}", p.log)),
                Err(e) => {
                    let mut st = self.store.lock().unwrap();
                    if let Some(q) = st.reviews.get_mut(id) {
                        q.log_failed = e.clone();
                    }
                    st.save();
                    notes.push(e)
                }
            }
        }
        Ok(format!("recorded {verdict} for {id}; the packet is closed ({}). End your turn with the same verdict.", notes.join("; ")))
    }

    /// `[context]` lines: this workspace's open packets and the latest verdicts, from the store.
    pub(crate) fn review_context(&self, ws: &str) -> String {
        let st = self.store.lock().unwrap();
        let mut ps: Vec<&Packet> = st.reviews.values().filter(|p| crate::store::same_path(&p.workspace, ws)).collect();
        ps.retain(|p| !p.closed || now() - p.closed_at < 24.0 * 3600.0);
        if ps.is_empty() {
            return String::new();
        }
        ps.sort_by(|a, b| a.opened_at.total_cmp(&b.opened_at));
        let mut out = "\n# Review packets\n".to_string();
        for p in ps.iter().rev().take(10).rev() {
            let who = if p.bound() { format!(", thread {}", p.bound_name) } else { ", not spawned".into() };
            let state = if p.closed {
                let n = p.verdict_text.lines().skip(1).filter(|l| !l.trim().is_empty()).count();
                format!("{} ({n} more lines){}", p.verdict, if p.log.is_empty() {
                    String::new()
                } else if p.log_failed.is_empty() {
                    format!(", logged in {}", p.log)
                } else {
                    format!(", NOT logged in {} ({})", p.log, p.log_failed)
                })
            } else {
                "open, no verdict".into()
            };
            out += &format!("- {} {} {}{who}: {state}\n", p.id, p.kind, if p.range.is_empty() { &p.plan } else { &p.range });
        }
        out
    }

    /// send_to_thread's tip for a reviewer whose packet is closed.
    pub(crate) fn closed_review_tip(&self, name: &str) -> &'static str {
        let st = self.store.lock().unwrap();
        if bound_packet(&st, name).is_some_and(|p| p.closed) {
            "\nTip: this reviewer's packet is closed (reviewers are single-turn): for a follow-up review, open a new packet with review_open and spawn a new reviewer."
        } else {
            ""
        }
    }
}

/// Keep at most `KEEP_CLOSED` closed packets (the oldest go first). Open ones always stay.
fn prune(st: &mut Store) {
    let mut closed: Vec<(f64, String)> = st.reviews.values().filter(|p| p.closed).map(|p| (p.closed_at, p.id.clone())).collect();
    if closed.len() <= reviews::KEEP_CLOSED {
        return;
    }
    closed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let n = closed.len() - reviews::KEEP_CLOSED;
    for (_, id) in closed.into_iter().take(n) {
        st.reviews.remove(&id);
    }
}
