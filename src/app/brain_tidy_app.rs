//! Brain tidy, wired into the app. A weekly tick (or a "due" flag from the over-budget check)
//! sends the orchestrator a deterministic report; the orchestrator answers with
//! `brain_tidy_propose`, which stores a Needs-you card (kind `brain_tidy`) and changes
//! nothing. Only the window's approve (`brain_tidy_apply`, IPC with the window seal, never
//! HTTP, MCP, `need_user` or the phone) applies the ticked items, each through the Brain's own
//! guarded writes. Items the user leaves unticked, or a dismissed card, are remembered by hash
//! and not proposed again.

use super::brain_agent::{check_args, text};
use super::brain_convert::{is_converted, row, snapshot_scope, Shape, CONVERTIBLE};
use super::{orch_key, App, ORCHESTRATOR};
use crate::brain::{self, Brain, Kind, Note, Scope};
use crate::brain_tidy::{self as tidy, Item};
use crate::needs::Need;
use crate::store::{conv_key, gist_key, now, same_path, ApprovedGist};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

/// The Needs-you kind of the Claude Code memory card (D10).
pub const MEMORY_KIND: &str = "claude_memory";
/// The tag every note imported from Claude Code memory carries.
pub const IMPORTED_TAG: &str = "imported-memory";
/// Memory files bigger than this aren't imported (listed as skipped).
const MEMORY_FILE_MAX: u64 = 64 * 1024;
/// Workspaces whose memory card was raised since the app started ("Not now" brings it back
/// on the next start, not on the next tick).
static MEMORY_CARD_SHOWN: std::sync::Mutex<std::collections::BTreeSet<String>> = std::sync::Mutex::new(std::collections::BTreeSet::new());

/// A tidy card's Brain key: `central`, or `ws:<path>` (also a compress run's key).
pub fn tidy_key(ws: &str, scope: &str) -> String {
    if scope == "central" { "central".to_string() } else { format!("ws:{ws}") }
}

const WEEK_S: f64 = 7.0 * 86400.0;
/// Remembered rejections (oldest dropped).
const REJECTED_MAX: usize = 2000;
pub const KIND: &str = "brain_tidy";

/// Is a tidy card for Brain `key` (`tidy_key`) waiting for the user? One card at a time per Brain:
/// reports, proposals, pin cards and Compress lessons runs all wait for it.
pub(super) fn tidy_card_open(needs: &[Need], key: &str) -> bool {
    needs.iter().any(|n| n.kind == KIND && n.status == "open" && n.brain_tidy["key"] == json!(key))
}

fn scope_of(ws: &str, scope: &str, data: &std::path::Path) -> Result<Scope, String> {
    match scope {
        "ws" => Ok(Scope::Workspace(PathBuf::from(ws))),
        "central" => Ok(Scope::Central(data.to_path_buf())),
        other => Err(format!("scope must be ws or central, not {other:?}")),
    }
}

impl App {
    /// Called every 30 s. Cheap unless a scope is due (a week since its last report, or flagged).
    pub fn brain_tidy_tick(self: &Arc<Self>) {
        let t = now();
        let wss = self.store.lock().unwrap().open_workspaces.clone();
        let mut scopes: Vec<(String, Option<String>)> = vec![("central".into(), None)];
        scopes.extend(wss.into_iter().filter(|w| !self.is_command_ws(w)).map(|w| (tidy_key(&w, "ws"), Some(w))));
        for (_, ws) in &scopes {
            self.brain_pin_card(ws.as_deref());
            if let Some(w) = ws {
                self.memory_card_raise(w);
            }
        }
        for (key, ws) in scopes {
            let due = {
                let mut st = self.store.lock().unwrap();
                match st.brain_tidy_last.get(&key) {
                    // First sight of a scope: the weekly cycle starts now (no report on install).
                    None => {
                        st.brain_tidy_last.insert(key.clone(), t);
                        st.save();
                        st.brain_tidy_due.contains(&key)
                    }
                    Some(last) => st.brain_tidy_due.contains(&key) || t - last >= WEEK_S,
                }
            };
            if due {
                self.brain_tidy_report(&key, ws.as_deref());
            }
        }
    }

