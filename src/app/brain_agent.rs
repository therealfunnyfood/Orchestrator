//! The Brain tools agents call (brain_search, brain_read, brain_write) and the recall that
//! spawn_thread appends to a new thread's task.
//!
//! Who may touch which Brain: a worker thread reads its own workspace's Brain and only the
//! central notes marked `visibility: shared`, and writes its own workspace Brain only; an
//! orchestrator reads its workspace and the central Brain and writes either; the Command chat works on the central Brain only. The workspace
//! always comes from the session key, never from an argument, and unknown arguments are refused.

use super::{App, ORCHESTRATOR};
use crate::brain::{self, Brain, Confidence, Hit, Kind, Note, Scope, Visibility, RECALL_TOKENS};
use serde_json::Value;
use std::path::PathBuf;

const SEARCH_ARGS: [&str; 3] = ["query", "scope", "limit"];
const READ_ARGS: [&str; 3] = ["path", "title", "scope"];
const WRITE_ARGS: [&str; 9] = ["title", "body", "type", "tags", "scope", "pinned", "supersedes", "expires", "visibility"];
const DEFAULT_LIMIT: usize = 8;
const MAX_LIMIT: usize = 20;
const RECALL_HITS: usize = 5;
const FILTER_DEPTH: usize = 100;

/// Who is calling.
#[derive(Clone, PartialEq, Debug)]
enum Role {
    Thread(String),
    Orchestrator,
    Command,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Where {
    Ws,
    Central,
}

fn default_scope(role: &Role) -> &'static str {
    if *role == Role::Command { "central" } else { "ws" }
}

/// The Brains a read may use for `role` and the requested `scope`. A worker's central
/// reads are cut to notes marked shared (`may_see`).
fn read_targets(role: &Role, scope: Option<&str>) -> Result<Vec<Where>, String> {
    match (role, scope.unwrap_or(default_scope(role))) {
        (Role::Command, "ws") => Err("the Command chat uses the central Brain only (scope \"central\")".into()),
        (Role::Command, "both") => Ok(vec![Where::Central]),
        (_, "ws") => Ok(vec![Where::Ws]),
        (_, "central") => Ok(vec![Where::Central]),
        (_, "both") => Ok(vec![Where::Ws, Where::Central]),
        (_, other) => Err(format!("scope must be ws, central or both, not {other:?}")),
    }
}

/// May `role` see `note` in the Brain at `at`? A worker sees workspace notes and only the
/// central notes marked shared; orchestrator-only notes (the default) stay hidden from it.
fn may_see(role: &Role, at: Where, note: &Note) -> bool {
    !is_cut(role, at) || brain::worker_visible(note)
}

/// Is `role`'s view of the Brain at `at` cut to shared notes?
fn is_cut(role: &Role, at: Where) -> bool {
    matches!(role, Role::Thread(_)) && at == Where::Central
}

/// Where a write goes. A thread writes its own workspace only.
fn write_target(role: &Role, scope: Option<&str>) -> Result<Where, String> {
    match (role, scope.unwrap_or(default_scope(role))) {
        (Role::Thread(_), "central") => Err("workers write their own workspace Brain only (scope \"ws\"); ask the orchestrator to save a central note".into()),
        (Role::Command, "ws") => Err("the Command chat writes the central Brain only (scope \"central\")".into()),
        (_, "ws") => Ok(Where::Ws),
        (_, "central") => Ok(Where::Central),
        (_, other) => Err(format!("scope must be ws or central for a write, not {other:?}")),
    }
}

pub(super) fn check_args(args: &Value, allowed: &[&str]) -> Result<(), String> {
    match args {
        Value::Null => Ok(()),
        Value::Object(m) => match m.keys().find(|k| !allowed.contains(&k.as_str())) {
            Some(k) => Err(format!("unknown argument {k:?}; this tool takes: {}", allowed.join(", "))),
            None => Ok(()),
        },
        _ => Err("arguments must be an object".into()),
    }
}

pub(super) fn text<'a>(args: &'a Value, k: &str) -> Option<&'a str> {
    args.get(k).and_then(Value::as_str)
}

