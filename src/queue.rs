//! Approval queue for business workspaces.
//!
//! Agents propose outbound actions (publishing, messaging, spending) with `queue_item`.
//! Only the user approves, by clicking in the desktop window: the click reaches the app
//! through the webview's private IPC channel, never over HTTP, because threads can read
//! the local API token (instance.json, their own MCP config). An approval stores a hash
//! of everything that will be executed (type, line, payload, who executes, and the bytes
//! of every attachment); `list_approved` returns only items whose hash still matches, so
//! nothing can change after approval. The app's store is the source of truth; the files
//! in `<workspace>/queue/<status>/` are read-only copies for reading.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub const STATUSES: [&str; 5] = ["pending", "approved", "rejected", "done", "void"];
pub const RISKS: [&str; 3] = ["low", "medium", "high"];

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct QueueItem {
    pub id: String,
    pub workspace: String,
    /// The item's type (publish_listing, send_message, spend, ...): free text, so new
    /// business lines don't need an app change.
    #[serde(rename = "type")]
    pub kind: String,
    pub line: String,
    pub summary: String,
    /// Exactly what will be executed or sent.
    pub payload: String,
    pub expected_value_usd: f64,
    pub risk: String,
    /// "agent" (an agent executes it after approval) or "user" (the user does it by hand).
    pub who_executes: String,
    pub urgent: bool,
    /// Absolute paths; their contents are part of the approval hash.
    pub attachments: Vec<String>,
    /// PowerShell command that run_approved executes (optional).
    pub command: String,
    /// Names of vault secrets run_approved puts in the command's environment.
    pub secrets: Vec<String>,
    /// When run_approved ran it (each item runs once).
    pub ran_at: f64,
    /// Offers and orders: the order it commits to, and the app's capacity check.
    pub order_id: String,
    pub capacity: Option<crate::capacity::Check>,
    /// Which fields the hash covers: 2 (0.6.1+) also covers type labels shown to the user
    /// (summary, risk, urgent); 3 (0.6.6+) also the tldr; 4 (0.7.3+) hashes attachments by
    /// file name, not PC path. Older items keep their version
    /// so approvals stay valid.
    pub hash_v: u8,
    /// Draft revisions (edit-then-approve from the phone): proposed payloads with their
    /// hash. Drafts never change the item; a signed decision over a draft's hash approves it.
    pub revisions: Vec<Revision>,
    /// One plain line for the user (part of the hash from version 3), the suggested
    /// decision (approve, reject or edit) and why.
    pub tldr: String,
    pub recommend: String,
    pub why: String,
    /// Minutes of the user's time it takes (0 = the default).
    pub minutes: u32,
    /// who_executes user: the step-by-step plan the user follows.
    pub plan: Option<crate::needs::Plan>,
    pub created_by: String,
    pub created_at: f64,
    pub status: String,
    /// Hash of what was approved; empty unless approved.
    pub approved_hash: String,
    pub decided_at: f64,
    /// The user's reason (rejections) or note.
    pub note: String,
    /// The user edited the payload before approving.
    pub edited: bool,
    pub result: String,
    pub done_at: f64,
    /// File name of the read-only copy in queue/<status>/.
    pub file: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Revision {
    pub id: String,
    pub payload: String,
    pub payload_hash: String,
    pub created_at: f64,
    /// "" (the legacy phone route), "window", or "client:<id>" (a v1 client's intent).
    #[serde(skip_serializing_if = "String::is_empty")]
    pub created_by: String,
}

/// The hash the item would have with `payload` instead of its own.
pub fn revision_hash(item: &QueueItem, payload: &str) -> String {
    let mut r = item.clone();
    r.payload = payload.to_string();
    content_hash(&r)
}

/// Hash of everything an approval covers. Attachments are hashed by content, so a file
/// swapped after approval no longer matches.
pub fn content_hash(item: &QueueItem) -> String {
    let mut h = Sha256::new();
    for part in [&item.kind, &item.line, &item.payload, &item.who_executes] {
        h.update((part.len() as u64).to_le_bytes());
        h.update(part.as_bytes());
    }
    // Version 2: what the user is shown about the item is approved too, so a misleading
    // summary or a quietly lowered risk can't be swapped in after the fact.
    if item.hash_v >= 2 {
        h.update(b"v2");
        h.update((item.summary.len() as u64).to_le_bytes());
        h.update(item.summary.as_bytes());
        h.update((item.risk.len() as u64).to_le_bytes());
        h.update(item.risk.as_bytes());
        h.update([item.urgent as u8]);
    }
    // Version 3: the one-line TL;DR the user decides from is approved too.
    if item.hash_v >= 3 {
        h.update(b"v3");
        h.update((item.tldr.len() as u64).to_le_bytes());
        h.update(item.tldr.as_bytes());
    }
    // Version 4 (0.7.3): attachments are hashed by file name, not by where they sit on the
    // PC, so v1 serves no PC path and the phone still recomputes the hash.
    if item.hash_v >= 4 {
        h.update(b"v4");
    }
    // Only when set, so items approved before these fields existed keep their hash.
    if !item.command.is_empty() || !item.secrets.is_empty() {
        h.update(b"command");
        h.update((item.command.len() as u64).to_le_bytes());
        h.update(item.command.as_bytes());
        h.update(item.secrets.join(",").as_bytes());
    }
    for a in &item.attachments {
        let named = if item.hash_v >= 4 { attachment_name(a) } else { a.clone() };
        h.update((named.len() as u64).to_le_bytes());
        h.update(named.as_bytes());
        match std::fs::read(a) {
            Ok(bytes) => h.update(Sha256::digest(&bytes)),
            Err(_) => h.update(b"<missing>"),
        }
    }
    format!("{:x}", h.finalize())
}

/// An attachment's file name, as v1 serves it and hash_v 4 hashes it.
pub fn attachment_name(path: &str) -> String {
    Path::new(path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

/// Approved items that still match what the user approved.
pub fn still_approved<'a>(items: impl Iterator<Item = &'a QueueItem>) -> (Vec<&'a QueueItem>, Vec<&'a QueueItem>) {
    let mut ok = vec![];
    let mut changed = vec![];
    for i in items.filter(|i| i.status == "approved") {
        if !i.approved_hash.is_empty() && content_hash(i) == i.approved_hash {
            ok.push(i);
        } else {
            changed.push(i);
        }
    }
    (ok, changed)
}

/// What the user decided in the Queue tab.
pub enum Decision {
    /// Approve, with the hash the user was shown (the window's card, or what the phone
    /// signed). The approval records exactly that hash, so content swapped in after the user
    /// looked (an attachment file, say) makes it void instead of approved.
    Approve(Option<String>),
    /// Edit the payload, then approve it as edited.
    /// With the hash of the edited item the user saw, if known (a phone's signed revision).
    EditApprove(String, Option<String>),
    Reject(String),
}

/// Apply the user's decision to a pending item. Only reachable from the desktop window.
pub fn decide(item: &mut QueueItem, d: Decision, note: &str, now: f64) -> Result<(), String> {
    if item.status != "pending" {
        return Err(format!("item {} is already {}", item.id, item.status));
    }
    let seen;
    match d {
        Decision::Approve(expected) => {
            if let Some(h) = &expected {
                if content_hash(item) != *h {
                    return Err(format!("{} changed since you saw it; look at it again", item.id));
                }
            }
            seen = expected;
        }
        Decision::EditApprove(payload, expected) => {
            if payload.trim().is_empty() {
                return Err("the edited payload is empty".into());
            }
            let mut edited = item.clone();
            edited.payload = payload;
            if let Some(h) = &expected {
                if content_hash(&edited) != *h {
                    return Err(format!("{} changed since the revision was made; look at it again", item.id));
                }
            }
            item.edited = item.payload != edited.payload;
            item.payload = edited.payload;
            seen = expected;
        }
        Decision::Reject(reason) => {
            if reason.trim().is_empty() {
                return Err("a rejection needs a one-line reason".into());
            }
            item.status = "rejected".into();
            item.note = reason.trim().to_string();
            item.decided_at = now;
            return Ok(());
        }
    }
    item.approved_hash = seen.unwrap_or_else(|| content_hash(item));
    item.status = "approved".into();
    item.note = note.trim().to_string();
    item.decided_at = now;
    Ok(())
}

/// Mark an approved item done. It must still match its approval.
pub fn complete(item: &mut QueueItem, result: &str, now: f64) -> Result<(), String> {
    if item.status != "approved" {
        return Err(format!("item {} is {}, not approved", item.id, item.status));
    }
    if content_hash(item) != item.approved_hash {
        return Err(format!("item {} changed since it was approved; it can't be executed", item.id));
    }
    item.status = "done".into();
    item.result = result.trim().to_string();
    item.done_at = now;
    Ok(())
}

/// Items the user carries out by hand (in another app, with no API): the card gets copy
/// buttons, a file drop and a Done button.
pub fn is_manual(item: &QueueItem) -> bool {
    item.who_executes == "user" || item.kind == "manual_image"
}

/// The user did a manual item by hand: it's done, with the files they dropped in.
pub fn done_by_user(item: &mut QueueItem, files: &[String], now: f64) -> Result<(), String> {
    if !is_manual(item) {
        return Err(format!("{} isn't a manual task", item.id));
    }
    if item.status != "pending" && item.status != "approved" {
        return Err(format!("{} is already {}", item.id, item.status));
    }
    item.status = "done".into();
    item.result = if files.is_empty() { "Done by the user.".into() } else { format!("Done by the user. Files: {}", files.join(", ")) };
    item.decided_at = if item.decided_at > 0.0 { item.decided_at } else { now };
    item.done_at = now;
    Ok(())
}

/// Where a manual item's dropped files go: <workspace>/inbox/images/<item-id>/.
pub fn drop_dir(item: &QueueItem) -> PathBuf {
    Path::new(&item.workspace).join("inbox").join("images").join(&item.id)
}

/// A safe file name for a dropped file (no folders, no odd characters).
pub fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("file");
    let cleaned: String = base.chars().map(|c| if c.is_ascii_alphanumeric() || "._- ".contains(c) { c } else { '_' }).collect();
    let cleaned = cleaned.trim().trim_start_matches('.').to_string();
    if cleaned.is_empty() { "file".into() } else { cleaned }
}

/// A file-name slug: lowercase ASCII words joined by "-", at most 40 bytes. Redacted
/// first, so a file name never holds part of a secret.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in crate::vault::redact(s).chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The read-only copy of an item, in the format of the workspace's queue/README.md.
pub fn render(item: &QueueItem) -> String {
    let mut s = format!(
        "---\nid: {}\ntype: {}\nline: {}\nstatus: {}\nurgent: {}\nexpected_value_usd: {:.2}\nrisk: {}\nwho_executes: {}\ncreated_by: {}\n---\n\
<!-- Written by the Orchestrator app. Editing or moving this file changes nothing: decisions are made in the app's Queue tab. -->\n\n\
## What\n{}\n\n## Payload\n{}\n",
        item.id, item.kind, item.line, item.status, item.urgent, item.expected_value_usd, item.risk, item.who_executes,
        item.created_by, item.summary, item.payload
    );
    if !item.command.is_empty() {
        s += &format!("\n## Command (run_approved)\n```powershell\n{}\n```\nSecrets: {}\n", item.command, if item.secrets.is_empty() { "none".to_string() } else { item.secrets.join(", ") });
    }
    if !item.attachments.is_empty() {
        s += "\n## Attachments\n";
        for a in &item.attachments {
            s += &format!("- {a}\n");
        }
    }
    if item.status != "pending" {
        s += &format!("\n## Decision\n{}{}\n", item.status, if item.edited { " (payload edited by the user before approval)" } else { "" });
        if !item.note.is_empty() {
            s += &format!("\nUser note: {}\n", item.note);
        }
    }
    if item.status == "done" {
        s += &format!("\n## Result\n{}\n", item.result);
    }
    s
}

/// Write the item's read-only copy into queue/<status>/ and remove copies elsewhere.
pub fn mirror(item: &QueueItem) {
    let root = Path::new(&item.workspace).join("queue");
    for st in STATUSES {
        let p = root.join(st).join(&item.file);
        if st != item.status && p.exists() {
            set_readonly(&p, false);
            let _ = std::fs::remove_file(&p);
        }
    }
    let dir = root.join(&item.status);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let p: PathBuf = dir.join(&item.file);
    if p.exists() {
        set_readonly(&p, false);
    }
    let _ = crate::durable::write_atomic(&p, render(item).as_bytes());
    set_readonly(&p, true);
}

pub(crate) fn set_readonly(p: &Path, ro: bool) {
    if let Ok(m) = std::fs::metadata(p) {
        let mut perm = m.permissions();
        perm.set_readonly(ro);
        let _ = std::fs::set_permissions(p, perm);
    }
}

/// What `list_approved` may return: nothing at all while outbound is paused.
pub fn listable<'a>(items: impl Iterator<Item = &'a QueueItem>, outbound_paused: bool) -> Vec<&'a QueueItem> {
    if outbound_paused {
        return vec![];
    }
    still_approved(items).0
}