    fn brain_tidy_report(self: &Arc<Self>, key: &str, ws: Option<&str>) {
        let done = |app: &App| {
            let mut st = app.store.lock().unwrap();
            st.brain_tidy_last.insert(key.to_string(), now());
            st.brain_tidy_due.remove(key);
            st.save();
        };
        let scope_arg = if ws.is_some() { "ws" } else { "central" };
        // One card at a time per scope: the user decides it before the next report.
        if tidy_card_open(&self.store.lock().unwrap().needs, &key) {
            return;
        }
        let sc = match ws {
            Some(w) => Scope::Workspace(PathBuf::from(w)),
            None => Scope::Central(self.paths.data_dir.clone()),
        };
        let Ok(Some(b)) = Brain::open_read(&sc) else { return done(self) };
        let notes = b.list();
        let other = match ws {
            Some(_) => Brain::open_read(&Scope::Central(self.paths.data_dir.clone())).ok().flatten().map(|c| c.list()).unwrap_or_default(),
            None => vec![],
        };
        let found = tidy::scan(&tidy::Input {
            notes: &notes,
            other: &other,
            today: &brain::today(),
            budget_tokens: if ws.is_some() { brain::CORE_TOKENS_WS } else { brain::CORE_TOKENS_CENTRAL },
            central: ws.is_none(),
        });
        done(self);
        if found.is_empty() {
            return;
        }
        let label = match ws {
            Some(w) => format!("this workspace's Brain ({w})"),
            None => "the central Brain".to_string(),
        };
        let text = tidy::report(&label, scope_arg, &found);
        let to = match ws {
            Some(w) => orch_key(w),
            None => self.command_key(),
        };
        self.post_news(&to, "@app", &text);
    }

    /// MCP `brain_tidy_propose` (orchestrators and the Command chat only): store the card.
    /// Changes nothing in any Brain.
    pub fn brain_tidy_propose(&self, key: &str, args: &Value) -> Result<String, String> {
        check_args(args, &["scope", "items"])?;
        let command = self.is_command(key);
        if !command && !key.starts_with(ORCHESTRATOR) {
            return Err("only an orchestrator can propose a Brain tidy".into());
        }
        let ws = self.ws_of_known(key).ok_or("this session has no workspace, so no Brain")?;
        let scope = text(args, "scope").unwrap_or(if command { "central" } else { "ws" });
        if command && scope != "central" {
            return Err("the Command chat tidies the central Brain only (scope \"central\")".into());
        }
        let sc = scope_of(&ws, scope, &self.paths.data_dir)?;
        let all = Brain::open_read(&sc)?.ok_or("that Brain doesn't exist yet")?.list();
        let items = tidy::parse_items(args.get("items").unwrap_or(&Value::Null), &tidy::OPS)?;
        tidy::check_disjoint(&items)?;
        for (n, it) in items.iter().enumerate() {
            it.check_against(&all).map_err(|e| format!("item {}: {e}", n + 1))?;
        }
        let scope_key = tidy_key(&ws, scope);
        let (kept, skipped): (Vec<Item>, Vec<Item>) = {
            let st = self.store.lock().unwrap();
            items.into_iter().partition(|i| !st.brain_tidy_rejected.contains(&i.hash()))
        };
        if kept.is_empty() {
            return Err("the user already declined every one of these items; don't propose them again".into());
        }
        if tidy_card_open(&self.store.lock().unwrap().needs, &scope_key) {
            return Err("a Brain tidy proposal for this Brain is already waiting for the user".into());
        }
        let reasons: String = kept.iter().map(|i| format!("- {} {}\n", i.op, i.notes.join(", "))).collect();
        let id = self.need_add(Need {
            workspace: ws.clone(),
            kind: KIND.into(),
            title: format!("Brain tidy: {} change(s) to review", kept.len()),
            tldr: format!("{} change(s) to the {} Brain; nothing changes until you tick and apply them", kept.len(), if scope == "central" { "central" } else { "workspace" }),
            details: reasons,
            priority: "week".into(),
            source: key.into(),
            brain_tidy: json!({"key": scope_key, "scope": scope, "ws": ws, "items": tidy::items_json(&kept, &all)}),
            ..Default::default()
        });
        Ok(format!("proposal {id} is waiting for the user ({} item(s){}). Nothing changes until they approve.", kept.len(),
            if skipped.is_empty() { String::new() } else { format!(", {} left out: already declined", skipped.len()) }))
    }