fn list_arg(args: &Value, k: &str) -> Result<Vec<String>, String> {
    match args.get(k) {
        None | Some(Value::Null) => Ok(vec![]),
        Some(Value::String(s)) => Ok(s.split(',').map(|t| t.trim().to_string()).filter(|t| !t.is_empty()).collect()),
        Some(Value::Array(a)) => a.iter().map(|v| v.as_str().map(|s| s.trim().to_string()).ok_or(format!("{k} must be a list of strings"))).collect(),
        _ => Err(format!("{k} must be a list of strings")),
    }
}

impl App {
    fn brain_role(&self, key: &str) -> Result<(Role, String), String> {
        if self.is_command(key) {
            return Ok((Role::Command, self.ws_of(key)));
        }
        // An unknown key must not fall back to the window's workspace.
        let ws = self.ws_of_known(key).ok_or("this session has no workspace, so no Brain")?;
        Ok((if key.starts_with(ORCHESTRATOR) { Role::Orchestrator } else { Role::Thread(key.to_string()) }, ws))
    }

    fn brain_open(&self, at: Where, ws: &str) -> Result<Brain, String> {
        Brain::open(&match at {
            Where::Ws => Scope::Workspace(PathBuf::from(ws)),
            Where::Central => Scope::Central(self.paths.data_dir.clone()),
        })
    }

    pub fn brain_search_agent(&self, key: &str, args: &Value) -> Result<String, String> {
        check_args(args, &SEARCH_ARGS)?;
        let (role, ws) = self.brain_role(key)?;
        let q = text(args, "query").filter(|q| !q.trim().is_empty()).ok_or("query is required")?;
        let limit = args.get("limit").and_then(Value::as_u64).map_or(DEFAULT_LIMIT, |n| (n as usize).clamp(1, MAX_LIMIT));
        let targets = read_targets(&role, text(args, "scope"))?;
        let mut out = String::new();
        let mut any = false;
        for at in targets {
            let hits = self.brain_hits(&role, at, &ws, q, limit)?;
            for h in hits {
                any = true;
                let label = if at == Where::Central { "central" } else { "ws" };
                out += &format!("[{label}] {} ({}) {}: {}\n", h.title, h.kind.name(), h.rel, h.snippet);
            }
        }
        if !any {
            out += "no matching notes\n";
        }
        Ok(out)
    }

    pub fn brain_read_agent(&self, key: &str, args: &Value) -> Result<String, String> {
        check_args(args, &READ_ARGS)?;
        let (role, ws) = self.brain_role(key)?;
        let which = text(args, "path").or(text(args, "title")).filter(|s| !s.trim().is_empty()).ok_or("path or title is required")?;
        let targets = read_targets(&role, text(args, "scope"))?;
        // A hidden note answers exactly like a missing one, so the error never says which it was.
        let missing = format!("no note {which:?}");
        let mut last = missing.clone();
        for at in targets {
            match self.brain_open(at, &ws)?.read(which) {
                Ok(n) if may_see(&role, at, &n) => return Ok(brain::render(&n)),
                Ok(_) => last = missing.clone(),
                Err(e) => last = if is_cut(&role, at) || e.starts_with("no note") { missing.clone() } else { e },
            }
        }
        Err(last)
    }

