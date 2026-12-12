//! Brain v2, the prompt side: what the orchestrator's, the Command chat's and a thread's
//! prompts carry from the notes. The notes are the truth (`brain_convert`); a row that isn't
//! converted yet (or is blocked) still reaches the prompt from its field, so nothing is lost.
//!
//! Injection feeds `notes_sections` / `project_rules`, which the 0.8.3 prompt-stability code
//! compares per section (`prompt_for_turn`): a note change reaches a running session once, as
//! `[notes updated]` (threads: `[rules updated]`), and never rewrites its system prompt.
//!
//! Invariant F: every lesson a prompt may see is in it, in full, on every turn. Lessons are
//! outside every budget; past `LESSON_TOKENS` the user only gets a heads-up.

use super::brain_convert::{hash, is_converted, row, Convertible, CONVERTIBLE};
use super::brain_policy::{shared_rules, SHARED_RULE_TOKENS};
use super::*;
use crate::brain::{self, Audience, Brain, Note, Scope};

/// What a prompt gets: its sections and whether a scope's pinned notes outgrew the budget.
pub(super) struct Built {
    pub sections: Vec<(String, String)>,
    /// Titles of the pinned notes left out for size, per scope.
    pub over_ws: Vec<String>,
    pub over_central: Vec<String>,
    /// Tokens of the lessons in the prompt (all of them, always).
    pub lesson_tokens: usize,
}

const TOOLS_LINE: &str = "More notes are saved than the ones above. brain_search finds them, brain_read opens one, \
brain_write saves one (scope ws or central; pin only what every turn needs).";
const TOOLS_LINE_CENTRAL: &str = "More notes are saved than the ones above. brain_search finds them, brain_read opens one, \
brain_write saves one (central notes only; pin only what every turn needs).";