    /// Window: apply the ticked items of a tidy card (IPC `brain_tidy_apply` only). The rest of
    /// the card's items are remembered as declined. Closes the card.
    pub fn brain_tidy_apply(self: &Arc<Self>, _w: &crate::WindowSeal, need_id: &str, ticked: &[String]) -> Result<(), String> {
        let n = self.need_get(need_id).filter(|n| n.kind == KIND).ok_or(format!("no Brain tidy card {need_id}"))?;
        if n.status != "open" {
            return Err(format!("{need_id} is already {}", n.status));
        }
        let stored: Vec<(Item, Vec<String>)> = n.brain_tidy["items"].as_array().map(|a| a.iter().filter_map(tidy::item_from_json).collect()).unwrap_or_default();
        if let Some(bad) = ticked.iter().find(|h| !stored.iter().any(|(i, _)| i.hash() == **h)) {
            return Err(format!("{bad} isn't an item of this card"));
        }
        let scope = n.brain_tidy["scope"].as_str().unwrap_or("");
        let ws = n.brain_tidy["ws"].as_str().unwrap_or("");
        if !same_path(ws, &n.workspace) {
            return Err("that card is for another workspace".into());
        }
        let compress = n.brain_tidy["compress"] == json!(true);
        let brain = if ticked.is_empty() { None } else { Some(Brain::open(&scope_of(ws, scope, &self.paths.data_dir)?)?) };
        if let Some(b) = &brain {
            // D15: a copy of the notes before anything changes.
            let _ = brain::snapshot(b.root(), &self.paths.data_dir, &snapshot_label(ws, scope));
        }
        let (mut done, mut failed, mut declined, mut applied) = (vec![], vec![], vec![], vec![]);
        for (it, base) in &stored {
            let h = it.hash();
            if !ticked.contains(&h) {
                declined.push(h);
                continue;
            }
            let b = brain.as_ref().expect("ticked implies a Brain");
            let res = if compress {
                tidy::apply_compress(b, it, base).map(|(m, a)| {
                    if let Some((rel, gist, body_hash)) = &a.gist {
                        self.gist_set(&gist_key(scope == "central", ws), rel, Some(ApprovedGist { gist: gist.clone(), body_hash: body_hash.clone() }));
                    }
                    applied.push(a.to_json());
                    m
                })
            } else {
                tidy::apply_item(b, it, base)
            };
            match res {
                Ok(m) => done.push(m),
                Err(e) => failed.push(format!("{} {}: {e}", it.op, it.notes.join(", "))),
            }
        }
        self.brain_tidy_remember(declined);
        let summary = format!("applied {}; declined {}{}", done.len(), stored.len() - done.len() - failed.len(), if failed.is_empty() { String::new() } else { format!("; failed {}", failed.len()) });
        if !applied.is_empty() {
            self.need_update(need_id, |x| x.brain_tidy["applied"] = json!(applied));
        }
        self.close_need(need_id, "done", "user", &summary);
        // The app's own cards (pin) have no agent to tell.
        if n.source != "app" {
            self.tell_agent(&n.source, &n.workspace, &format!(
                "[the user decided the Brain tidy] {summary}.{}{} Items they declined won't be proposed again.",
                done.iter().map(|d| format!("\n- {d}")).collect::<String>(), failed.iter().map(|d| format!("\n- FAILED {d}")).collect::<String>()
            ));
        }
        self.touch();
        if failed.is_empty() { Ok(()) } else { Err(format!("{summary}: {}", failed.join("; "))) }
    }