/// The chain hash that ends an audit line: it covers the previous line's hash, so an
/// edited or deleted line breaks the chain.
fn chain_hash(prev: &str, body: &str) -> String {
    let h = Sha256::digest(format!("{prev}\n{body}").as_bytes());
    format!("{:x}", h)[..16].to_string()
}

/// The chain hash at the end of the file's last line ("" for an empty or missing log).
pub fn audit_file_tip(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().rev().find(|l| !l.trim().is_empty()).and_then(|l| l.rsplit_once("  #")).map(|(_, h)| h.trim().to_string()).unwrap_or_default()
}

/// Lines whose chain hash doesn't match: an edited, inserted or deleted line shows up here.
pub fn audit_broken_lines(path: &Path) -> Vec<usize> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut prev = String::new();
    let mut bad = vec![];
    for (n, l) in text.lines().enumerate().filter(|(_, l)| !l.trim().is_empty()) {
        match l.rsplit_once("  #") {
            Some((body, h)) if chain_hash(&prev, body) == h.trim() => prev = h.trim().to_string(),
            Some((_, h)) => {
                bad.push(n + 1);
                prev = h.trim().to_string();
            }
            None => bad.push(n + 1),
        }
    }
    bad
}

/// Append a line to the workspace's audit log (queue/audit.log), chained to the previous
/// one. `tip` is the chain hash the app last wrote; if the file ends differently, it was
/// changed outside the app, and that is logged first. Returns the new tip. The file is
/// kept read-only between writes; the app never rewrites it.
pub fn audit_append(workspace: &str, tip: &str, line: &str) -> String {
    use std::io::Write;
    let dir = Path::new(workspace).join("queue");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("audit.log");
    let found = audit_file_tip(&path);
    let mut lines = vec![];
    // Broken links after the last TAMPER line are new (earlier ones were already reported).
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let last_report = text.lines().enumerate().filter(|(_, l)| l.contains("  TAMPER: ") || l.contains("  LEGACY: ")).map(|(n, _)| n + 1).last().unwrap_or(0);
    let new_breaks: Vec<usize> = audit_broken_lines(&path).into_iter().filter(|&n| n > last_report).collect();
    let chained_before = text.lines().any(|l| l.rsplit_once("  #").is_some_and(|(_, h)| h.len() == 16));
    if tip.is_empty() && !chained_before && !text.trim().is_empty() {
        // A log from before 0.5.1, which didn't chain its lines: start the chain here.
        lines.push(format!("LEGACY: the {} line(s) above were written before this log was hash-chained", text.lines().filter(|l| !l.trim().is_empty()).count()));
    } else if found != tip || !new_breaks.is_empty() {
        lines.push(format!(
            "TAMPER: audit.log was changed outside the app (the app last wrote #{}, the file ends with #{}{})",
            if tip.is_empty() { "-" } else { tip },
            if found.is_empty() { "-" } else { &found },
            if new_breaks.is_empty() { String::new() } else { format!("; altered lines: {:?}", new_breaks) }
        ));
    }
    lines.push(line.replace(['\n', '\r'], " "));
    let stamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    set_readonly(&path, false);
    let mut prev = if chained_before { found } else { String::new() };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        for l in lines {
            let body = format!("{stamp}  {l}");
            let h = chain_hash(&prev, &body);
            let _ = writeln!(f, "{body}  #{h}");
            prev = h;
        }
    }
    set_readonly(&path, true);
    prev
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The payload_hash test vectors published in orchestrator-api.md ("Test vectors"). If
    /// this fails, the hash changed: old approvals and the phone's recompute break with it.
    #[test]
    fn payload_hash_test_vectors() {
        let dir = Path::new("target/hash-vectors");
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("design.png"), b"design bytes").unwrap();
        std::fs::write(dir.join("proof.pdf"), b"").unwrap();
        let base = |kind: &str, payload: &str, v: u8| QueueItem {
            kind: kind.into(), line: "A".into(), payload: payload.into(), who_executes: "agent".into(),
            summary: "Gradient mug listing".into(), risk: "low".into(), hash_v: v, ..Default::default()
        };
        let mut v = vec![];
        // 1. hash_v 1, an empty payload.
        v.push(base("publish_listing", "", 1));
        // 2. hash_v 1, with a command and secrets.
        let mut i = base("post_pin", "board: mugs", 1);
        i.command = "python tools/pin.py post".into();
        i.secrets = vec!["PIN_TOKEN".into(), "PIN_BOARD".into()];
        v.push(i);
        // 3. hash_v 2, unicode everywhere, urgent.
        let mut i = base("send_message", "Hallo Jürgen 👋 — 谢谢! «ok»", 2);
        i.summary = "Antwort an Käufer ☕".into();
        i.risk = "medium".into();
        i.urgent = true;
        i.line = "B-ü".into();
        v.push(i);
        // 4. hash_v 3, a tldr and one attachment.
        let mut i = base("publish_listing", "title: Gradient mug\nprice: 14.00", 3);
        i.tldr = "Publish the mug at $14".into();
        i.attachments = vec!["target/hash-vectors/design.png".into()];
        v.push(i);
        // 5. hash_v 3, user-executed, two attachments: an empty file and a missing one.
        let mut i = base("manual_image", "{\"board\":\"mugs\"}", 3);
        i.who_executes = "user".into();
        i.tldr = "Upload 2 pins by hand".into();
        i.attachments = vec!["target/hash-vectors/proof.pdf".into(), "target/hash-vectors/missing.png".into()];
        v.push(i);
        // 6. hash_v 3, everything optional empty.
        let mut i = base("spend", "", 3);
        i.summary = String::new();
        i.line = String::new();
        v.push(i);
        let got: Vec<String> = v.iter().map(content_hash).collect();
        let want = [
            "47fcef19bd464a4f32cd6a64bb64ffa178f9b9408a7225a124d5bd4564874d0c",
            "fb074149a2a9f0467b2e7120a3e0c5c8cef003af9d43aa3fad643bb4300e6219",
            "bdb769b7214d74a4da5a251ab71b829351c3c2b1fabd7cfb19924c0fb9a7c5e6",
            "90b4bdaa677ea619b02be1a2a83cae92bab2f13b5ac510f4c06315d0ff216fb6",
            "8a2ec9c87c596ffb439e962d08bfb6f3af75663e10a184fede494bc6b13267b8",
            "a9891a430b0eb372211171f31513f820e4ff7b0dded4db34b013628daeadae4a",
        ];
        for (n, g) in got.iter().enumerate() {
            println!("vector {}: {g}", n + 1);
        }
        assert_eq!(got, want);
    }

    /// 0.7.3 (api-design §8 "No PC paths in queue items"): hash_v 4 covers each
    /// attachment's file name and bytes, never where it sits on the PC; hash_v 3 items keep
    /// their path-covering hash.
    #[test]
    fn hash_v4_covers_attachment_names_and_bytes_not_pc_paths() {
        let root = std::env::temp_dir().join(format!("orch-hashv4-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        for d in [&a, &b] {
            std::fs::write(d.join("x.png"), b"same bytes").unwrap();
        }
        std::fs::write(b.join("y.png"), b"same bytes").unwrap();
        let mk = |p: &Path, v: u8| QueueItem { kind: "post_pin".into(), payload: "p".into(), hash_v: v, attachments: vec![p.to_string_lossy().into()], ..Default::default() };
        let h = |p: &Path, v: u8| content_hash(&mk(p, v));
        assert_eq!(h(&a.join("x.png"), 4), h(&b.join("x.png"), 4), "v4 doesn't hash the PC path");
        assert_ne!(h(&a.join("x.png"), 3), h(&b.join("x.png"), 3), "v3 still does: old items keep their hash");
        assert_ne!(h(&a.join("x.png"), 4), h(&b.join("y.png"), 4), "v4 covers the name");
        let before = h(&b.join("x.png"), 4);
        std::fs::write(b.join("x.png"), b"other bytes").unwrap();
        assert_ne!(before, h(&b.join("x.png"), 4), "v4 covers the bytes");
        assert_ne!(h(&a.join("missing.png"), 4), h(&a.join("x.png"), 4), "a missing file differs");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// An old-version hash never verifies as the new one, with or without attachments.
    #[test]
    fn a_v3_hash_never_verifies_as_v4() {
        let p = std::env::temp_dir().join(format!("orch-hashv34-{}.png", std::process::id()));
        std::fs::write(&p, b"bytes").unwrap();
        for attachments in [vec![], vec![p.to_string_lossy().to_string()]] {
            let v3 = QueueItem { kind: "spend".into(), summary: "s".into(), tldr: "t".into(), hash_v: 3, attachments, ..Default::default() };
            let v4 = QueueItem { hash_v: 4, ..v3.clone() };
            assert_ne!(content_hash(&v3), content_hash(&v4), "{:?}", v3.attachments);
        }
        let _ = std::fs::remove_file(&p);
    }

    fn item(dir: &Path) -> QueueItem {
        let att = dir.join("design.png");
        std::fs::write(&att, b"original image bytes").unwrap();
        QueueItem {
            id: "q1".into(),
            workspace: dir.to_string_lossy().into(),
            kind: "publish_listing".into(),
            line: "B".into(),
            summary: "List the cat mug".into(),
            payload: "title: Cat mug\nprice: 14.00".into(),
            risk: "low".into(),
            who_executes: "agent".into(),
            attachments: vec![att.to_string_lossy().into()],
            status: "pending".into(),
            file: "q1.md".into(),
            ..Default::default()
        }
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("orch-queue-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn approved_item_is_listed() {
        let d = tmp("listed");
        let mut i = item(&d);
        decide(&mut i, Decision::Approve(None), "", 1.0).unwrap();
        let items = vec![i];
        let (ok, changed) = still_approved(items.iter());
        assert_eq!(ok.len(), 1);
        assert!(changed.is_empty());
    }

    #[test]
    fn payload_changed_after_approval_is_not_listed() {
        let d = tmp("payload");
        let mut i = item(&d);
        decide(&mut i, Decision::Approve(None), "", 1.0).unwrap();
        i.payload = "title: Cat mug\nprice: 1.00".into();
        let items = vec![i.clone()];
        let (ok, changed) = still_approved(items.iter());
        assert!(ok.is_empty(), "a changed payload must not be returned");
        assert_eq!(changed.len(), 1);
        assert!(complete(&mut i, "done", 2.0).is_err(), "a changed item can't be completed");
    }

    #[test]
    fn attachment_swapped_after_approval_is_not_listed() {
        let d = tmp("attachment");
        let mut i = item(&d);
        decide(&mut i, Decision::Approve(None), "", 1.0).unwrap();
        std::fs::write(&i.attachments[0], b"a different image").unwrap();
        let items = vec![i];
        assert!(still_approved(items.iter()).0.is_empty());
    }

    #[test]
    fn pending_and_rejected_items_are_never_listed() {
        let d = tmp("pending");
        let pending = item(&d);
        let mut rejected = item(&d);
        decide(&mut rejected, Decision::Reject("off-brand".into()), "", 1.0).unwrap();
        // Even a forged hash on a pending item doesn't make it approved.
        let mut forged = item(&d);
        forged.approved_hash = content_hash(&forged);
        let items = vec![pending, rejected, forged];
        assert!(still_approved(items.iter()).0.is_empty());
    }

    #[test]
    fn rejection_needs_a_reason() {
        let d = tmp("reason");
        let mut i = item(&d);
        assert!(decide(&mut i, Decision::Reject("  ".into()), "", 1.0).is_err());
        assert_eq!(i.status, "pending");
    }

    #[test]
    fn edit_then_approve_covers_the_edited_payload() {
        let d = tmp("edit");
        let mut i = item(&d);
        decide(&mut i, Decision::EditApprove("title: Cat mug\nprice: 16.00".into(), None), "", 1.0).unwrap();
        assert!(i.edited);
        let items = vec![i.clone()];
        assert_eq!(still_approved(items.iter()).0.len(), 1);
        complete(&mut i, "listed as #123", 2.0).unwrap();
        assert_eq!(i.status, "done");
    }

    #[test]
    fn decided_items_cant_be_decided_again() {
        let d = tmp("twice");
        let mut i = item(&d);
        decide(&mut i, Decision::Reject("no".into()), "", 1.0).unwrap();
        assert!(decide(&mut i, Decision::Approve(None), "", 2.0).is_err());
    }

    #[test]
    fn kill_switch_blocks_list_approved() {
        let d = tmp("killswitch");
        let mut i = item(&d);
        decide(&mut i, Decision::Approve(None), "", 1.0).unwrap();
        let items = vec![i];
        assert_eq!(listable(items.iter(), false).len(), 1);
        assert!(listable(items.iter(), true).is_empty(), "nothing may be listed while outbound is paused");
    }

    #[test]
    fn audit_log_is_chained_and_detects_edits() {
        let d = tmp("audit");
        let ws = d.to_string_lossy().to_string();
        let path = d.join("queue/audit.log");
        let mut tip = audit_append(&ws, "", "QUEUED q1");
        tip = audit_append(&ws, &tip, "APPROVED q1 by=user");
        assert!(audit_broken_lines(&path).is_empty());
        assert!(std::fs::metadata(&path).unwrap().permissions().readonly(), "kept read-only between writes");
        // Someone rewrites history outside the app.
        set_readonly(&path, false);
        let text = std::fs::read_to_string(&path).unwrap().replace("APPROVED q1 by=user", "REJECTED q1 by=user");
        std::fs::write(&path, text).unwrap();
        assert_eq!(audit_broken_lines(&path), vec![2]);
        // The next append notices the file no longer ends where the app left it.
        let _ = audit_append(&ws, &tip, "EXECUTED q2");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("TAMPER: audit.log was changed outside the app"));
    }

    #[test]
    fn unchained_log_from_before_is_marked_legacy_not_tampered() {
        let d = tmp("legacy");
        let ws = d.to_string_lossy().to_string();
        std::fs::create_dir_all(d.join("queue")).unwrap();
        std::fs::write(d.join("queue/audit.log"), "2026-11-28 10:50:45  QUEUED q1\n2026-11-28 10:53:22  APPROVED q1 by=user\n").unwrap();
        let tip = audit_append(&ws, "", "QUEUED q2");
        let text = std::fs::read_to_string(d.join("queue/audit.log")).unwrap();
        assert!(text.contains("LEGACY: the 2 line(s) above"));
        assert!(!text.contains("TAMPER"));
        // From here on the chain holds.
        let _ = audit_append(&ws, &tip, "APPROVED q2 by=user");
        assert!(!std::fs::read_to_string(d.join("queue/audit.log")).unwrap().contains("TAMPER"));
    }

    #[test]
    fn manual_tasks_are_done_by_the_user_with_their_files() {
        let d = tmp("manual");
        let mut i = item(&d);
        assert!(done_by_user(&mut i, &[], 1.0).is_err(), "only manual tasks");
        i.kind = "manual_image".into();
        i.who_executes = "user".into();
        done_by_user(&mut i, &["a.png".into(), "b.png".into()], 2.0).unwrap();
        assert_eq!(i.status, "done");
        assert!(i.result.contains("a.png, b.png"));
        assert!(done_by_user(&mut i, &[], 3.0).is_err(), "only once");
        assert!(drop_dir(&i).ends_with("inbox/images/q1") || drop_dir(&i).ends_with("inbox\\images\\q1"));
        assert_eq!(safe_file_name("..\\..\\evil/../x.png"), "x.png");
        assert_eq!(safe_file_name("my design (v2).png"), "my design _v2_.png");
        assert_eq!(safe_file_name("..."), "file");
    }

    #[test]
    fn approval_records_the_hash_the_user_saw() {
        let d = tmp("seen");
        let mut i = item(&d);
        let shown = content_hash(&i);
        // The attachment is swapped after the user looked but before they clicked.
        std::fs::write(&i.attachments[0], b"swapped").unwrap();
        assert!(decide(&mut i.clone(), Decision::Approve(Some(shown.clone())), "", 1.0).is_err(), "refused: it changed");
        // Swapped back in time for the check, then again right after: the approval holds
        // what the user saw, so the swap voids it.
        std::fs::write(&i.attachments[0], b"original image bytes").unwrap();
        decide(&mut i, Decision::Approve(Some(shown.clone())), "", 1.0).unwrap();
        assert_eq!(i.approved_hash, shown);
        std::fs::write(&i.attachments[0], b"swapped").unwrap();
        let items = vec![i];
        assert!(still_approved(items.iter()).0.is_empty());
    }

    #[test]
    fn hash_v2_covers_what_the_user_is_shown() {
        let d = tmp("hashv2");
        let mut i = item(&d);
        i.hash_v = 2;
        let base = content_hash(&i);
        for change in [
            |x: &mut QueueItem| x.summary = "List the dog mug".into(),
            |x: &mut QueueItem| x.risk = "high".into(),
            |x: &mut QueueItem| x.urgent = true,
            |x: &mut QueueItem| x.kind = "spend".into(),
        ] {
            let mut j = i.clone();
            change(&mut j);
            assert_ne!(content_hash(&j), base);
        }
        // Version 1 items (approved before 0.6.1) keep their old hash.
        let mut old = i.clone();
        old.hash_v = 0;
        let v1 = content_hash(&old);
        old.summary = "changed".into();
        assert_eq!(content_hash(&old), v1);
    }

    #[test]
    fn hash_v3_covers_the_tldr_and_older_versions_stay_valid() {
        let d = tmp("hashv3");
        let mut i = item(&d);
        i.hash_v = 3;
        i.tldr = "List the cat mug at $14".into();
        let base = content_hash(&i);
        let mut j = i.clone();
        j.tldr = "List the cat mug at $4".into();
        assert_ne!(content_hash(&j), base, "a changed TL;DR changes the hash");
        // A v2 item ignores the tldr, so approvals made under v2 keep matching.
        let mut v2 = i.clone();
        v2.hash_v = 2;
        let h2 = content_hash(&v2);
        v2.tldr = "anything".into();
        assert_eq!(content_hash(&v2), h2);
        // v3 = v2 bytes + "v3" + len-prefixed tldr (the phone recipe).
        let mut manual = Sha256::new();
        for part in [&i.kind, &i.line, &i.payload, &i.who_executes] {
            manual.update((part.len() as u64).to_le_bytes());
            manual.update(part.as_bytes());
        }
        manual.update(b"v2");
        for part in [&i.summary, &i.risk] {
            manual.update((part.len() as u64).to_le_bytes());
            manual.update(part.as_bytes());
        }
        manual.update([i.urgent as u8]);
        manual.update(b"v3");
        manual.update((i.tldr.len() as u64).to_le_bytes());
        manual.update(i.tldr.as_bytes());
        for a in &i.attachments {
            manual.update((a.len() as u64).to_le_bytes());
            manual.update(a.as_bytes());
            manual.update(Sha256::digest(std::fs::read(a).unwrap()));
        }
        assert_eq!(format!("{:x}", manual.finalize()), base);
    }

    #[test]
    fn mirror_moves_the_read_only_copy() {
        let d = tmp("mirror");
        let mut i = item(&d);
        mirror(&i);
        assert!(d.join("queue/pending/q1.md").exists());
        decide(&mut i, Decision::Approve(None), "", 1.0).unwrap();
        mirror(&i);
        assert!(!d.join("queue/pending/q1.md").exists());
        let p = d.join("queue/approved/q1.md");
        assert!(std::fs::metadata(&p).unwrap().permissions().readonly());
        assert!(std::fs::read_to_string(&p).unwrap().contains("Editing or moving this file changes nothing"));
    }
}
