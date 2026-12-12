//! Brain, part C2: what the orchestrator's and Command chat's prompts carry from the notes,
//! the dual-write wrappers' note half, and the one-time migration of the old fields.
//!
//! Injection feeds `notes_sections` / `project_rules`, which the 0.8.3 prompt-stability
//! code already compares per section (`prompt_for_turn`): a pinned-note change therefore
//! reaches a running session once, as `[notes updated]` (threads: `[rules updated]`), and
//! never rewrites its system prompt. Nothing here touches that mechanism.
//!
//! Each old field (brief, rules, tuning, lessons...) has one pinned "mirror" note whose
//! `source` is `import:<hash>` or `wrapper:<hash>`, the hash being that of the field text
//! it was written from. The wrappers still write the field too (a downgrade keeps
//! working). A field that changed without the wrappers (the hash differs) is mirrored again
//! before injection, so the note a prompt reads is never older than the field.

use super::*;
use crate::brain::{self, Brain, Confidence, Kind, Note, Scope, Visibility};
use sha2::{Digest, Sha256};

/// One old field and its place in the Brain and in a prompt.
struct Legacy {
    title: &'static str,
    kind: Kind,
    tags: &'static [&'static str],
    /// Who may read the note: the personal list is the orchestrators'; the rest is shared.
    visibility: Visibility,
    text: String,
    /// The section heading in an orchestrator's prompt (None: not in this workspace's).
    head: Option<String>,
    /// The section heading in the Command chat's prompt (central items only).
    cmd_head: Option<&'static str>,
}

impl Legacy {
    fn rel(&self) -> String {
        format!("{}/{}.md", self.kind.folder(), brain::slug(self.title))
    }
}

/// What a prompt gets: its sections and whether a scope's pinned notes outgrew the budget.
pub(super) struct Built {
    pub sections: Vec<(String, String)>,
    /// Titles of the pinned notes left out for size, per scope.
    pub over_ws: Vec<String>,
    pub over_central: Vec<String>,
}

const TOOLS_LINE: &str = "More notes are saved than the ones above. brain_search finds them, brain_read opens one, \
brain_write saves one (scope ws or central; pin only what every turn needs).";
const TOOLS_LINE_CENTRAL: &str = "More notes are saved than the ones above. brain_search finds them, brain_read opens one, \
brain_write saves one (central notes only; pin only what every turn needs).";