    /// Window: the card's items with note text (redacted), by need id. Read only.
    pub fn brain_tidy_diff_json(&self, _w: &crate::WindowSeal, need_id: &str) -> Result<Value, String> {
        let n = self.need_get(need_id).filter(|n| n.kind == KIND).ok_or(format!("no Brain tidy card {need_id}"))?;
        Ok(tidy::diff_json(&n.brain_tidy))
    }

    /// The user dismissed the card: every item counts as declined.
    pub(super) fn brain_tidy_reject_all(&self, n: &Need) {
        let hashes = n.brain_tidy["items"].as_array().map(|a| a.iter().filter_map(tidy::item_from_json).map(|(i, _)| i.hash()).collect()).unwrap_or_default();
        self.brain_tidy_remember(hashes);
    }

    /// Set (or clear, `None`) one approved gist. Only the window's apply and Undo call it.
    fn gist_set(&self, key: &str, rel: &str, g: Option<ApprovedGist>) {
        let mut st = self.store.lock().unwrap();
        let m = st.approved_gists.entry(key.to_string()).or_default();
        match g {
            Some(g) => {
                m.insert(rel.to_string(), g);
            }
            None => {
                m.remove(rel);
            }
        }
        if m.is_empty() {
            st.approved_gists.remove(key);
        }
        st.save();
    }

    /// Window: undo an applied Compress lessons card (IPC `brain_tidy_undo` only). Each item
    /// comes back unless its note changed since (that item is refused, the rest still undo).
    pub fn brain_tidy_undo(self: &Arc<Self>, _w: &crate::WindowSeal, need_id: &str) -> Result<String, String> {
        let n = self.need_get(need_id).filter(|n| n.kind == KIND && n.brain_tidy["compress"] == json!(true)).ok_or(format!("no Compress lessons card {need_id}"))?;
        let list = n.brain_tidy["applied"].as_array().cloned().unwrap_or_default();
        if n.status != "done" || list.is_empty() {
            return Err("nothing of that card was applied, so there is nothing to undo".into());
        }
        let (scope, ws) = (n.brain_tidy["scope"].as_str().unwrap_or(""), n.brain_tidy["ws"].as_str().unwrap_or(""));
        if !same_path(ws, &n.workspace) {
            return Err("that card is for another workspace".into());
        }
        let b = Brain::open(&scope_of(ws, scope, &self.paths.data_dir)?)?;
        let _ = brain::snapshot(b.root(), &self.paths.data_dir, &snapshot_label(ws, scope));
        let key = gist_key(scope == "central", ws);
        let (mut done, mut failed, mut left) = (vec![], vec![], vec![]);
        for v in list {
            let Some(a) = tidy::Applied::from_json(&v) else { continue };
            if v["undone"] == json!(true) {
                left.push(v);
                continue;
            }
            match tidy::undo_compress(&b, &a) {
                Ok(m) => {
                    if let Some((rel, gist, h)) = &a.gist {
                        // Only the gist this card set (an edit or a later card's gist stays).
                        let same = self.store.lock().unwrap().approved_gists.get(&key).and_then(|g| g.get(rel)).is_some_and(|g| g.gist == *gist && g.body_hash == *h);
                        if same {
                            self.gist_set(&key, rel, None);
                        }
                    }
                    done.push(m);
                    let mut v = v;
                    v["undone"] = json!(true);
                    left.push(v);
                }
                Err(e) => {
                    failed.push(e);
                    left.push(v);
                }
            }
        }
        self.need_update(need_id, |x| x.brain_tidy["applied"] = json!(left));
        self.touch();
        let summary = format!("undid {}{}", done.len(), if failed.is_empty() { String::new() } else { format!("; refused {}: {}", failed.len(), failed.join("; ")) });
        if failed.is_empty() { Ok(summary) } else { Err(summary) }
    }

