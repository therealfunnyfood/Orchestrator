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

/// The items of a `brain_tidy_propose` call, checked for shape only (not against the Brain).
pub fn parse_items(v: &Value) -> Result<Vec<Item>, String> {
    let arr = v.as_array().filter(|a| !a.is_empty()).ok_or("items must be a non-empty list")?;
    if arr.len() > MAX_ITEMS {
        return Err(format!("at most {MAX_ITEMS} items per proposal"));
    }
    arr.iter().enumerate().map(|(n, it)| {
        let at = |e: &str| format!("item {}: {e}", n + 1);
        let op = str_of(it, "op").ok_or_else(|| at("op is required"))?.to_string();
        if !OPS.contains(&op.as_str()) {
            return Err(at(&format!("op must be one of {}", OPS.join(", "))));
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
            "edit" => n == 1 && body && self.parts.is_empty(),
            "split" => n == 1 && body && !self.parts.is_empty(),
            _ => !body && self.parts.is_empty() && (self.op == "archive" || n == 1),
        };
        if !ok {
            return Err(format!("a {} needs: {}", self.op, match self.op.as_str() {
                "merge" => "2 or more notes and new_body (the merged text)",
                "edit" => "one note and new_body",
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
    json!({"key": stored["key"], "scope": stored["scope"], "items": stored["items"].as_array().map(|a| a.iter().map(|i| json!({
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
    match it.op.as_str() {
        "unpin" => {
            b.set_pinned(&it.notes[0], false)?;
            Ok(format!("unpinned {}", it.notes[0]))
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
            let rel = b.write(&keep).map_err(|e| e.to_string())?;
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

#[cfg(test)]
#[path = "brain_tidy_tests.rs"]
mod tests;