/// Lowercase words, punctuation dropped (to compare a title with the start of a body).
fn norm(s: &str) -> String {
    s.chars().map(|c| if c.is_alphanumeric() { c.to_ascii_lowercase() } else { ' ' }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The gists the user approved for one Brain (D18), by note path.
type Gists = std::collections::BTreeMap<String, crate::store::ApprovedGist>;

/// One lesson as its prompt line: the whole note, never cut or shortened. The title leads
/// unless the body already starts with it. A lesson the user approved a gist for (D18, the app
/// store only; a `gist:` field in the note is never read) renders as title, gist and path while
/// its body is unchanged since the approval; a pinned or safety lesson always renders in full.
fn lesson_line(rel: &str, n: &Note, gists: Option<&Gists>) -> String {
    let title = crate::vault::redact(n.title.trim());
    let gist = gists.and_then(|g| g.get(rel)).filter(|g| g.body_hash == crate::phone::sha256_hex(&n.body))
        .filter(|g| !n.pinned && !crate::brain_tidy::has_rule_word(&format!("{}\n{}", n.title, n.body)) && crate::brain_tidy::check_gist(&g.gist).is_ok());
    if let Some(g) = gist {
        return format!("- {title}: {} [{rel}]", crate::vault::redact(&g.gist));
    }
    let body = crate::vault::redact(n.body.trim());
    let text = if norm(&body).starts_with(&norm(&title)) { body } else { format!("{title}: {body}") };
    format!("- {}", text.replace('\n', "\n  "))
}

/// A List row's section text: the field while the row isn't converted, then every note the
/// row owns, pinned first, then in stored order. Everything visible renders; nothing counts.
fn list_text(c: &Convertible, converted: bool, field: &str, notes: &[(String, Note)], gists: Option<&Gists>) -> String {
    let mut out: Vec<String> = Vec::new();
    if !converted && !field.trim().is_empty() {
        out.push(crate::vault::redact(field.trim()));
    }
    let own: Vec<&(String, Note)> = notes.iter().filter(|(_, n)| c.owns(n)).collect();
    out.extend(own.iter().filter(|(_, n)| n.pinned).chain(own.iter().filter(|(_, n)| !n.pinned)).map(|(r, n)| lesson_line(r, n, gists)));
    out.join("\n")
}

/// A Whole row's text: its note (when converted; only while pinned) or else its field.
fn whole_text(c: &Convertible, converted: bool, field: &str, notes: &[(String, Note)]) -> Option<String> {
    let text = if converted {
        let n = notes.iter().find(|(r, _)| *r == c.rel()).map(|(_, n)| n)?;
        n.pinned.then(|| crate::vault::redact(n.body.trim()))?
    } else {
        crate::vault::redact(field.trim())
    };
    (!text.trim().is_empty()).then_some(text)
}

/// Every pinned note `budget` charged, other than a workspace's Whole ones (rendered in their
/// own sections): the ones within the budget, then the ones past it. None is ever left out
/// (user decision 12-12: no ceiling); the budget only flags notes for a tidy. Central has no
/// Whole rows: a central note at such a path is shown here.
fn extras(notes: &[(String, Note)], bud: &brain::Budget, central: bool) -> Vec<(String, String)> {
    bud.kept.iter().chain(&bud.over).filter(|r| central || !brain::is_whole(r)).filter_map(|r| notes.iter().find(|(x, _)| x == r)).map(|(_, n)| {
        let head = format!("Brain note{}: {} ({})", if central { " (every workspace)" } else { "" }, crate::vault::redact(&n.title), n.kind.name());
        (head, crate::vault::redact(n.body.trim()))
    }).collect()
}

fn titles(notes: &[(String, Note)], rels: &[String]) -> Vec<String> {
    rels.iter().filter_map(|r| notes.iter().find(|(x, _)| x == r)).map(|(_, n)| crate::vault::redact(&n.title)).collect()
}

impl App {
    /// The workspace's Brain, if it has one or has old fields to convert: a workspace with
    /// neither gets no folder made just because a prompt was built, and a deleted folder is
    /// never made again.
    pub(super) fn brain_ws(&self, ws: &str) -> Option<Brain> {
        if !std::path::Path::new(ws).is_dir() {
            return None;
        }
        let has = std::path::Path::new(ws).join(".orchestrator/brain/BRAIN.md").exists();
        if !has && CONVERTIBLE.iter().filter(|c| !c.central).all(|c| self.conv_text(c, ws).trim().is_empty()) {
            return None;
        }
        Brain::open(&Scope::Workspace(std::path::PathBuf::from(ws))).ok()
    }

    pub(super) fn brain_central(&self) -> Option<Brain> {
        Brain::open(&Scope::Central(self.paths.data_dir.clone())).ok()
    }

    /// The central Brain only if it exists already (a pass with nothing to write makes none).
    pub(super) fn brain_central_existing(&self) -> Option<Brain> {
        self.paths.data_dir.join("brain/BRAIN.md").exists().then(|| self.brain_central()).flatten()
    }

    /// The central lesson rows with the heading each audience sees them under (None: not in
    /// this prompt). For an orchestrator the workspace's type and lesson scope decide.
    fn lesson_heads(&self, ws: &str, command: bool) -> Vec<(&'static Convertible, Option<String>)> {
        let st = self.store.lock().unwrap();
        let business = st.notes(ws).is_some_and(|n| n.kind == "business");
        let scope = st.notes(ws).map(|n| n.lesson_scope.clone()).unwrap_or_default();
        let user_head = if business && !st.lessons_scoped && !is_converted(&st, row("lessons"), "") {
            "Lessons about this user (every workspace; brain_write tag lesson-user). Not sorted yet: some are about \
development work (models and reviews, QA, deploys, git, worktrees); those don't apply in this business workspace"
        } else {
            "Lessons about this user (every workspace; brain_write tag lesson-user)"
        };
        let pick = |cmd: &str, orch: Option<&str>| if command { Some(cmd.to_string()) } else { orch.map(str::to_string) };
        vec![
            (row("lessons"), pick("Lessons about this user (every workspace: carry the ones that apply into every brief)", (scope != "none").then_some(user_head))),
            (row("dev_lessons"), pick("Lessons for development work (carry into briefs for development workspaces only)",
                (scope.is_empty() && !business).then_some("Lessons for development work (development workspaces only; brain_write tag lesson-dev)"))),
            (row("business_lessons"), pick("Lessons for business work (carry into briefs for business workspaces only)",
                (scope.is_empty() && business).then_some("Lessons for business work (business workspaces only; brain_write tag lesson-business)"))),
            (row("project_lessons"), (!command).then(|| "Lessons for this project (brain_write tag lesson-project)".to_string())),
        ]
    }

    /// Everything the Brain adds to a prompt for `ws` (the Command chat when `ws` is its home):
    /// the brief, rules and tuning notes, every visible lesson in full, the other pinned notes
    /// within the budget, and one line on the tools. Converts what changed first.
    pub(super) fn brain_build(&self, ws: &str) -> Built {
        let command = self.is_command_ws(ws);
        self.brain_convert((!command).then_some(ws));
        let (bw, bc) = (if command { None } else { self.brain_ws(ws) }, self.brain_central());
        let notes_w = bw.as_ref().map(Brain::list).unwrap_or_default();
        let notes_c = bc.as_ref().map(Brain::list).unwrap_or_default();
        let conv = |c: &Convertible| is_converted(&self.store.lock().unwrap(), c, ws);
        let mut sections: Vec<(String, String)> = Vec::new();
        if !command {
            for (field, head) in [("brief", "Project brief (saved with save_project_notes)"), ("rules", "Project rules (every thread follows these)"),
                ("tuning", "Your tuning notes (model/effort lessons for this project)")] {
                let c = row(field);
                if let Some(t) = whole_text(c, conv(c), &self.conv_text(c, ws), &notes_w) {
                    sections.push((head.to_string(), t));
                }
            }
        }
        let mut lesson_tokens = 0;
        for (c, head) in self.lesson_heads(ws, command) {
            let Some(head) = head else { continue };
            let notes = if c.central { &notes_c } else { &notes_w };
            let gists = self.store.lock().unwrap().approved_gists.get(&crate::store::gist_key(c.central, ws)).cloned();
            let t = list_text(c, conv(c), &self.conv_text(c, ws), notes, gists.as_ref());
            if !t.trim().is_empty() {
                lesson_tokens += brain::tokens(&t);
                sections.push((head, t));
            }
        }
        let bud_w = brain::budget(&notes_w, Audience::Orchestrator, brain::CORE_TOKENS_WS, false);
        let bud_c = brain::budget(&notes_c, Audience::Orchestrator, brain::CORE_TOKENS_CENTRAL, true);
        sections.extend(extras(&notes_w, &bud_w, false));
        sections.extend(extras(&notes_c, &bud_c, true));
        // The index lists what the prompt doesn't already carry whole. The brief, rules and
        // tuning paths are carried whole only from the workspace's Brain; in the central Brain
        // a note there is an ordinary note.
        let in_prompt = |central: bool, r: &str, n: &Note| brain::is_lesson(n) || (!central && brain::is_whole(r)) || brain::is_mirror(r, n);
        let mut idx = String::new();
        for (b, notes, label, central) in [(&bw, &notes_w, "This project's notes", false), (&bc, &notes_c, "Shared notes", true)] {
            if let Some(b) = b {
                if notes.iter().any(|(r, n)| !in_prompt(central, r, n)) {
                    idx += &format!("{label}:\n{}", b.index_slice_where(brain::INDEX_TOKENS, &|r, n| !in_prompt(central, r, n)));
                }
            }
        }
        if bw.is_some() || bc.is_some() {
            let line = if command { TOOLS_LINE_CENTRAL } else { TOOLS_LINE };
            sections.push(("Brain (saved notes)".to_string(), format!("{line}\n{idx}").trim_end().to_string()));
        }
        Built { sections, over_ws: titles(&notes_w, &bud_w.over), over_central: titles(&notes_c, &bud_c.over), lesson_tokens }
    }

    /// One heads-up per new state, kept in `brain_over_seen[key]`: `state` None = the state
    /// ended (forgotten, so a later one reports again). True when `state` is new.
    fn over_state(&self, key: &str, state: Option<String>, tidy: bool) -> bool {
        let mut st = self.store.lock().unwrap();
        let seen = st.brain_over_seen.get(key).cloned();
        match state {
            None if seen.is_some() => {
                st.brain_over_seen.remove(key);
                st.save();
                false
            }
            Some(h) if seen.as_ref() != Some(&h) => {
                st.brain_over_seen.insert(key.to_string(), h);
                if tidy {
                    st.brain_tidy_due.insert(key.to_string());
                }
                st.save();
                true
            }
            _ => false,
        }
    }

    /// Over-budget pinned notes (still in the prompt in full): one tidy report and one heads-up
    /// for the user per distinct over-budget state (the titles past the budget plus the budget). Turns that find the same state
    /// do nothing, so a declined or empty tidy can't start a report every 30 s. Lessons past
    /// `LESSON_TOKENS`: one heads-up while it lasts (nothing is cut) that suggests merges and offers Compress lessons.
    pub(super) fn brain_over_check(&self, ws: &str) {
        let b = self.brain_build(ws);
        for (key, left, budget, label) in [
            (format!("ws:{ws}"), b.over_ws, brain::CORE_TOKENS_WS, "workspace"),
            ("central".to_string(), b.over_central, brain::CORE_TOKENS_CENTRAL, "central"),
        ] {
            let state = (!left.is_empty()).then(|| hash(&format!("{budget}\n{}", left.join("\n"))));
            if self.over_state(&key, state, true) {
                let n = left.len();
                self.need_add(crate::needs::Need {
                    workspace: ws.to_string(), kind: "heads_up".into(),
                    title: format!("{n} pinned {label} note(s) over the prompt budget"),
                    tldr: format!("Pinned notes past the {budget}-token budget are still in every prompt in full; tidy or unpin some to keep prompts smaller"),
                    details: format!("Past the budget: {}. Nothing was cut or hidden. Tidy them in the Brain tab or unpin some.", left.join(", ")),
                    priority: "week".into(), source: "app".into(), ..Default::default()
                });
            }
        }
        // Shared central rules: every thread carries all of them in full; past the size only a heads-up.
        let shared: usize = self.brain_central_existing().map(|b| shared_rules(&b.list())).unwrap_or_default()
            .iter().map(|(t, body)| brain::tokens(t) + 8 + brain::tokens(body)).sum();
        if self.over_state("shared-rules-over", (shared > SHARED_RULE_TOKENS).then(|| "over".to_string()), false) {
            self.need_add(crate::needs::Need {
                workspace: ws.to_string(), kind: "heads_up".into(),
                title: format!("Shared rules are about {shared} tokens of every thread's instructions"),
                tldr: format!("Every shared rule is still given to every thread in full; past {SHARED_RULE_TOKENS} tokens it's worth merging or unsharing some"),
                details: "Nothing was cut or hidden. Merge shared rule notes that say the same thing in the Brain tab, or unpin ones threads don't need.".into(),
                priority: "week".into(), source: "app".into(), ..Default::default()
            });
        }
        let key = format!("lessons-over:{}", crate::store::ws_key(ws));
        let over = b.lesson_tokens > brain::LESSON_TOKENS;
        if self.over_state(&key, over.then(|| "over".to_string()), false) {
            self.brain_lessons_over_card(ws, b.lesson_tokens);
        }
    }

    /// The project rules a thread's prompt carries: the rules note (or field while not
    /// converted), every other pinned rule note (past the budget too), and every pinned central rule
    /// marked shared, in full (D11; past `SHARED_RULE_TOKENS` only a heads-up). Empty = none.
    pub(super) fn brain_rules(&self, ws: &str) -> String {
        self.brain_convert(Some(ws));
        let c = row("rules");
        let converted = is_converted(&self.store.lock().unwrap(), c, ws);
        let field = self.conv_text(c, ws);
        let mut parts: Vec<String> = Vec::new();
        if let Some(b) = self.brain_ws(ws) {
            let notes = b.list();
            parts.extend(whole_text(c, converted, &field, &notes));
            let bud = brain::budget(&notes, Audience::Rules, brain::CORE_TOKENS_WS, false);
            for (head, body) in extras(&notes, &bud, false) {
                parts.push(format!("{}\n{body}", head.split_once(": ").map_or(head.as_str(), |(_, t)| t)));
            }
        } else if !field.trim().is_empty() {
            parts.push(crate::vault::redact(field.trim()));
        }
        let central = self.brain_central_existing().map(|b| b.list()).unwrap_or_default();
        parts.extend(shared_rules(&central).into_iter().map(|(t, body)| format!("{t} (every workspace)\n{body}")));
        parts.join("\n\n")
    }
}