    /// A compress run's one proposal (D18), as a tidy card (`compress: true`) for the user. The
    /// run's propose tool (S6) calls it; it changes nothing in any Brain.
    pub fn brain_compress_propose(&self, source: &str, ws: &str, scope: &str, args: &Value) -> Result<String, String> {
        check_args(args, &["items"])?;
        let key = tidy_key(ws, scope);
        let all = Brain::open_read(&scope_of(ws, scope, &self.paths.data_dir)?)?.ok_or("that Brain doesn't exist yet")?.list();
        if tidy_card_open(&self.store.lock().unwrap().needs, &key) {
            return Err("a Brain tidy card for this Brain is already waiting for the user".into());
        }
        let items = tidy::compress_propose(&key, args.get("items").unwrap_or(&Value::Null), &all)?;
        let id = self.need_add(Need {
            workspace: ws.to_string(),
            kind: KIND.into(),
            title: format!("Compress lessons: {} change(s) to review", items.len()),
            tldr: format!("{} change(s) to make the lessons shorter; no rule is dropped, nothing changes until you tick and apply, and Undo puts it back", items.len()),
            details: items.iter().map(|i| format!("- {} {}\n", i.op, i.notes.join(", "))).collect(),
            priority: "week".into(),
            source: source.into(),
            brain_tidy: json!({"key": key, "scope": scope, "ws": ws, "compress": true, "items": tidy::items_json(&items, &all)}),
            ..Default::default()
        });
        Ok(format!("proposal {id} is waiting for the user ({} item(s)). Nothing changes until they approve; you can't propose again in this run.", items.len()))
    }

    /// D5: once per converted lesson row, a card offering to pin its unpinned lessons that hold
    /// a hard-rule word (at most `PIN_CARD_MAX`, in stored order). Raised once (the row's
    /// `pin-offered:` flag), never again after a decline or a re-upgrade; nothing is pinned until
    /// the user applies it in the window. Waits while another tidy card for the Brain is open.
    pub(super) fn brain_pin_card(&self, ws: Option<&str>) {
        let (scope, w) = match ws { Some(w) => ("ws", w), None => ("central", "") };
        let key = tidy_key(w, scope);
        let rows: Vec<_> = {
            let st = self.store.lock().unwrap();
            if tidy_card_open(&st.needs, &key) {
                return;
            }
            CONVERTIBLE.iter().filter(|c| c.shape == Shape::List && c.central == ws.is_none())
                .filter(|c| is_converted(&st, c, w) && !st.brain_converted.contains_key(&pin_flag(c.field, c.central, w)))
                .collect()
        };
        if rows.is_empty() {
            return;
        }
        let ws_of_card = match ws { Some(w) => w.to_string(), None => self.command_dir() };
        let Ok(sc) = scope_of(&ws_of_card, scope, &self.paths.data_dir) else { return };
        let Ok(Some(b)) = Brain::open_read(&sc) else { return };
        let all = b.list();
        let found: Vec<&(String, Note)> = all.iter().filter(|(_, n)| !n.pinned && rows.iter().any(|c| c.owns(n)) && tidy::has_rule_word(&format!("{}\n{}", n.title, n.body))).collect();
        let items: Vec<Item> = {
            let st = self.store.lock().unwrap();
            found.iter().map(|(r, _)| Item { op: "pin".into(), notes: vec![r.clone()], reason: "it holds a hard-rule word (never, always, must, banned, do not, don't); pinned lessons come first in their section".into(), ..Default::default() })
                .filter(|i| !st.brain_tidy_rejected.contains(&i.hash())).collect()
        };
        {
            let mut st = self.store.lock().unwrap();
            for c in &rows {
                st.brain_converted.insert(pin_flag(c.field, c.central, w), "1".into());
            }
            st.save();
        }
        if items.is_empty() {
            return;
        }
        let more = items.len().saturating_sub(tidy::PIN_CARD_MAX);
        let items: Vec<Item> = items.into_iter().take(tidy::PIN_CARD_MAX).collect();
        self.need_add(Need {
            workspace: ws_of_card.clone(),
            kind: KIND.into(),
            title: format!("Pin {} lesson(s) that state a hard rule?", items.len()),
            tldr: format!("{} lesson(s) say never, always, must or similar; pinning puts them first in their section{}. Nothing is pinned until you tick and apply",
                items.len(), if more > 0 { format!(" ({more} more matched; pin those in the Brain tab)") } else { String::new() }),
            details: items.iter().map(|i| format!("- pin {}\n", i.notes[0])).collect(),
            priority: "week".into(),
            source: "app".into(),
            brain_tidy: json!({"key": key, "scope": scope, "ws": ws_of_card, "items": tidy::items_json(&items, &all)}),
            ..Default::default()
        });
    }