    pub fn brain_write_agent(&self, key: &str, args: &Value) -> Result<String, String> {
        check_args(args, &WRITE_ARGS)?;
        let (role, ws) = self.brain_role(key)?;
        let at = write_target(&role, text(args, "scope"))?;
        if args.get("visibility").is_some() && matches!(role, Role::Thread(_)) {
            return Err("workers can't set a note's visibility".into());
        }
        let visibility = match text(args, "visibility") {
            None => Visibility::default(),
            Some("shared") => Visibility::Shared,
            Some("orchestrator") => Visibility::Orchestrator,
            Some(v) => return Err(format!("visibility must be shared or orchestrator, not {v:?}")),
        };
        let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(false);
        if pinned && matches!(role, Role::Thread(_)) {
            return Err("threads can't pin notes; ask the orchestrator to pin it".into());
        }
        let title = text(args, "title").filter(|t| !t.trim().is_empty()).ok_or("title is required")?;
        let body = text(args, "body").ok_or("body is required")?;
        let kind = match text(args, "type") {
            None => Kind::default(),
            Some(t) => Kind::parse(t).ok_or_else(|| format!("type must be one of: {}", Kind::ALL.map(|k| k.name()).join(", ")))?,
        };
        let (source, confidence) = match &role {
            Role::Thread(n) => (format!("thread:{n}"), Confidence::Inferred),
            Role::Orchestrator => ("orchestrator".to_string(), Confidence::Stated),
            Role::Command => ("command".to_string(), Confidence::Stated),
        };
        let note = Note {
            title: title.to_string(),
            kind,
            tags: list_arg(args, "tags")?,
            source,
            confidence,
            pinned,
            visibility,
            expires: text(args, "expires").filter(|e| !e.trim().is_empty()).map(str::to_string),
            supersedes: list_arg(args, "supersedes")?,
            body: body.to_string(),
            ..Default::default()
        };
        let brain = self.brain_open(at, &ws)?;
        if matches!(role, Role::Thread(_)) {
            // A title is one name across every type folder (reads and [[links]] resolve by it),
            // so check the note's file in each folder and any note whose title slugs the same.
            let me = brain::slug(&note.title);
            let mut clashes: Vec<String> = Kind::ALL.iter().map(|k| format!("{}/{me}.md", k.folder())).collect();
            clashes.extend(brain.list().into_iter().filter(|(_, n)| brain::slug(&n.title) == me).map(|(r, _)| r));
            clashes.sort();
            clashes.dedup();
            for rel in clashes {
                match brain.read(&rel) {
                    Ok(old) if old.pinned || old.source != note.source => {
                        return Err(format!("can't replace {rel}: it is {} (workers only update notes they wrote, and never pinned ones); write a note with a new title", if old.pinned { "pinned" } else { "someone else's note" }));
                    }
                    Ok(_) => {}
                    Err(e) if e.starts_with("no note") => {}
                    Err(e) => return Err(format!("can't check the existing note {rel}: {e}")),
                }
            }
        }
        let rel = brain.write(&note).map_err(|e| e.to_string())?;
        Ok(format!("saved {} note {rel}", if at == Where::Central { "central" } else { "workspace" }))
    }

    /// Search hits `role` may see: for a worker's central search only notes marked shared.
    fn brain_hits(&self, role: &Role, at: Where, ws: &str, q: &str, limit: usize) -> Result<Vec<Hit>, String> {
        let b = self.brain_open(at, ws)?;
        if !is_cut(role, at) {
            return Ok(b.search(q, limit));
        }
        // Filtered after the search, so look deeper than `limit`.
        Ok(b.search(q, FILTER_DEPTH).into_iter()
            .filter(|h| b.read(&h.rel).is_ok_and(|n| may_see(role, at, &n)))
            .take(limit).collect())
    }

    /// Notes that match a new worker's task: up to 5 hits within RECALL_TOKENS, one line each,
    /// from its workspace Brain and the central notes marked shared. "" when there are none.
    pub fn brain_recall(&self, ws: &str, task: &str) -> String {
        let role = Role::Thread(String::new());
        let mut hits = Vec::new();
        if std::path::Path::new(ws).join(crate::tasks::DIR).join("brain").is_dir() {
            hits.extend(self.brain_hits(&role, Where::Ws, ws, task, RECALL_HITS).unwrap_or_default());
        }
        hits.extend(self.brain_hits(&role, Where::Central, ws, task, RECALL_HITS).unwrap_or_default());
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        let mut out = String::new();
        for h in hits.into_iter().take(RECALL_HITS) {
            let line = format!("- {} ({}): {}\n", h.title, h.rel, h.snippet.replace('\n', " "));
            if (out.len() + line.len()) / 4 > RECALL_TOKENS {
                break;
            }
            out += &line;
        }
        out
    }
}
