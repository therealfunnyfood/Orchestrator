//! The Brain tools agents call (brain_search, brain_read, brain_write) and the recall that
//! spawn_thread appends to a new thread's task.
//!
//! Who may touch which Brain: a worker thread reads its own workspace's Brain and only the
//! central notes marked `visibility: shared`, and writes its own workspace Brain only; an
//! orchestrator reads its workspace and the central Brain and writes either; the Command chat works on the central Brain only. The workspace
//! always comes from the session key, never from an argument, and unknown arguments are refused.

use super::brain_convert::CONVERTIBLE;
use super::brain_policy::{visible, Audience, Reader};
use super::{App, ORCHESTRATOR};
use crate::brain::{self, Brain, Confidence, Hit, Kind, Note, Scope, Visibility, RECALL_TOKENS};
use crate::brain_dedupe::{normalise, similar_lesson, Lesson, Similar};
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

fn reader(role: &Role) -> Reader {
    match role {
        Role::Thread(_) => Reader::Thread,
        Role::Orchestrator => Reader::Orchestrator,
        Role::Command => Reader::Command,
    }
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

/// A note the writer can't see (`visible`) whose title is `note`'s (compared normalised, or
/// the same file name) is refused without naming it: a write must neither reveal nor replace it.
fn hidden_clash(notes: &[(String, Note)], note: &Note, aud: &Audience) -> Result<(), String> {
    let (t, me) = (normalise(&note.title), brain::slug(&note.title));
    if notes.iter().any(|(_, n)| !visible(n, aud) && (normalise(&n.title) == t || brain::slug(&n.title) == me)) {
        return Err("not saved: another note already has this title; choose a different title".into());
    }
    Ok(())
}

/// The duplicate guard for a lesson `note` about to be written (D17), against the lessons of
/// `notes` the writer may see: Ok(Some) with the lesson it is (named in `supersedes` by path or
/// title, or the same title), Ok(None) for a new lesson, Err naming a close one.
fn lesson_match(notes: Vec<(String, Note)>, note: &Note, aud: &Audience) -> Result<Option<(String, Note)>, String> {
    let lessons: Vec<(String, Note)> = notes.into_iter().filter(|(_, n)| brain::is_lesson(n) && visible(n, aud)).collect();
    let pool: Vec<Lesson> = lessons.iter().map(|(rel, n)| Lesson { rel, title: &n.title, body: &n.body }).collect();
    let named = note.supersedes.iter()
        .find_map(|s| lessons.iter().find(|(r, n)| r == s || normalise(&n.title) == normalise(s)).map(|(r, _)| r.as_str()));
    match similar_lesson(&pool, &note.title, &note.body, named) {
        None => Ok(None),
        Some(Similar::Close { rel, title }) => Err(format!(
            "not saved: similar to \"{title}\" ({rel}): update it instead (pass supersedes: \"{rel}\" or the same title)")),
        Some(Similar::Same(rel)) => Ok(lessons.into_iter().find(|(r, _)| *r == rel)),
    }
}

/// `note` as an update of lesson `old`: its title and type (so its path) stay; its tags gain
/// the new ones; pin, visibility (unless given) and expiry carry over.
fn merge_into(note: &mut Note, old: &Note, visibility_given: bool) {
    note.title.clone_from(&old.title);
    note.kind = old.kind;
    let mut tags = old.tags.clone();
    tags.extend(note.tags.iter().filter(|t| !old.tags.iter().any(|o| o.eq_ignore_ascii_case(t))).cloned());
    note.tags = tags;
    note.pinned |= old.pinned;
    if !visibility_given {
        note.visibility = old.visibility;
    }
    if note.expires.is_none() {
        note.expires.clone_from(&old.expires);
    }
    let me = brain::slug(&old.title);
    note.supersedes.retain(|s| brain::slug(s) != me && !s.ends_with(&format!("/{me}.md")));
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
            let aud = self.brain_audience(reader(&role), at == Where::Central, &ws);
            match self.brain_open(at, &ws)?.read(which) {
                Ok(n) if visible(&n, &aud) => return Ok(brain::render(&n)),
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
        let mut note = Note {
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
        // A lesson goes through the duplicate guard (D17): the same lesson updates its note,
        // a close one is refused with its name.
        let notes = brain.list();
        let aud = self.brain_audience(reader(&role), at == Where::Central, &ws);
        hidden_clash(&notes, &note, &aud)?;
        let same = if brain::is_lesson(&note) { lesson_match(notes, &note, &aud)? } else { None };
        if let Some((_, old)) = &same {
            merge_into(&mut note, old, args.get("visibility").is_some());
        }
        // The brief, rules and tuning notes have one writer, which keeps the field copy an
        // older app reads equal to the note (D3).
        let whole = (at == Where::Ws && !matches!(role, Role::Thread(_))).then(|| brain::whole_rel(note.kind, &note.title))
            .and_then(|rel| CONVERTIBLE.iter().find(|c| c.title == note.title.trim() && c.rel() == rel));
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
        let rel = if let Some(c) = whole {
            self.write_whole(&ws, c.field, &note.body)?;
            c.rel()
        } else if let Some((rel, old)) = &same {
            // The old body goes to archive/; if the new one can't be written, the old note is put back.
            brain.archive(rel)?;
            if let Err(e) = brain.write(&note) {
                let _ = brain.write(old);
                return Err(e.to_string());
            }
            rel.clone()
        } else {
            brain.write(&note).map_err(|e| e.to_string())?
        };
        if brain::is_lesson(&note) && whole.is_none() && !matches!(role, Role::Thread(_)) {
            // The lesson a correction asked for is saved: wait_for_threads stops asking (D9).
            self.owes_lesson.lock().unwrap().remove(key);
        }
        let what = if same.is_some() { "updated lesson" } else { "saved" };
        Ok(format!("{what} {} note {rel}", if at == Where::Central { "central" } else { "workspace" }))
    }

    /// Search hits `role` may see (`brain_policy::visible`): in the central Brain a worker
    /// gets only notes marked shared, and lessons follow the workspace's type and lesson scope.
    fn brain_hits(&self, role: &Role, at: Where, ws: &str, q: &str, limit: usize) -> Result<Vec<Hit>, String> {
        let b = self.brain_open(at, ws)?;
        if at == Where::Ws {
            return Ok(b.search(q, limit));
        }
        let aud = self.brain_audience(reader(role), true, ws);
        // Filtered after the search, so look deeper than `limit`.
        Ok(b.search(q, FILTER_DEPTH).into_iter()
            .filter(|h| b.read(&h.rel).is_ok_and(|n| visible(&n, &aud)))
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