    /// D4: the visible lessons passed `LESSON_TOKENS` (a new state): one heads-up that suggests
    /// lessons to merge. It suggests only; nothing is hidden or cut.
    pub(super) fn brain_lessons_over_card(&self, ws: &str, lesson_tokens: usize) {
        let mut pairs: Vec<String> = Vec::new();
        let central = self.brain_central_existing().map(|b| b.list()).unwrap_or_default();
        let mine = if self.is_command_ws(ws) { vec![] } else { self.brain_ws(ws).map(|b| b.list()).unwrap_or_default() };
        for notes in [&mine, &central] {
            let lessons: Vec<(String, Note)> = notes.iter().filter(|(_, n)| brain::is_lesson(n)).cloned().collect();
            pairs.extend(tidy::merge_suggestions(&lessons).into_iter().map(|(a, b)| format!("- {a} and {b}")));
        }
        let pairs: Vec<String> = pairs.into_iter().take(tidy::PIN_CARD_MAX).collect();
        self.need_add(Need {
            workspace: ws.to_string(), kind: "heads_up".into(),
            title: format!("Lessons are about {lesson_tokens} tokens of every prompt"),
            tldr: format!("Every lesson is still in the prompt in full; past {} tokens it's worth merging similar ones", brain::LESSON_TOKENS),
            details: format!("Nothing was cut or hidden. {}", if pairs.is_empty() { "No two lessons look alike by title; merging or shortening lessons in the Brain tab keeps prompts smaller.".to_string() } else { format!("These look alike, worth merging:\n{}", pairs.join("\n")) }),
            priority: "week".into(), source: "app".into(),
            brain_tidy: json!({"key": tidy_key(ws, "ws"), "scope": "ws", "ws": ws, "lessons_over": true, "items": []}),
            ..Default::default()
        });
    }

    /// D10: a workspace with Claude Code memory files and no answer yet gets one card per app
    /// start. Only folder names are listed here; no memory file is read until Import.
    pub(super) fn memory_card_raise(&self, ws: &str) {
        let cfg = crate::config::claude_config_dir();
        {
            let s = self.settings.read().unwrap();
            if s.keep_claude_memory || s.claude_memory_choice(std::path::Path::new(ws)).is_some() {
                return;
            }
        }
        let k = crate::store::ws_key(ws);
        if MEMORY_CARD_SHOWN.lock().unwrap_or_else(|e| e.into_inner()).contains(&k)
            || !crate::config::has_claude_memory(std::path::Path::new(ws), &cfg) {
            return;
        }
        MEMORY_CARD_SHOWN.lock().unwrap_or_else(|e| e.into_inner()).insert(k);
        if self.store.lock().unwrap().needs.iter().any(|n| n.kind == MEMORY_KIND && n.status == "open" && same_path(&n.workspace, ws)) {
            return;
        }
        self.need_add(Need {
            workspace: ws.to_string(),
            kind: MEMORY_KIND.into(),
            title: "This project has Claude Code memory files".into(),
            tldr: "Import them into the Brain (then Claude Code's own memory turns off here), keep Claude Code's memory, or decide later. It stays on until you answer".into(),
            details: "Import: each memory file becomes an unpinned Brain note tagged imported-memory (a note with the same title is updated, not copied). Keep: Claude Code keeps its own memory in this project. Not now: nothing changes; this card comes back next start.".into(),
            priority: "week".into(),
            source: "app".into(),
            ..Default::default()
        });
    }

