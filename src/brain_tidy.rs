//! Brain tidy, the pure half: the deterministic checks, the report the orchestrator gets, and
//! the proposal items the user ticks. No `App` here. Nothing in this file is applied by itself:
//! `apply_item` runs only from the window's approve (`app/brain_tidy_app.rs`), through
//! `Brain::write` / `set_pinned` / `archive`, so every Brain guard (secret check, path guard,
//! links) still applies.
//!
//! There is no read tracking in the Brain, so "stale" means: not pinned and not updated for
//! `STALE_DAYS` days.

use crate::brain::{self, Brain, Note, NOTE_MAX_CHARS};
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub const STALE_DAYS: i64 = 180;
/// Trigram overlap (Jaccard) at which two titles in one scope are near duplicates.
pub const NEAR_DUP: f32 = 0.6;
/// The same, between a workspace note and a central note.
pub const CROSS_DUP: f32 = 0.85;
pub const OPS: [&str; 5] = ["merge", "archive", "edit", "split", "unpin"];
/// What a Compress lessons run may propose (D18). `pin` is the app's own (the pin card, D5).
pub const COMPRESS_OPS: [&str; 4] = ["archive", "merge", "tighten", "gist"];
/// A gist: one line, at most this many characters.
pub const GIST_MAX: usize = 200;
/// Pin card candidates per card (D5).
pub const PIN_CARD_MAX: usize = 10;
/// Rule sentences longer than this don't split cleanly: the check refuses rather than guesses.
const RULE_SENTENCE_MAX: usize = 400;
/// The hard-rule words (D18), one list for the pin card's candidates and the compress checks:
/// whole words or phrases, case-insensitive.
pub const RULE_WORDS: [&str; 6] = ["never", "always", "must", "banned", "do not", "don't"];
pub const MAX_ITEMS: usize = 20;
const MAX_NOTES_PER_ITEM: usize = 8;
const MAX_PER_CHECK: usize = 25;
const MAX_REASON: usize = 300;

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub check: &'static str,
    /// Paths of this scope's notes involved.
    pub notes: Vec<String>,
    pub detail: String,
}

pub struct Input<'a> {
    pub notes: &'a [(String, Note)],
    /// The other Brain (central, when scanning a workspace); empty when none.
    pub other: &'a [(String, Note)],
    /// `YYYY-MM-DD`.
    pub today: &'a str,
    pub budget_tokens: usize,
    /// Scanning the central Brain (its brief/rules/tuning paths are ordinary notes there).
    pub central: bool,
}

