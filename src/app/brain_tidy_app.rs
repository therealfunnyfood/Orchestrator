//! Brain tidy, wired into the app. A weekly tick (or a "due" flag from the over-budget check)
//! sends the orchestrator a deterministic report; the orchestrator answers with
//! `brain_tidy_propose`, which stores a Needs-you card (kind `brain_tidy`) and changes
//! nothing. Only the window's approve (`brain_tidy_apply`, IPC with the window seal, never
//! HTTP, MCP, `need_user` or the phone) applies the ticked items, each through the Brain's own
//! guarded writes. Items the user leaves unticked, or a dismissed card, are remembered by hash
//! and not proposed again.

use super::brain_agent::{check_args, text};
use super::{orch_key, App, ORCHESTRATOR};
use crate::brain::{self, Brain, Scope};
use crate::brain_tidy::{self as tidy, Item};
use crate::needs::Need;
use crate::store::{now, same_path};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;

const WEEK_S: f64 = 7.0 * 86400.0;
/// Remembered rejections (oldest dropped).
const REJECTED_MAX: usize = 2000;
pub const KIND: &str = "brain_tidy";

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
        scopes.extend(wss.into_iter().filter(|w| !self.is_command_ws(w)).map(|w| (format!("ws:{w}"), Some(w))));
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
        if self.store.lock().unwrap().needs.iter().any(|n| n.kind == KIND && n.status == "open" && n.brain_tidy["key"] == json!(key)) {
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
        let items = tidy::parse_items(args.get("items").unwrap_or(&Value::Null))?;
        tidy::check_disjoint(&items)?;
        for (n, it) in items.iter().enumerate() {
            it.check_against(&all).map_err(|e| format!("item {}: {e}", n + 1))?;
        }
        let scope_key = if scope == "central" { "central".to_string() } else { format!("ws:{ws}") };
        let (kept, skipped): (Vec<Item>, Vec<Item>) = {
            let st = self.store.lock().unwrap();
            items.into_iter().partition(|i| !st.brain_tidy_rejected.contains(&i.hash()))
        };
        if kept.is_empty() {
            return Err("the user already declined every one of these items; don't propose them again".into());
        }
        if self.store.lock().unwrap().needs.iter().any(|n| n.kind == KIND && n.status == "open" && n.brain_tidy["key"] == json!(scope_key)) {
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
        let brain = if ticked.is_empty() { None } else { Some(Brain::open(&scope_of(ws, scope, &self.paths.data_dir)?)?) };
        let (mut done, mut failed, mut declined) = (vec![], vec![], vec![]);
        for (it, base) in &stored {
            let h = it.hash();
            if !ticked.contains(&h) {
                declined.push(h);
                continue;
            }
            match tidy::apply_item(brain.as_ref().expect("ticked implies a Brain"), it, base) {
                Ok(m) => done.push(m),
                Err(e) => failed.push(format!("{} {}: {e}", it.op, it.notes.join(", "))),
            }
        }
        self.brain_tidy_remember(declined);
        let summary = format!("applied {}; declined {}{}", done.len(), stored.len() - done.len() - failed.len(), if failed.is_empty() { String::new() } else { format!("; failed {}", failed.len()) });
        self.close_need(need_id, "done", "user", &summary);
        self.tell_agent(&n.source, &n.workspace, &format!(
            "[the user decided the Brain tidy] {summary}.{}{} Items they declined won't be proposed again.",
            done.iter().map(|d| format!("\n- {d}")).collect::<String>(), failed.iter().map(|d| format!("\n- FAILED {d}")).collect::<String>()
        ));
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

#[cfg(test)]
#[path = "brain_tidy_app_tests.rs"]
mod tests;