    /// Window: the memory card's answer (IPC `memory_card` only): `import`, `keep` or `later`.
    pub fn memory_card(self: &Arc<Self>, _w: &crate::WindowSeal, need_id: &str, choice: &str) -> Result<String, String> {
        let n = self.need_get(need_id).filter(|n| n.kind == MEMORY_KIND).ok_or(format!("no memory card {need_id}"))?;
        if n.status != "open" {
            return Err(format!("{need_id} is already {}", n.status));
        }
        let ws = n.workspace.clone();
        let msg = match choice {
            "import" => {
                let dirs = crate::config::claude_memory_dirs(std::path::Path::new(&ws), &crate::config::claude_config_dir())
                    .map_err(|_| "can't tell where this project's memory files are; nothing was imported".to_string())?;
                let msg = self.memory_import(&ws, &dirs)?;
                self.memory_choice_set(&ws, "off")?;
                msg
            }
            "keep" => {
                self.memory_choice_set(&ws, "keep")?;
                "Claude Code keeps its own memory in this project".to_string()
            }
            "later" => "nothing changed; the card comes back next start".to_string(),
            other => return Err(format!("choice must be import, keep or later, not {other:?}")),
        };
        self.close_need(need_id, if choice == "later" { "dismissed" } else { "done" }, "user", &msg);
        self.touch();
        Ok(msg)
    }

    fn memory_choice_set(&self, ws: &str, v: &str) -> Result<(), String> {
        let mut s = self.settings.write().unwrap();
        s.claude_memory.insert(ws.to_string(), v.to_string());
        s.save(&self.paths).map_err(|e| e.to_string())
    }

    /// Import every memory file (`*.md`, not the `MEMORY.md` index, no links, at most
    /// `MEMORY_FILE_MAX`) of `dirs` as an unpinned note tagged `imported-memory`, through the
    /// duplicate guard's exact-title upsert (D17): the same title updates that note (old body to
    /// `archive/`). A file that looks like a secret or won't save is skipped and listed.
    pub(super) fn memory_import(&self, ws: &str, dirs: &[PathBuf]) -> Result<String, String> {
        let b = Brain::open(&Scope::Workspace(PathBuf::from(ws)))?;
        let _ = brain::snapshot(b.root(), &self.paths.data_dir, &snapshot_label(ws, "ws"));
        let (mut made, mut updated, mut skipped) = (0, 0, vec![]);
        let mut files: Vec<PathBuf> = dirs.iter().filter_map(|d| std::fs::read_dir(d).ok()).flat_map(|rd| rd.flatten().map(|e| e.path())).collect();
        files.sort();
        for p in files {
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let ok = std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file() && m.len() <= MEMORY_FILE_MAX);
            if !name.to_ascii_lowercase().ends_with(".md") || name.eq_ignore_ascii_case("MEMORY.md") {
                continue;
            }
            let Some(text) = ok.then(|| std::fs::read_to_string(&p).ok()).flatten() else {
                skipped.push(format!("{name} (too big, a link or unreadable)"));
                continue;
            };
            let (title, body) = memory_note(&name, &text);
            if body.trim().is_empty() {
                continue;
            }
            let all = b.list();
            // Only an unpinned lesson or an earlier import may be updated; any other note with
            // this title (pinned, or the brief, rules or tuning note) is left alone and the file
            // skipped, so an import never overwrites a pinned note or bypasses `write_whole`.
            let (mine, others): (Vec<&(String, Note)>, Vec<&(String, Note)>) = all.iter().partition(|(r, n)| importable(r, n));
            let same_name = |n: &Note| crate::brain_dedupe::normalise(&n.title) == crate::brain_dedupe::normalise(&title) || brain::slug(&n.title) == brain::slug(&title);
            if let Some((r, _)) = others.iter().find(|(_, n)| same_name(n)) {
                skipped.push(format!("{name} (a pinned or project note has its title: {r})"));
                continue;
            }
            let lessons: Vec<crate::brain_dedupe::Lesson> = mine.iter().map(|(r, n)| crate::brain_dedupe::Lesson { rel: r, title: &n.title, body: &n.body }).collect();
            let same = match crate::brain_dedupe::similar_lesson(&lessons, &title, &body, None) {
                Some(crate::brain_dedupe::Similar::Same(rel)) => all.iter().find(|(r, _)| *r == rel).cloned(),
                _ => None,
            };
            let note = match &same {
                Some((_, n)) => Note { body: body.clone(), tags: tags_with(&n.tags, IMPORTED_TAG), ..n.clone() },
                None => Note { title: title.clone(), kind: Kind::Fact, tags: vec![IMPORTED_TAG.into()], body: body.clone(), source: "import:claude-memory".into(), ..Default::default() },
            };
            if let Some((rel, n)) = &same {
                if n.body.trim() == body.trim() {
                    continue;
                }
                if let Err(e) = b.archive(rel) {
                    skipped.push(format!("{name} ({e})"));
                    continue;
                }
            }
            match b.write(&note) {
                Ok(_) if same.is_some() => updated += 1,
                Ok(_) => made += 1,
                Err(e) => {
                    // The note was archived for the update: put it back as it was.
                    if let Some((_, n)) = &same {
                        let _ = b.write(n);
                    }
                    skipped.push(format!("{name} ({e})"));
                }
            }
        }
        Ok(format!("imported {made} new note(s), updated {updated}{}", if skipped.is_empty() { String::new() } else { format!("; skipped {}: {}", skipped.len(), skipped.join(", ")) }))
    }

    fn brain_tidy_remember(&self, hashes: Vec<String>) {
        let mut st = self.store.lock().unwrap();
        for h in hashes {
            if !st.brain_tidy_rejected.contains(&h) {
                st.brain_tidy_rejected.push(h);
            }
        }
        let over = st.brain_tidy_rejected.len().saturating_sub(REJECTED_MAX);
        // retain with a counter, not drain(..over): the redaction cut-scan flags range slices.
        let mut i = 0;
        st.brain_tidy_rejected.retain(|_| { i += 1; i > over });
        st.save();
    }
}