fn hash(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

fn tokens(s: &str) -> usize {
    s.chars().count().div_ceil(4)
}

/// The hash a mirror note was written from.
fn source_hash(source: &str) -> Option<&str> {
    source.strip_prefix("import:").or_else(|| source.strip_prefix("wrapper:"))
}

enum Mirrored {
    Kept,
    Written { redacted: bool },
    Failed,
}

/// Write the pinned mirror note for `it` unless it already holds this field text. A secret
/// the vault knows is written as `[secret:NAME]`; the field itself is left as it is.
fn mirror(b: &Brain, notes: &[(String, Note)], it: &Legacy, src: &str, force: bool) -> Mirrored {
    let h = hash(&it.text);
    let ex = notes.iter().find(|(r, _)| *r == it.rel()).map(|(_, n)| n);
    let current = ex.is_some_and(|n| source_hash(&n.source) == Some(h.as_str()));
    if (current && !force) || (ex.is_none() && it.text.trim().is_empty()) {
        return Mirrored::Kept;
    }
    let body = crate::vault::redact(it.text.trim());
    let note = Note {
        title: it.title.to_string(),
        kind: it.kind,
        tags: it.tags.iter().map(|t| t.to_string()).collect(),
        source: format!("{src}:{h}"),
        confidence: Confidence::Stated,
        visibility: ex.map_or(it.visibility, |n| n.visibility),
        pinned: ex.is_none_or(|n| n.pinned),
        body: body.clone(),
        ..Default::default()
    };
    match b.write(&note) {
        Ok(_) => Mirrored::Written { redacted: body != it.text.trim() },
        Err(_) => Mirrored::Failed,
    }
}

/// The text a prompt carries for a field: its note, or (note missing, stale or refused) the
/// field itself; both with saved secrets redacted. None: empty, or unpinned by the user.
fn resolved(notes: &[(String, Note)], it: &Legacy) -> Option<String> {
    let h = hash(&it.text);
    let text = match notes.iter().find(|(r, _)| *r == it.rel()).map(|(_, n)| n) {
        Some(n) if source_hash(&n.source) == Some(h.as_str()) => n.pinned.then(|| crate::vault::redact(n.body.trim()))?,
        _ => crate::vault::redact(it.text.trim()),
    };
    (!text.trim().is_empty()).then_some(text)
}

/// Pinned notes that aren't a mirror, whole and redacted, until `budget` tokens are used.
/// Returns the sections and the titles of the notes left out for size.
fn extras(notes: &[(String, Note)], mirrors: &[String], used: usize, budget: usize, central: bool, only_rules: bool) -> (Vec<(String, String)>, Vec<String>) {
    let mut pick: Vec<&Note> = notes.iter().filter(|(r, n)| n.pinned && !mirrors.contains(r) && (!only_rules || n.kind == Kind::Rule)).map(|(_, n)| n).collect();
    pick.sort_by(|a, b| a.kind.folder().cmp(b.kind.folder()).then(a.title.cmp(&b.title)));
    let (mut used, mut over, mut out) = (used, Vec::new(), Vec::new());
    for n in pick {
        let body = crate::vault::redact(n.body.trim());
        let title = crate::vault::redact(&n.title);
        let head = format!("Brain note{}: {title} ({})", if central { " (every workspace)" } else { "" }, n.kind.name());
        let t = tokens(&head) + tokens(&body);
        if used + t > budget {
            over.push(title);
            continue;
        }
        used += t;
        out.push((head, body));
    }
    (out, over)
}

impl App {
    /// The workspace's Brain, if it has one or has old notes to mirror: a workspace with
    /// neither gets no folder made just because a prompt was built, and a deleted folder
    /// is never made again.
    fn brain_ws(&self, ws: &str) -> Option<Brain> {
        if !std::path::Path::new(ws).is_dir() {
            return None;
        }
        let has = std::path::Path::new(ws).join(".orchestrator/brain/BRAIN.md").exists();
        if !has && self.legacy_ws(ws).iter().all(|i| i.text.trim().is_empty()) {
            return None;
        }
        Brain::open(&Scope::Workspace(std::path::PathBuf::from(ws))).ok()
    }

    fn brain_central(&self) -> Option<Brain> {
        Brain::open(&Scope::Central(self.paths.data_dir.clone())).ok()
    }

    /// The workspace's old fields, one per mirror note.
    fn legacy_ws(&self, ws: &str) -> Vec<Legacy> {
        let st = self.store.lock().unwrap();
        let n = st.notes(ws).cloned().unwrap_or_default();
        let mk = |title, kind, head: &str, text: String| Legacy { title, kind, tags: &[], visibility: Visibility::Orchestrator, text, head: Some(head.to_string()), cmd_head: None };
        vec![
            mk("Project brief", Kind::Fact, "Project brief (saved with save_project_notes)", n.brief),
            mk("Project rules", Kind::Rule, "Project rules (every thread follows these)", n.rules),
            mk("Tuning notes", Kind::HowTo, "Your tuning notes (model/effort lessons for this project)", n.tuning),
            mk("Project lessons", Kind::Gotcha, "Lessons for this project (save_lessons project_lessons)", n.lessons),
        ]
    }

    /// The shared lists, with the heading each audience sees them under. For an
    /// orchestrator the workspace's type and lesson scope decide which are in its prompt.
    fn legacy_central(&self, ws: &str) -> Vec<Legacy> {
        let st = self.store.lock().unwrap();
        let business = st.notes(ws).is_some_and(|n| n.kind == "business");
        let scope = st.notes(ws).map(|n| n.lesson_scope.clone()).unwrap_or_default();
        let user_head = if business && !st.lessons_scoped {
            "Lessons about this user (every workspace; save_lessons lessons). Not sorted yet: some are about \
development work (models and reviews, QA, deploys, git, worktrees); those don't apply in this business workspace"
        } else {
            "Lessons about this user (every workspace; save_lessons lessons)"
        };
        vec![
            Legacy { title: "Lessons about the user", kind: Kind::Fact, tags: &[], visibility: Visibility::Orchestrator, text: st.lessons.clone(),
                head: (scope != "none").then(|| user_head.to_string()),
                cmd_head: Some("Lessons about this user (every workspace: carry the ones that apply into every brief)") },
            Legacy { title: "Dev lessons", kind: Kind::Gotcha, tags: &["dev"], visibility: Visibility::Shared, text: st.dev_lessons.clone(),
                head: (scope.is_empty() && !business).then(|| "Lessons for development work (development workspaces only; save_lessons dev_lessons)".to_string()),
                cmd_head: Some("Lessons for development work (carry into briefs for development workspaces only)") },
            Legacy { title: "Business lessons", kind: Kind::Gotcha, tags: &["business"], visibility: Visibility::Shared, text: st.business_lessons.clone(),
                head: (scope.is_empty() && business).then(|| "Lessons for business work (business workspaces only; save_lessons business_lessons)".to_string()),
                cmd_head: Some("Lessons for business work (carry into briefs for business workspaces only)") },
        ]
    }

    /// Bring the mirror notes up to date with their fields (all of one scope).
    fn mirror_scope(&self, b: &Brain, items: &[Legacy], src: &str, force: bool) -> Vec<(&'static str, Mirrored)> {
        let notes = b.list();
        items.iter().map(|it| (it.title, mirror(b, &notes, it, src, force))).collect()
    }

    /// The note half of a dual-write: after a wrapper saved the field(s), write the notes.
    /// Best effort; a note that can't be written leaves injection on the field.
    pub(super) fn brain_dual_write(&self, ws: Option<&str>, central: bool) {
        if let Some(ws) = ws {
            if let Some(b) = self.brain_ws(ws) {
                self.mirror_scope(&b, &self.legacy_ws(ws), "wrapper", false);
            }
        }
        if central {
            if let Some(b) = self.brain_central() {
                self.mirror_scope(&b, &self.legacy_central(ws.unwrap_or("")), "wrapper", false);
            }
        }
    }

    /// First start with the Brain: one pinned note per non-empty old field, in every known
    /// workspace and in the central Brain. Idempotent (`brain_migrated`); never deletes or
    /// changes a field. A saved secret in a field is written redacted, and the user gets a
    /// heads-up (the field keeps its text).
    pub fn brain_migrate(&self) {
        let (wss, ws0) = {
            let st = self.store.lock().unwrap();
            if st.brain_migrated != 0 {
                return;
            }
            (st.projects.keys().cloned().collect::<Vec<_>>(), st.workspace.clone())
        };
        let mut hits: Vec<(String, &'static str)> = Vec::new();
        for ws in &wss {
            if let Some(b) = self.brain_ws(ws) {
                for (t, m) in self.mirror_scope(&b, &self.legacy_ws(ws), "import", true) {
                    if matches!(m, Mirrored::Written { redacted: true }) {
                        hits.push((ws.clone(), t));
                    }
                }
            }
        }
        if let Some(b) = self.brain_central() {
            for (t, m) in self.mirror_scope(&b, &self.legacy_central(&ws0), "import", true) {
                if matches!(m, Mirrored::Written { redacted: true }) {
                    hits.push((ws0.clone(), t));
                }
            }
        }
        {
            let mut st = self.store.lock().unwrap();
            st.brain_migrated = 1;
            st.save();
        }
        for (ws, title) in hits {
            self.need_add(crate::needs::Need {
                workspace: ws,
                kind: "heads_up".into(),
                title: format!("A saved secret was in your notes: {title}"),
                tldr: "A note held a saved secret. The Brain copy has it redacted; the old text is unchanged.".into(),
                details: format!("The note \"{title}\" contained a value saved in the vault. The Brain's note shows [secret:NAME] instead. The old field in the app still has the original text; remove the secret there when you can."),
                priority: "today".into(),
                ..Default::default()
            });
        }
    }

    /// Everything the Brain adds to a prompt for `ws` (the Command chat when `ws` is its
    /// home): the old fields as pinned notes under today's headings, other pinned notes
    /// within the budget, and one line on the tools. Falls back to the fields when a
    /// Brain folder can't be opened.
    pub(super) fn brain_build(&self, ws: &str) -> Built {
        let command = self.is_command_ws(ws);
        let central_items = self.legacy_central(ws);
        let ws_items = if command { Vec::new() } else { self.legacy_ws(ws) };
        let (bw, bc) = (if command { None } else { self.brain_ws(ws) }, self.brain_central());
        let (mut notes_w, mut notes_c) = (Vec::new(), Vec::new());
        if let Some(b) = &bw {
            self.mirror_scope(b, &ws_items, "wrapper", false);
            notes_w = b.list();
        }
        if let Some(b) = &bc {
            self.mirror_scope(b, &central_items, "wrapper", false);
            notes_c = b.list();
        }
        let head = |it: &Legacy| if command { it.cmd_head.map(str::to_string) } else { it.head.clone() };
        let mut sections: Vec<(String, String)> = Vec::new();
        let section = |it: &Legacy, notes: &[(String, Note)], out: &mut Vec<(String, String)>| {
            if let (Some(h), Some(t)) = (head(it), resolved(notes, it)) {
                out.push((h, t));
            }
        };
        // Today's order: brief, rules, tuning, the shared lists, this project's lessons.
        for it in ws_items.iter().filter(|i| i.title != "Project lessons") {
            section(it, &notes_w, &mut sections);
        }
        for it in &central_items {
            section(it, &notes_c, &mut sections);
        }
        for it in ws_items.iter().filter(|i| i.title == "Project lessons") {
            section(it, &notes_w, &mut sections);
        }
        let used = |items: &[Legacy], notes: &[(String, Note)]| -> usize {
            items.iter().filter_map(|i| resolved(notes, i)).map(|t| tokens(&t)).sum()
        };
        let mirrors = |items: &[Legacy]| items.iter().map(Legacy::rel).collect::<Vec<_>>();
        // The old fields have their own character caps; the budget is for the other notes.
        let (xw, over_ws) = extras(&notes_w, &mirrors(&ws_items), used(&ws_items, &notes_w), brain::CORE_TOKENS_WS, false, false);
        let (xc, over_central) = extras(&notes_c, &mirrors(&central_items), used(&central_items, &notes_c), brain::CORE_TOKENS_CENTRAL, true, false);
        sections.extend(xw);
        sections.extend(xc);
        let mut idx = String::new();
        for (b, notes, items, label) in [(&bw, &notes_w, &ws_items, "This project's notes"), (&bc, &notes_c, &central_items, "Shared notes")] {
            if let Some(b) = b {
                if notes.iter().any(|(r, _)| !mirrors(items).contains(r)) {
                    idx += &format!("{label}:\n{}", b.index_slice(brain::INDEX_TOKENS));
                }
            }
        }
        if bw.is_some() || bc.is_some() {
            let line = if command { TOOLS_LINE_CENTRAL } else { TOOLS_LINE };
            sections.push(("Brain (saved notes)".to_string(), format!("{line}\n{idx}").trim_end().to_string()));
        }
        Built { sections, over_ws, over_central }
    }

    /// Titles of the pinned notes left out of the prompt for size, as (workspace, central).
    pub fn brain_over(&self, ws: &str) -> (Vec<String>, Vec<String>) {
        let b = self.brain_build(ws);
        (b.over_ws, b.over_central)
    }

    /// Over-budget pinned notes: one tidy report and one heads-up for the user per distinct
    /// over-budget state (the titles left out plus the budget). Turns that find the same state
    /// do nothing, so a declined or empty tidy can't start a report every 30 s; a state that
    /// ends is forgotten, so a later one reports again.
    pub(super) fn brain_over_check(&self, ws: &str) {
        let (w, c) = self.brain_over(ws);
        for (key, left, budget, label) in [
            (format!("ws:{ws}"), w, brain::CORE_TOKENS_WS, "workspace"),
            ("central".to_string(), c, brain::CORE_TOKENS_CENTRAL, "central"),
        ] {
            let state = (!left.is_empty()).then(|| hash(&format!("{budget}\n{}", left.join("\n"))));
            let new = {
                let mut st = self.store.lock().unwrap();
                let seen = st.brain_over_seen.get(&key).cloned();
                match state {
                    None if seen.is_some() => {
                        st.brain_over_seen.remove(&key);
                        st.save();
                        false
                    }
                    Some(h) if seen.as_ref() != Some(&h) => {
                        st.brain_over_seen.insert(key.clone(), h);
                        st.brain_tidy_due.insert(key.clone());
                        st.save();
                        true
                    }
                    _ => false,
                }
            };
            if new {
                let n = left.len();
                self.need_add(crate::needs::Need {
                    workspace: ws.to_string(), kind: "heads_up".into(),
                    title: format!("{n} pinned {label} note(s) left out of the prompt"),
                    tldr: format!("Pinned notes over the {budget}-token budget are left out of the agent's prompt; tidy or unpin some"),
                    details: format!("Left out: {}. Tidy them in the Brain tab or unpin some.", left.join(", ")),
                    priority: "week".into(), source: "app".into(), ..Default::default()
                });
            }
        }
    }

    /// The project rules a thread's prompt carries: the rules note, plus any other pinned
    /// note of type rule. Empty = none.
    pub(super) fn brain_rules(&self, ws: &str) -> String {
        let items = self.legacy_ws(ws);
        let Some(b) = self.brain_ws(ws) else {
            return items.iter().find(|i| i.title == "Project rules").map(|i| crate::vault::redact(i.text.trim())).unwrap_or_default();
        };
        self.mirror_scope(&b, &items, "wrapper", false);
        let notes = b.list();
        let mut out = items.iter().find(|i| i.title == "Project rules").and_then(|i| resolved(&notes, i)).unwrap_or_default();
        let mirrors: Vec<String> = items.iter().map(Legacy::rel).collect();
        let (more, _) = extras(&notes, &mirrors, tokens(&out), brain::CORE_TOKENS_WS, false, true);
        for (head, body) in more {
            let title = head.splitn(2, ": ").nth(1).unwrap_or(&head).to_string();
            if !out.is_empty() {
                out += "\n\n";
            }
            out += &format!("{title}\n{body}");
        }
        out
    }
}