/// Lowercase words with apostrophes kept (curly ones made straight), anything else a space.
fn rule_norm(s: &str) -> String {
    s.chars().map(|c| match c {
        '\u{2019}' | '\'' => '\'',
        c if c.is_alphanumeric() => c.to_lowercase().next().unwrap_or(c),
        _ => ' ',
    }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Does `text` hold a hard-rule word (`RULE_WORDS`, whole word or phrase)?
pub fn has_rule_word(text: &str) -> bool {
    let t = format!(" {} ", rule_norm(text));
    RULE_WORDS.iter().any(|w| t.contains(&format!(" {w} ")))
}

/// The sentences of `text` that hold a rule word, compared after case and whitespace
/// normalisation (a list bullet and the closing punctuation dropped). A sentence ends at a line
/// break or at `.`, `!`, `?` or `;` followed by a space or the end. None: a rule sentence too long
/// to be a clean sentence, so a caller refuses rather than guesses.
pub fn rule_sentences(text: &str) -> Option<Vec<String>> {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        let end = c == '\n' || (matches!(c, '.' | '!' | '?' | ';') && it.peek().is_none_or(|n| n.is_whitespace()));
        if c != '\n' {
            cur.push(c);
        }
        if end {
            parts.push(std::mem::take(&mut cur));
        }
    }
    parts.push(cur);
    let mut out = Vec::new();
    for p in parts {
        let s = p.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase().replace('\u{2019}', "'");
        let s = s.trim_start_matches(|c: char| c == '-' || c == '*' || c == '+' || c == ' ').trim_end_matches(['.', '!', '?', ';', ':', ' ']).to_string();
        if !has_rule_word(&s) {
            continue;
        }
        if s.chars().count() > RULE_SENTENCE_MAX {
            return None;
        }
        out.push(s);
    }
    Some(out)
}

/// A gist's format (D18): one line, 1 to `GIST_MAX` characters, no surrounding spaces, and
/// no front matter or markdown heading at the start.
pub fn check_gist(g: &str) -> Result<(), String> {
    if g.trim().is_empty() || g.trim() != g || g.contains(['\n', '\r']) || g.chars().count() > GIST_MAX {
        return Err(format!("a gist is one line of 1 to {GIST_MAX} characters"));
    }
    if g.starts_with('#') || g.starts_with("---") {
        return Err("a gist can't start with a heading or front matter".into());
    }
    Ok(())
}

fn days_between(from: &str, to: &str) -> Option<i64> {
    let p = |s: &str| chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").ok();
    Some((p(to)? - p(from)?).num_days())
}

fn trigrams(title: &str) -> BTreeSet<String> {
    let t: Vec<char> = format!("  {} ", title.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")).chars().collect();
    t.windows(3).map(|w| w.iter().collect()).collect()
}

fn similarity(a: &BTreeSet<String>, b: &BTreeSet<String>) -> f32 {
    let inter = a.intersection(b).count() as f32;
    let union = a.union(b).count() as f32;
    if union == 0.0 { 0.0 } else { inter / union }
}

fn resolves(notes: &[(String, Note)], link: &str) -> bool {
    notes.iter().any(|(r, n)| brain::names_note(r, n, link))
}

/// Every check, in a fixed order, at most `MAX_PER_CHECK` findings each.
pub fn scan(i: &Input) -> Vec<Finding> {
    let mut out: Vec<Finding> = Vec::new();
    let mut push = |check: &'static str, found: Vec<Finding>| out.extend(found.into_iter().take(MAX_PER_CHECK).map(|f| Finding { check, ..f }));
    let f = |notes: Vec<String>, detail: String| Finding { check: "", notes, detail };

    push("expired", i.notes.iter().filter(|(_, n)| n.expires.as_deref().and_then(|e| days_between(e, i.today)).is_some_and(|d| d > 0))
        .map(|(r, n)| f(vec![r.clone()], format!("expired on {}", n.expires.clone().unwrap_or_default()))).collect());

    push("stale", i.notes.iter().filter(|(_, n)| !n.pinned && days_between(&n.updated, i.today).is_some_and(|d| d >= STALE_DAYS))
        .map(|(r, n)| f(vec![r.clone()], format!("not updated since {}", n.updated))).collect());

    let linked: BTreeSet<String> = i.notes.iter().flat_map(|(_, n)| brain::wikilinks(&n.body).into_iter().chain(n.supersedes.iter().cloned())).collect();
    push("orphan", i.notes.iter().filter(|(r, n)| !n.pinned && !linked.iter().any(|l| brain::names_note(r, n, l)))
        .map(|(r, _)| f(vec![r.clone()], "no note links to it and it isn't pinned".into())).collect());

    let mut broken = Vec::new();
    for (r, n) in i.notes {
        for l in brain::wikilinks(&n.body).into_iter().chain(n.supersedes.iter().cloned()) {
            if !resolves(i.notes, &l) {
                broken.push(f(vec![r.clone()], format!("links to [[{l}]], which doesn't exist")));
            }
        }
    }
    push("broken_link", broken);

    let tri: Vec<BTreeSet<String>> = i.notes.iter().map(|(_, n)| trigrams(&n.title)).collect();
    let mut dups = Vec::new();
    for a in 0..i.notes.len() {
        for b in a + 1..i.notes.len() {
            let s = similarity(&tri[a], &tri[b]);
            if s >= NEAR_DUP {
                dups.push(f(vec![i.notes[a].0.clone(), i.notes[b].0.clone()], format!("titles {:?} and {:?} are {:.0}% alike", i.notes[a].1.title, i.notes[b].1.title, s * 100.0)));
            }
        }
    }
    push("near_duplicate", dups);

    let mut cross = Vec::new();
    for (r, n) in i.notes {
        let t = trigrams(&n.title);
        if let Some((_, o)) = i.other.iter().find(|(_, o)| o.title.to_lowercase() == n.title.to_lowercase() || similarity(&t, &trigrams(&o.title)) >= CROSS_DUP) {
            cross.push(f(vec![r.clone()], format!("the other Brain has {:?} too", o.title)));
        }
    }
    push("cross_scope_duplicate", cross);

    let b = brain::budget(i.notes, brain::Audience::Orchestrator, i.budget_tokens, i.central);
    if !b.over.is_empty() {
        push("over_budget", vec![f(b.kept.iter().chain(&b.over).cloned().collect(),
            format!("pinned notes need about {} tokens; the budget is {}. Unpin, archive or shorten some", b.need, i.budget_tokens))]);
    }
    out
}

/// Title overlap at or over which two lessons are suggested for a merge (D4's card; it only
/// suggests).
pub const MERGE_HINT: f32 = 0.4;

/// Lesson pairs whose titles look alike, most alike first: (path, path).
pub fn merge_suggestions(lessons: &[(String, Note)]) -> Vec<(String, String)> {
    let tri: Vec<BTreeSet<String>> = lessons.iter().map(|(_, n)| trigrams(&n.title)).collect();
    let mut pairs: Vec<(f32, String, String)> = Vec::new();
    for a in 0..lessons.len() {
        for b in a + 1..lessons.len() {
            let s = similarity(&tri[a], &tri[b]);
            if s >= MERGE_HINT {
                pairs.push((s, lessons[a].0.clone(), lessons[b].0.clone()));
            }
        }
    }
    pairs.sort_by(|x, y| y.0.total_cmp(&x.0));
    pairs.into_iter().map(|(_, a, b)| (a, b)).collect()
}

/// The deterministic report sent to the orchestrator (no note bodies, only paths and facts).
pub fn report(label: &str, scope_arg: &str, found: &[Finding]) -> String {
    let mut o = format!("[Automatic note from the Orchestrator app, not from the user.] Brain tidy report for {label}. {} finding(s):\n", found.len());
    for f in found {
        o += &format!("- {}: {} ({})\n", f.check, f.notes.join(", "), f.detail);
    }
    o += &format!("\nLook at the notes (brain_read) and, if a change is worth the user's time, call brain_tidy_propose with scope \"{scope_arg}\" and items \
[{{op: merge|archive|edit|split|unpin, notes: [paths], new_body?, parts?: [{{title, body}}] (split), reason}}]. \
The user ticks what to apply in the window; nothing changes until they do, and items they decline are not proposed again. \
Don't propose what you aren't sure about. If nothing is worth proposing, do nothing.");
    o
}

// ---------------------------------------------------------------- items

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Part {
    pub title: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Item {
    pub op: String,
    pub notes: Vec<String>,
    pub new_body: Option<String>,
    pub parts: Vec<Part>,
    pub reason: String,
}

impl Item {
    /// sha256 of op + notes + new_body (and a split's parts, which are part of what the user
    /// approves). The same hash names the item when it is ticked or rejected.
    pub fn hash(&self) -> String {
        let mut s = format!("{}\0{}\0{}", self.op, self.notes.join("\0"), self.new_body.as_deref().unwrap_or(""));
        for p in &self.parts {
            s += &format!("\0{}\0{}", p.title, p.body);
        }
        crate::phone::sha256_hex(&s)
    }
}

fn str_of<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// The items of a proposal, checked for shape only (not against the Brain). `ops`: what this
/// proposer may propose (`OPS` for the orchestrator's tidy, `COMPRESS_OPS` for a compress run).
pub fn parse_items(v: &Value, ops: &[&str]) -> Result<Vec<Item>, String> {
    let arr = v.as_array().filter(|a| !a.is_empty()).ok_or("items must be a non-empty list")?;
    if arr.len() > MAX_ITEMS {
        return Err(format!("at most {MAX_ITEMS} items per proposal"));
    }
    arr.iter().enumerate().map(|(n, it)| {
        let at = |e: &str| format!("item {}: {e}", n + 1);
        let op = str_of(it, "op").ok_or_else(|| at("op is required"))?.to_string();
        if !ops.contains(&op.as_str()) {
            return Err(at(&format!("op must be one of {}", ops.join(", "))));
        }
        let notes: Vec<String> = it.get("notes").and_then(Value::as_array).ok_or_else(|| at("notes must be a list of note paths"))?
            .iter().map(|x| x.as_str().map(str::to_string).ok_or_else(|| at("notes must be strings"))).collect::<Result<_, _>>()?;
        let parts: Vec<Part> = match it.get("parts") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(a)) => a.iter().map(|p| match (str_of(p, "title"), str_of(p, "body")) {
                (Some(t), Some(b)) if !t.trim().is_empty() => Ok(Part { title: t.trim().to_string(), body: b.to_string() }),
                _ => Err(at("each part needs a title and a body")),
            }).collect::<Result<_, _>>()?,
            _ => return Err(at("parts must be a list")),
        };
        let item = Item { op, notes, new_body: str_of(it, "new_body").map(str::to_string), parts, reason: str_of(it, "reason").unwrap_or("").trim().to_string() };
        item.check_shape().map_err(|e| at(&e))?;
        Ok(item)
    }).collect()
}

impl Item {
    fn check_shape(&self) -> Result<(), String> {
        if self.reason.is_empty() || self.reason.chars().count() > MAX_REASON {
            return Err(format!("give a reason of 1 to {MAX_REASON} characters"));
        }
        if self.notes.is_empty() || self.notes.len() > MAX_NOTES_PER_ITEM {
            return Err(format!("notes must list 1 to {MAX_NOTES_PER_ITEM} notes"));
        }
        let uniq: BTreeSet<&String> = self.notes.iter().collect();
        if uniq.len() != self.notes.len() {
            return Err("a note is listed twice".into());
        }
        let (n, body) = (self.notes.len(), self.new_body.is_some());
        let ok = match self.op.as_str() {
            "merge" => n >= 2 && body && self.parts.is_empty(),
            "edit" | "tighten" | "gist" => n == 1 && body && self.parts.is_empty(),
            "split" => n == 1 && body && !self.parts.is_empty(),
            _ => !body && self.parts.is_empty() && (self.op == "archive" || n == 1),
        };
        if !ok {
            return Err(format!("a {} needs: {}", self.op, match self.op.as_str() {
                "merge" => "2 or more notes and new_body (the merged text)",
                "edit" | "tighten" => "one note and new_body",
                "gist" => "one note and new_body (the gist)",
                "split" => "one note, new_body (what stays in it) and parts [{title, body}]",
                "archive" => "notes only (no new_body)",
                _ => "one note only",
            }));
        }
        for t in self.new_body.iter().chain(self.parts.iter().map(|p| &p.body)) {
            if t.chars().count() > NOTE_MAX_CHARS {
                return Err(format!("a body is over {NOTE_MAX_CHARS} characters; split it"));
            }
            if let Some(w) = brain::secret_like(t) {
                return Err(format!("refused: the text looks like a secret ({w})"));
            }
        }
        if let Some(p) = self.parts.iter().find(|p| brain::secret_like(&p.title).is_some()) {
            return Err(format!("refused: the title {:?} looks like a secret", p.title));
        }
        if self.op == "gist" {
            check_gist(self.new_body.as_deref().unwrap_or(""))?;
        }
        Ok(())
    }

    /// The compress checks (D18), fail-closed, run at propose and again at apply against the
    /// notes as they are then: compress changes lessons only; a `tighten` or `merge` keeps every
    /// rule sentence of the originals; a pinned or safety lesson is never gisted or archived.
    pub fn compress_check(&self, all: &[(String, Note)]) -> Result<(), String> {
        if !COMPRESS_OPS.contains(&self.op.as_str()) {
            return Err(format!("a compress proposes only {}", COMPRESS_OPS.join(", ")));
        }
        let notes: Vec<(&String, &Note)> = self.notes.iter()
            .map(|r| all.iter().find(|(x, _)| x == r).map(|(x, n)| (x, n)).ok_or(format!("no note at {r:?}")))
            .collect::<Result<_, _>>()?;
        if let Some((r, _)) = notes.iter().find(|(_, n)| !brain::is_lesson(n)) {
            return Err(format!("{r} isn't a lesson; compress changes lessons only"));
        }
        match self.op.as_str() {
            "gist" | "archive" => {
                if let Some((r, n)) = notes.iter().find(|(_, n)| n.pinned || has_rule_word(&format!("{}\n{}", n.title, n.body))) {
                    return Err(format!("{r} is {}; it is never gisted or archived", if n.pinned { "pinned" } else { "a safety lesson (it has a rule word)" }));
                }
            }
            _ => {
                let unclean = || "the text can't be split into sentences cleanly, so the rule check can't be sure; nothing proposed".to_string();
                let new = rule_sentences(self.new_body.as_deref().unwrap_or("")).ok_or_else(unclean)?;
                for (i, (r, n)) in notes.iter().enumerate() {
                    // The first note keeps its title; the others' titles are merged away.
                    let old = if i == 0 { n.body.clone() } else { format!("{}\n{}", n.title, n.body) };
                    for s in rule_sentences(&old).ok_or_else(unclean)? {
                        if !new.contains(&s) {
                            return Err(format!("the new text drops a rule sentence of {r}: {s:?}"));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// The Brain-dependent check at propose time: every note exists, and `unpin` is of a pinned one.
    pub fn check_against(&self, all: &[(String, Note)]) -> Result<(), String> {
        for r in &self.notes {
            if !all.iter().any(|(x, _)| x == r) {
                return Err(format!("no note at {r:?} (use the paths from the report or brain_search)"));
            }
        }
        if self.op == "unpin" && !all.iter().any(|(x, n)| *x == self.notes[0] && n.pinned) {
            return Err(format!("{} isn't pinned", self.notes[0]));
        }
        if self.op == "pin" && all.iter().any(|(x, n)| *x == self.notes[0] && n.pinned) {
            return Err(format!("{} is already pinned", self.notes[0]));
        }
        Ok(())
    }

    /// What each note's body hashes to now (the apply refuses a note changed since).
    pub fn bases(&self, all: &[(String, Note)]) -> Vec<String> {
        self.notes.iter().map(|r| all.iter().find(|(x, _)| x == r).map(|(_, n)| crate::phone::sha256_hex(&n.body)).unwrap_or_default()).collect()
    }
}

/// The proposal's items as stored in the Needs-you entry: the diff the card shows.
pub fn items_json(items: &[Item], all: &[(String, Note)]) -> Value {
    json!(items.iter().map(|it| json!({
        "hash": it.hash(), "op": it.op, "notes": it.notes, "reason": it.reason,
        "new_body": it.new_body, "parts": it.parts.iter().map(|p| json!({"title": p.title, "body": p.body})).collect::<Vec<_>>(),
        "base": it.bases(all),
        "keeps_pinned": it.op == "merge" && it.notes.iter().any(|r| all.iter().any(|(x, n)| x == r && n.pinned)),
        "old": it.notes.iter().map(|r| {
            let n = all.iter().find(|(x, _)| x == r).map(|(_, n)| n);
            json!({"rel": r, "title": n.map(|n| n.title.as_str()).unwrap_or(""), "body": n.map(|n| n.body.as_str()).unwrap_or("")})
        }).collect::<Vec<_>>(),
    })).collect::<Vec<_>>())
}

fn shown(s: &str) -> String {
    crate::vault::redact_clip(s, crate::vault::Shape::AsIs, crate::vault::Cut::Chars(NOTE_MAX_CHARS)).0
}

/// What lists carry (needs_json, state, v1): ids, ops, paths, titles and hashes. No note text.
pub fn view_json(stored: &Value) -> Value {
    if stored.is_null() {
        return Value::Null;
    }
    let undo = stored["applied"].as_array().is_some_and(|a| a.iter().any(|x| x["undone"] != json!(true)));
    json!({"key": stored["key"], "scope": stored["scope"], "compress": stored["compress"] == json!(true),
        "lessons_over": stored["lessons_over"] == json!(true), "undo": undo, "items": stored["items"].as_array().map(|a| a.iter().map(|i| json!({
        "hash": i["hash"], "op": i["op"], "notes": i["notes"],
        "titles": i["old"].as_array().map(|o| o.iter().map(|n| json!(shown(n["title"].as_str().unwrap_or("")))).collect::<Vec<_>>()).unwrap_or_default(),
    })).collect::<Vec<_>>()).unwrap_or_default()})
}

/// What the card shows, over the window-only op: the stored items with every note text redacted.
pub fn diff_json(stored: &Value) -> Value {
    let items: Vec<Value> = stored["items"].as_array().map(|a| a.iter().map(|i| {
        let mut v = i.clone();
        v["reason"] = json!(shown(i["reason"].as_str().unwrap_or("")));
        if let Some(b) = i["new_body"].as_str() {
            v["new_body"] = json!(shown(b));
        }
        v["parts"] = json!(i["parts"].as_array().map(|p| p.iter().map(|x| json!({"title": shown(x["title"].as_str().unwrap_or("")), "body": shown(x["body"].as_str().unwrap_or(""))})).collect::<Vec<_>>()).unwrap_or_default());
        v["old"] = json!(i["old"].as_array().map(|o| o.iter().map(|n| json!({"rel": n["rel"], "title": shown(n["title"].as_str().unwrap_or("")), "body": shown(n["body"].as_str().unwrap_or(""))})).collect::<Vec<_>>()).unwrap_or_default());
        v.as_object_mut().map(|m| m.remove("base"));
        v
    }).collect()).unwrap_or_default();
    json!({"items": items})
}

/// An item back from its stored JSON (hash recomputed, never trusted from the entry).
pub fn item_from_json(v: &Value) -> Option<(Item, Vec<String>)> {
    let it = Item {
        op: str_of(v, "op")?.to_string(),
        notes: v["notes"].as_array()?.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
        new_body: str_of(v, "new_body").map(str::to_string),
        parts: v["parts"].as_array().map(|a| a.iter().filter_map(|p| Some(Part { title: str_of(p, "title")?.into(), body: str_of(p, "body")?.into() })).collect()).unwrap_or_default(),
        reason: str_of(v, "reason").unwrap_or("").to_string(),
    };
    let base = v["base"].as_array()?.iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
    Some((it, base))
}

/// Several items may not touch the same note.
pub fn check_disjoint(items: &[Item]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for it in items {
        for r in &it.notes {
            if !seen.insert(r.clone()) {
                return Err(format!("{r} is in more than one item; one item per note"));
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- apply

/// Apply one approved item to `b`. `base`: the body hashes at propose time. Refuses (changing
/// nothing) when a note changed since, or when another note still links to one that would be
/// archived. All writes go through the Brain's own guarded methods.
pub fn apply_item(b: &Brain, it: &Item, base: &[String]) -> Result<String, String> {
    it.check_shape()?;
    let all = b.list();
    it.check_against(&all)?;
    if it.bases(&all) != base {
        return Err("a note changed since the proposal; nothing was applied for this item".into());
    }
    let get = |r: &str| all.iter().find(|(x, _)| x == r).map(|(_, n)| n.clone()).ok_or(format!("no note {r}"));
    check_links(&all, it)?;
    match it.op.as_str() {
        "unpin" | "pin" => {
            b.set_pinned(&it.notes[0], it.op == "pin")?;
            Ok(format!("{}ned {}", it.op, it.notes[0]))
        }
        "archive" => {
            for r in &it.notes {
                b.archive(r)?;
            }
            Ok(format!("archived {}", it.notes.join(", ")))
        }
        "edit" => {
            let mut n = get(&it.notes[0])?;
            n.body = it.new_body.clone().unwrap_or_default();
            Ok(format!("edited {}", b.write(&n).map_err(|e| e.to_string())?))
        }
        "merge" => {
            let rel = b.write(&merged(&all, it)?).map_err(|e| e.to_string())?;
            for r in it.notes.iter().skip(1) {
                b.archive(r)?;
            }
            Ok(format!("merged {} notes into {rel}", it.notes.len()))
        }
        "split" => {
            let orig = get(&it.notes[0])?;
            let known: BTreeSet<String> = all.iter().map(|(_, n)| brain::slug(&n.title)).collect();
            let titles: BTreeSet<String> = it.parts.iter().map(|p| brain::slug(&p.title)).collect();
            if titles.len() != it.parts.len() || titles.iter().any(|t| known.contains(t)) {
                return Err("each part needs a title no existing note has".into());
            }
            let mut n = orig.clone();
            n.body = it.new_body.clone().unwrap_or_default();
            let rel = b.write(&n).map_err(|e| e.to_string())?;
            let mut made = vec![rel];
            for p in &it.parts {
                let part = Note { title: p.title.clone(), body: p.body.clone(), pinned: false, created: String::new(), updated: String::new(), supersedes: vec![], ..orig.clone() };
                made.push(b.write(&part).map_err(|e| e.to_string())?);
            }
            Ok(format!("split into {}", made.join(", ")))
        }
        other => Err(format!("unknown op {other}")),
    }
}

/// A merge's result: the first note with the new text, pinned if any was, every tag kept.
fn merged(all: &[(String, Note)], it: &Item) -> Result<Note, String> {
    let get = |r: &str| all.iter().find(|(x, _)| x == r).map(|(_, n)| n.clone()).ok_or(format!("no note {r}"));
    let mut keep = get(&it.notes[0])?;
    for r in it.notes.iter().skip(1) {
        let o = get(r)?;
        keep.pinned |= o.pinned;
        for t in o.tags {
            if !keep.tags.contains(&t) {
                keep.tags.push(t);
            }
        }
    }
    keep.body = it.new_body.clone().unwrap_or_default();
    Ok(keep)
}

/// Nothing may be left linking to a note the item archives (a merge's others, an archive's all).
fn check_links(all: &[(String, Note)], it: &Item) -> Result<(), String> {
    let removed: Vec<&String> = match it.op.as_str() {
        "merge" => it.notes.iter().skip(1).collect(),
        "archive" => it.notes.iter().collect(),
        _ => vec![],
    };
    if !removed.is_empty() {
        let gone: Vec<(String, Note)> = removed.iter().filter_map(|r| all.iter().find(|(x, _)| x == *r).cloned()).collect();
        let names = |links: Vec<String>| links.into_iter().find(|l| gone.iter().any(|(r, n)| brain::names_note(r, n, l)));
        for (r, n) in all.iter().filter(|(r, _)| !it.notes.contains(r)) {
            if let Some(l) = names(brain::wikilinks(&n.body).into_iter().chain(n.supersedes.iter().cloned()).collect()) {
                return Err(format!("{r} still links to [[{l}]]; fix that link first, so nothing is left broken"));
            }
        }
        let mine: Vec<String> = it.new_body.iter().flat_map(|t| brain::wikilinks(t)).chain(it.parts.iter().flat_map(|p| brain::wikilinks(&p.body))).collect();
        if let Some(l) = names(mine) {
            return Err(format!("the new text links to [[{l}]], which would be archived"));
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- compress (D18)

/// What one applied compress item changed, kept on the card so Undo can put it back.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Applied {
    pub op: String,
    /// Each original note: its path and its whole file text, as it was before the apply.
    pub originals: Vec<(String, String)>,
    /// A merge's or tighten's resulting note: its path and its body hash.
    pub made: Option<(String, String)>,
    /// A gist's path, text and the body hash it was approved for (only the app store holds it).
    pub gist: Option<(String, String, String)>,
}

impl Applied {
    pub fn to_json(&self) -> Value {
        json!({"op": self.op, "originals": self.originals.iter().map(|(r, t)| json!([r, t])).collect::<Vec<_>>(),
            "made": self.made.as_ref().map(|(r, h)| json!([r, h])), "gist": self.gist.as_ref().map(|(r, g, h)| json!([r, g, h]))})
    }

    pub fn from_json(v: &Value) -> Option<Applied> {
        let s = |v: &Value, i: usize| v.get(i).and_then(Value::as_str).map(str::to_string);
        Some(Applied {
            op: str_of(v, "op")?.to_string(),
            originals: v["originals"].as_array()?.iter().map(|p| Some((s(p, 0)?, s(p, 1)?))).collect::<Option<_>>()?,
            made: if v["made"].is_null() { None } else { Some((s(&v["made"], 0)?, s(&v["made"], 1)?)) },
            gist: if v["gist"].is_null() { None } else { Some((s(&v["gist"], 0)?, s(&v["gist"], 1)?, s(&v["gist"], 2)?)) },
        })
    }
}

fn body_hash(n: &Note) -> String {
    crate::phone::sha256_hex(&n.body)
}

/// Apply one approved compress item: every check re-run against the notes as they are now
/// (D18: a note pinned, or given a rule sentence, since the proposal is refused). A gist only
/// returns what the app stores; merge and tighten move every original to `archive/` first.
pub fn apply_compress(b: &Brain, it: &Item, base: &[String]) -> Result<(String, Applied), String> {
    it.check_shape()?;
    let all = b.list();
    it.check_against(&all)?;
    it.compress_check(&all)?;
    if it.bases(&all) != base {
        return Err("a note changed since the proposal; nothing was applied for this item".into());
    }
    check_links(&all, it)?;
    let get = |r: &str| all.iter().find(|(x, _)| x == r).map(|(_, n)| n.clone()).ok_or(format!("no note {r}"));
    let mut a = Applied { op: it.op.clone(), ..Default::default() };
    for r in &it.notes {
        a.originals.push((r.clone(), brain::render(&get(r)?)));
    }
    match it.op.as_str() {
        "gist" => {
            let n = get(&it.notes[0])?;
            a.gist = Some((it.notes[0].clone(), it.new_body.clone().unwrap_or_default(), body_hash(&n)));
            Ok((format!("gisted {}", it.notes[0]), a))
        }
        "archive" => {
            archive_all(b, &it.notes, &a)?;
            Ok((format!("archived {}", it.notes.join(", ")), a))
        }
        _ => {
            let keep = merged(&all, it)?;
            archive_all(b, &it.notes, &a)?;
            match b.write(&keep) {
                Ok(rel) => {
                    a.made = Some((rel.clone(), body_hash(&keep)));
                    Ok((if it.op == "merge" { format!("merged {} notes into {rel}", it.notes.len()) } else { format!("tightened {rel}") }, a))
                }
                Err(e) => {
                    restore(b, &a.originals);
                    Err(format!("{e}; the originals were put back"))
                }
            }
        }
    }
}

/// Archive `rels`; on a failure part way, put back the ones already moved.
fn archive_all(b: &Brain, rels: &[String], a: &Applied) -> Result<(), String> {
    for (i, r) in rels.iter().enumerate() {
        if let Err(e) = b.archive(r) {
            restore(b, &a.originals.iter().take(i).cloned().collect::<Vec<_>>());
            return Err(e);
        }
    }
    Ok(())
}

fn restore(b: &Brain, originals: &[(String, String)]) -> Vec<String> {
    originals.iter().filter_map(|(r, t)| b.write(&brain::parse(t, r)).err().map(|e| format!("{r}: {e}"))).collect()
}

/// Undo one applied compress item in `b`: a merge's or tighten's note moves to `archive/` (never
/// deleted) and the originals come back. Refuses (changing nothing) when the made note changed
/// since, or a note now sits where an original would go back. A gist needs nothing here (the
/// app clears its store entry).
pub fn undo_compress(b: &Brain, a: &Applied) -> Result<String, String> {
    if let Some((rel, _, _)) = &a.gist {
        return Ok(format!("cleared the gist of {rel}"));
    }
    let all = b.list();
    let made = a.made.as_ref().map(|(r, _)| r.as_str());
    if let Some((r, h)) = &a.made {
        match all.iter().find(|(x, _)| x == r) {
            Some((_, n)) if body_hash(n) == *h => {}
            _ => return Err(format!("{r} changed since the apply; nothing was undone for this item")),
        }
    }
    if let Some((r, _)) = a.originals.iter().find(|(r, _)| Some(r.as_str()) != made && all.iter().any(|(x, _)| x == r)) {
        return Err(format!("a note is at {r} again since the apply; nothing was undone for this item"));
    }
    if let Some(r) = made {
        b.archive(r)?;
    }
    let failed = restore(b, &a.originals);
    if !failed.is_empty() {
        return Err(format!("not every original came back: {}", failed.join("; ")));
    }
    Ok(format!("restored {}", a.originals.iter().map(|(r, _)| r.as_str()).collect::<Vec<_>>().join(", ")))
}

/// Compress runs in flight, by Brain scope key → whether the run's one proposal is in.
static RUNS: std::sync::Mutex<std::collections::BTreeMap<String, bool>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

fn runs() -> std::sync::MutexGuard<'static, std::collections::BTreeMap<String, bool>> {
    RUNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// One Compress lessons run for a Brain; dropping it ends the run.
#[derive(Debug)]
pub struct RunGuard(String);

impl Drop for RunGuard {
    fn drop(&mut self) {
        runs().remove(&self.0);
    }
}

/// Start a compress run for `scope` (a Brain's scope key). None while one runs already.
pub fn compress_begin(scope: &str) -> Option<RunGuard> {
    let mut r = runs();
    if r.contains_key(scope) {
        return None;
    }
    r.insert(scope.to_string(), false);
    Some(RunGuard(scope.to_string()))
}

/// Is a compress run for `scope` in flight (the button shows "running")?
pub fn compress_running(scope: &str) -> bool {
    runs().contains_key(scope)
}

/// A compress run's one proposal: shape, the Brain and every compress check. A run proposes
/// once; a second proposal, or one with no run, is refused. Changes nothing anywhere.
pub fn compress_propose(scope: &str, items: &Value, all: &[(String, Note)]) -> Result<Vec<Item>, String> {
    let mut r = runs();
    match r.get(scope) {
        None => return Err("no Compress lessons run for this Brain; the user starts one in the window".into()),
        Some(true) => return Err("this run already proposed its one card; it can't propose again".into()),
        Some(false) => {}
    }
    let items = parse_items(items, &COMPRESS_OPS)?;
    check_disjoint(&items)?;
    for (n, it) in items.iter().enumerate() {
        it.check_against(all).and_then(|_| it.compress_check(all)).map_err(|e| format!("item {}: {e}", n + 1))?;
    }
    r.insert(scope.to_string(), true);
    Ok(items)
}

#[cfg(test)]
#[path = "brain_tidy_tests.rs"]
mod tests;