/// The flag in `brain_converted` that a lesson row's pin card was raised (D5).
fn pin_flag(field: &str, central: bool, ws: &str) -> String {
    format!("pin-offered:{}", conv_key(field, central, ws))
}

/// The snapshot folder name of a tidy's Brain (D15), as conversion names it.
fn snapshot_label(ws: &str, scope: &str) -> String {
    snapshot_scope(row(if scope == "central" { "lessons" } else { "project_lessons" }), ws)
}

/// May a memory import update this note? Only an unpinned lesson or earlier import that isn't
/// the brief, rules or tuning note.
fn importable(rel: &str, n: &Note) -> bool {
    !n.pinned && !brain::is_whole(rel) && (brain::is_lesson(n) || n.tags.iter().any(|t| t.eq_ignore_ascii_case(IMPORTED_TAG)))
}

fn tags_with(tags: &[String], t: &str) -> Vec<String> {
    let mut v = tags.to_vec();
    if !v.iter().any(|x| x.eq_ignore_ascii_case(t)) {
        v.push(t.to_string());
    }
    v
}

/// A memory file as a note: the front matter's `name` (else the first heading, else the file
/// name) as its title, and the text after the front matter as its body.
fn memory_note(file: &str, text: &str) -> (String, String) {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n");
    let (front, body) = match text.strip_prefix("---\n").and_then(|r| r.split_once("\n---")) {
        Some((f, b)) => (f.to_string(), b.trim_start_matches(['-']).trim_start_matches('\n').to_string()),
        None => (String::new(), text.clone()),
    };
    let name = front.lines().find_map(|l| l.strip_prefix("name:")).map(|v| v.trim().trim_matches(['"', '\'']).to_string());
    let heading = body.lines().find_map(|l| l.strip_prefix("# ")).map(|v| v.trim().to_string());
    let stem = file.trim_end_matches(".md").trim_end_matches(".MD").replace(['-', '_'], " ");
    let title = name.or(heading).filter(|t| !t.is_empty()).unwrap_or(stem);
    (title, body.trim().to_string())
}

#[cfg(test)]
#[path = "brain_tidy_app_tests.rs"]
mod tests;
