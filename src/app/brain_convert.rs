//! Brain v2: the old capped text fields become Brain notes, and the notes are the truth.
//!
//! Each field is a row of `CONVERTIBLE`. A `List` row (the four lesson lists) becomes one
//! unpinned note per line; its old pinned mirror note moves to `archive/` as a backup. A
//! `Whole` row (a workspace's brief, rules, tuning) becomes one pinned note at the mirror's
//! own path, which agents and the window then edit in place (`write_whole`).
//!
//! The fields are never cleared: they are the downgrade copy an older app reads. List fields
//! stay as they were when they converted; Whole fields are kept equal to their note by
//! `write_whole`, which also marks the note `wrapper:<hash(field)>` so an older app (0.8.4)
//! sees its mirror as current and keeps it. If an older app changed a field in between, the
//! next pass converts it again: a List only gains the lines it has no note for, a Whole note
//! takes the newer field text (its old body goes to `archive/`). Each Brain is snapshotted
//! before a pass writes to it. Every pass, a mirror an older app put back at a converted List
//! row's path is archived again.
//!
//! The row table is generic on purpose: another field joins by adding a row.

use super::*;
use crate::brain::{self, Brain, Confidence, Kind, Note, Visibility};
use crate::brain_dedupe::{self, Lesson, Similar};
use sha2::{Digest, Sha256};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Shape {
    /// One unpinned note per line.
    List,
    /// One pinned note holding the whole text.
    Whole,
}

/// One old field and where it lives in the Brain.
pub(super) struct Convertible {
    /// The field's key ("lessons", "rules", ...); its `brain_converted` key via `conv_key`.
    pub field: &'static str,
    pub shape: Shape,
    /// List: the old pinned mirror note (archived on conversion). Whole: the note itself.
    pub title: &'static str,
    pub kind: Kind,
    /// List: every note of the family carries this tag ("lesson") ...
    pub family: &'static str,
    /// ... and its row's own tag ("lesson-user").
    pub tag: &'static str,
    pub visibility: Visibility,
    /// Central Brain (true) or the workspace's.
    pub central: bool,
}

const fn list(field: &'static str, title: &'static str, kind: Kind, tag: &'static str, visibility: Visibility, central: bool) -> Convertible {
    Convertible { field, shape: Shape::List, title, kind, family: "lesson", tag, visibility, central }
}

const fn whole(field: &'static str, i: usize) -> Convertible {
    Convertible { field, shape: Shape::Whole, title: brain::WHOLE[i].1, kind: brain::WHOLE[i].0, family: "", tag: "", visibility: Visibility::Orchestrator, central: false }
}

/// The fields converted today. The first central and the first workspace List row also take
/// the family's notes that carry no row tag.
pub(super) const CONVERTIBLE: [Convertible; 7] = [
    list("lessons", "Lessons about the user", Kind::Fact, "lesson-user", Visibility::Orchestrator, true),
    list("dev_lessons", "Dev lessons", Kind::Gotcha, "lesson-dev", Visibility::Shared, true),
    list("business_lessons", "Business lessons", Kind::Gotcha, "lesson-business", Visibility::Shared, true),
    list("project_lessons", "Project lessons", Kind::Gotcha, "lesson-project", Visibility::Orchestrator, false),
    whole("brief", 0),
    whole("rules", 1),
    whole("tuning", 2),
];

pub(super) fn row(field: &str) -> &'static Convertible {
    CONVERTIBLE.iter().find(|c| c.field == field).expect("a CONVERTIBLE field")
}

/// The hash a mirror's `source` carries: the same one 0.8.4 computes (`brain_core::hash` there),
/// so a note this app writes is "current" to it.
pub(super) fn hash(s: &str) -> String {
    Sha256::digest(s.as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// The field hash a mirror note was written from (`import:<h>` or `wrapper:<h>`).
pub(super) fn source_hash(source: &str) -> Option<&str> {
    source.strip_prefix("import:").or_else(|| source.strip_prefix("wrapper:"))
}

/// The `brain_converted` key of row `c` (for a workspace row, of workspace `ws`).
pub(super) fn conv_key(c: &Convertible, ws: &str) -> String {
    crate::store::conv_key(c.field, c.central, ws)
}

/// Has row `c` been converted (for `ws`)? Then its notes, not its field, reach prompts.
pub(super) fn is_converted(st: &crate::store::Store, c: &Convertible, ws: &str) -> bool {
    st.brain_converted.get(&conv_key(c, ws)).is_some_and(|v| !v.starts_with("blocked:"))
}

impl Convertible {
    /// Is `n` one of this List row's notes? Tagged with the row's tag, or (the family's default
    /// row only) with the family tag and no row tag of the family.
    pub(super) fn owns(&self, n: &Note) -> bool {
        if self.shape != Shape::List {
            return false;
        }
        let has = |t: &str| n.tags.iter().any(|x| x.eq_ignore_ascii_case(t));
        if has(self.tag) {
            return true;
        }
        let default = CONVERTIBLE.iter().find(|c| c.shape == Shape::List && c.central == self.central).map(|c| c.field) == Some(self.field);
        let prefix = format!("{}-", self.family);
        default && has(self.family) && !n.tags.iter().any(|t| t.to_ascii_lowercase().starts_with(&prefix))
    }

    /// The path of the row's mirror (List) or note (Whole).
    pub(super) fn rel(&self) -> String {
        brain::whole_rel(self.kind, self.title)
    }
}

/// A list line without its bullet or number.
fn strip_bullet(line: &str) -> &str {
    let t = line.trim().trim_start_matches(['-', '*', '•', '+']).trim_start();
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    let after = t.trim_start_matches(|c: char| c.is_ascii_digit());
    if digits > 0 && digits < 4 {
        if let Some(rest) = after.strip_prefix(". ").or_else(|| after.strip_prefix(") ")) {
            return rest.trim_start();
        }
    }
    t
}

/// The note title for a list line: its label when it has one ("THREAD LIMIT (12-07): ..."
/// → "THREAD LIMIT (12-07)"), else its first words. Deterministic: the same line always
/// gets the same title.
pub(super) fn item_title(line: &str) -> String {
    const MAX: usize = 70;
    let t = strip_bullet(line).replace("[[", "").replace("]]", "");
    let label = t.split_once(": ").map(|(l, _)| l.trim()).filter(|l| (3..=MAX).contains(&l.chars().count()));
    let s = match label {
        Some(l) => l.to_string(),
        None => {
            let mut s = String::new();
            for w in t.split_whitespace().take(10) {
                if s.chars().count() + w.chars().count() + 1 > MAX {
                    break;
                }
                if !s.is_empty() {
                    s.push(' ');
                }
                s.push_str(w);
            }
            if s.is_empty() { crate::vault::redact_clip(&t, crate::vault::Shape::AsIs, crate::vault::Cut::Chars(MAX)).0 } else { s }
        }
    };
    let s = s.trim_end_matches(|c: char| c.is_ascii_punctuation() && c != ')' && c != ']').trim().to_string();
    if s.is_empty() { "Item".into() } else { s }
}

/// (title, body) per line of `text`, saved secrets redacted, titles made unique within the
/// list ("x", "x (2)", ...). No `[[links]]`: a line's brackets would be refused as broken links.
pub(super) fn plan_items(text: &str) -> Vec<(String, String)> {
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for line in lesson_lines(text) {
        let body = crate::vault::redact(&strip_bullet(&line).replace("[[", "[").replace("]]", "]"));
        let base = crate::vault::redact(&item_title(&line));
        let mut title = base.clone();
        let mut n = 1;
        while seen.contains(&brain::slug(&title)) {
            n += 1;
            title = format!("{base} ({n})");
        }
        seen.push(brain::slug(&title));
        out.push((title, body));
    }
    out
}

/// Why `text` can't become notes (a secret shape, a body over the note limit), checked before
/// anything is written so a row converts whole or not at all.
fn precheck(items: &[(String, String)]) -> Result<(), String> {
    for (i, (t, body)) in items.iter().enumerate() {
        if let Some(which) = brain::secret_like(&format!("{t}\n{body}")) {
            return Err(format!("line {} looks like a secret ({which})", i + 1));
        }
        if body.chars().count() > brain::NOTE_MAX_CHARS {
            return Err(format!("line {} is longer than {} characters", i + 1, brain::NOTE_MAX_CHARS));
        }
    }
    Ok(())
}

/// The source of a note a List conversion wrote from one line.
fn line_source(c: &Convertible, body: &str) -> String {
    format!("convert:{}:{}", c.field, hash(body.trim()))
}

/// How `write_list` treats a line: a conversion pass only adds what isn't there yet; a save
/// (`save_lessons` on a converted row) also runs the duplicate guard (D17).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    Convert,
    Save,
}

/// What a `write_list` call did, by note title.
#[derive(Default)]
pub(super) struct Written {
    pub added: Vec<String>,
    pub updated: Vec<String>,
    /// Lines already held word for word by a lesson.
    pub unchanged: usize,
    /// Lines not saved because a lesson is close to them: (line's title, its title, its path).
    pub similar: Vec<(String, String, String)>,
}

/// Write a List row's lines as notes, adding only what isn't there yet (D2/D3):
/// - a line whose text a family note already holds: nothing;
/// - its title's file free: a new unpinned note;
/// - its title's file holds this conversion's note of an older version of the line (an older
///   app edited the line): that note goes to `archive/` and the new text is written, pin kept;
/// - anything else there (the user's or an agent's note, or this line unchanged but the note
///   edited since): kept as it is. A non-family note at the file: the line takes "title (n)".
///
/// `Mode::Save` compares a line only with the row's own lessons (another list's lesson, a
/// development-only one say, is never matched or overwritten) and puts the duplicate guard
/// first: a lesson with the same title is updated (old body to `archive/`, title, pin, tags
/// and visibility kept), a close one means no new note, and a new line takes "title (n)" if
/// its file holds any note.
fn write_list(b: &Brain, c: &Convertible, items: &[(String, String)], mode: Mode) -> Result<Written, String> {
    let known = b.list();
    let mine = |k: &Note| if mode == Mode::Save { c.owns(k) } else { brain::is_lesson(k) };
    let mut pool: Vec<(String, String, String)> = known.iter().filter(|(_, k)| mine(k)).map(|(r, k)| (r.clone(), k.title.clone(), k.body.clone())).collect();
    let mut done: Vec<&str> = Vec::new();
    let mut out = Written::default();
    for (title, body) in items {
        if done.contains(&body.trim()) || known.iter().any(|(_, k)| mine(k) && k.body.trim() == body.trim()) {
            out.unchanged += 1;
            continue;
        }
        done.push(body.trim());
        if mode == Mode::Save {
            let lessons: Vec<Lesson> = pool.iter().map(|(rel, title, body)| Lesson { rel, title, body }).collect();
            match brain_dedupe::similar_lesson(&lessons, title, body, None) {
                Some(Similar::Same(rel)) => {
                    let Some((_, k)) = known.iter().find(|(r, _)| *r == rel) else {
                        // A note this same save just wrote: listed, not updated twice in one call.
                        let other = pool.iter().find(|p| p.0 == rel).map_or_else(String::new, |p| p.1.clone());
                        out.similar.push((title.clone(), other, rel));
                        continue;
                    };
                    b.archive(&rel)?;
                    let note = Note { source: save_source(c, body), body: body.clone(), ..k.clone() };
                    b.write(&note).map_err(|e| e.to_string())?;
                    if let Some(p) = pool.iter_mut().find(|p| p.0 == rel) {
                        p.2 = body.clone();
                    }
                    out.updated.push(k.title.clone());
                    continue;
                }
                Some(Similar::Close { rel, title: other }) => {
                    out.similar.push((title.clone(), other, rel));
                    continue;
                }
                None => {}
            }
        }
        let mut name = title.clone();
        let mut n = 1;
        let (rel, existing) = loop {
            let rel = brain::whole_rel(c.kind, &name);
            match known.iter().find(|(r, _)| *r == rel).map(|(_, k)| k) {
                Some(k) if mode == Mode::Save || !brain::is_lesson(k) => {
                    n += 1;
                    name = format!("{title} ({n})");
                }
                other => break (rel, other),
            }
        };
        let src = if mode == Mode::Save { save_source(c, body) } else { line_source(c, body) };
        if let Some(k) = existing {
            let older_line = k.source.starts_with(&format!("convert:{}:", c.field)) && k.source != src;
            if !older_line {
                continue;
            }
            b.archive(&rel)?;
        }
        let note = Note {
            title: name.clone(),
            kind: c.kind,
            tags: vec![c.family.to_string(), c.tag.to_string()],
            source: src,
            confidence: Confidence::Stated,
            visibility: existing.map_or(c.visibility, |k| k.visibility),
            pinned: existing.is_some_and(|k| k.pinned),
            body: body.clone(),
            ..Default::default()
        };
        let rel = b.write(&note).map_err(|e| e.to_string())?;
        pool.push((rel, name.clone(), body.clone()));
        out.added.push(name);
    }
    Ok(out)
}

/// The source of a lesson note `save_lessons` wrote or updated from one line.
fn save_source(c: &Convertible, body: &str) -> String {
    format!("save:{}:{}", c.field, hash(body.trim()))
}

/// Snapshot name of the Brain row `c` lives in: `central`, or `ws-<folder>-<hash of its key>`.
pub(super) fn snapshot_scope(c: &Convertible, ws: &str) -> String {
    if c.central {
        return "central".into();
    }
    let name: String = std::path::Path::new(ws.trim_end_matches(['\\', '/'])).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        .chars().map(|ch| if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '-' }).collect();
    format!("ws-{name}-{}", hash(&crate::store::ws_key(ws)))
}

impl App {
    /// The workspace's Brain, made if needed (there is text to convert into it).
    fn brain_ws_for_convert(&self, ws: &str) -> Option<Brain> {
        std::path::Path::new(ws).is_dir().then(|| Brain::open(&brain::Scope::Workspace(std::path::PathBuf::from(ws))).ok()).flatten()
    }

    /// The field text of row `c` (for a workspace row, of `ws`).
    pub(super) fn conv_text(&self, c: &Convertible, ws: &str) -> String {
        let st = self.store.lock().unwrap();
        let n = || st.notes(ws).cloned().unwrap_or_default();
        match c.field {
            "lessons" => st.lessons.clone(),
            "dev_lessons" => st.dev_lessons.clone(),
            "business_lessons" => st.business_lessons.clone(),
            "project_lessons" => n().lessons,
            "brief" => n().brief,
            "rules" => n().rules,
            "tuning" => n().tuning,
            _ => String::new(),
        }
    }

    /// Set the downgrade copy of a Whole row (the full text, never cut).
    fn set_whole_field(st: &mut crate::store::Store, c: &Convertible, ws: &str, text: &str) {
        let n = st.notes_mut(ws);
        match c.field {
            "brief" => n.brief = text.to_string(),
            "rules" => n.rules = text.to_string(),
            "tuning" => n.tuning = text.to_string(),
            _ => return,
        }
        n.updated_at = now();
    }

    /// The one-time lesson tasks (moving project lessons out, sorting by workspace type)
    /// rewrite the old lists, so the List rows wait for them. A sort is only pending where a
    /// development workspace exists.
    fn lesson_tasks_pending(&self) -> bool {
        let st = self.store.lock().unwrap();
        let dev_ws = st.projects.values().any(|n| n.kind != "business");
        !st.lessons.trim().is_empty() && !st.brain_converted.contains_key("lessons")
            && (!st.lessons_split || (!st.lessons_scoped && dev_ws))
    }

    fn convert_record(&self, key: String, val: String) {
        let mut st = self.store.lock().unwrap();
        st.brain_converted.insert(key, val);
        st.save();
    }

    fn convert_heads_up(&self, c: &Convertible, ws: &str, title: String, tldr: &str, details: String) {
        self.need_add(crate::needs::Need {
            workspace: if c.central { self.workspace() } else { ws.to_string() },
            kind: "heads_up".into(),
            title,
            tldr: tldr.into(),
            details,
            priority: "week".into(), source: "app".into(), ..Default::default()
        });
    }

    /// Convert the central rows and (with `ws`) that workspace's rows whose field text isn't
    /// converted yet. Cheap when there's nothing new: one hash per row and one file check per
    /// converted List row. Held under `convert_lock`, so app start and a prompt build racing
    /// it convert once.
    pub(super) fn brain_convert(&self, ws: Option<&str>) {
        let _g = self.convert_lock.lock().unwrap_or_else(|e| e.into_inner());
        {
            // The notes are the truth from now on: an older app must never run its forced
            // first import over them (it rewrites brief, rules and tuning from the fields).
            let mut st = self.store.lock().unwrap();
            if st.brain_migrated == 0 {
                st.brain_migrated = 1;
                st.save();
            }
        }
        let lists_wait = self.lesson_tasks_pending();
        let mut snapped: Vec<String> = Vec::new();
        for c in CONVERTIBLE.iter() {
            let w = if c.central { "" } else { match ws { Some(w) => w, None => continue } };
            if c.shape == Shape::List && lists_wait {
                continue;
            }
            let key = conv_key(c, w);
            let text = self.conv_text(c, w);
            let h = hash(&text);
            let prev = self.store.lock().unwrap().brain_converted.get(&key).cloned();
            let converted = prev.as_ref().is_some_and(|p| !p.starts_with("blocked:"));
            let current = prev.as_deref() == Some(h.as_str()) || prev.as_deref() == Some(&format!("blocked:{h}"));
            // An empty field doesn't make a workspace Brain folder just to convert nothing.
            let b = match (c.central, text.trim().is_empty()) {
                (true, true) => self.brain_central_existing(),
                (true, false) => self.brain_central(),
                (false, true) => self.brain_ws(w),
                (false, false) => self.brain_ws_for_convert(w),
            };
            let Some(b) = b else {
                if !current && text.trim().is_empty() {
                    self.convert_record(key, h);
                }
                continue;
            };
            if c.shape == Shape::List && converted {
                self.archive_mirror(&b, c, w, &key);
            }
            if current {
                continue;
            }
            let scope = snapshot_scope(c, w);
            if !snapped.contains(&scope) {
                if let Err(e) = brain::snapshot(b.root(), &self.paths.data_dir, &scope) {
                    eprintln!("brain convert: snapshot of {scope} failed ({e}); not converting it now");
                    continue;
                }
                snapped.push(scope);
            }
            let res = match c.shape {
                Shape::List => self.convert_list(&b, c, w, &key, &text),
                Shape::Whole => self.convert_whole(&b, c, w, &text),
            };
            match res {
                // A Whole note that won may have changed the field: record what it holds now.
                Ok(()) => {
                    self.convert_record(key, hash(&self.conv_text(c, w)));
                    if crate::vault::redact(text.trim()) != text.trim() {
                        self.convert_heads_up(c, w, format!("A saved secret was in your notes: {}", c.title),
                            "The Brain copy has it as [secret:NAME]; the old text is unchanged.",
                            format!("\"{}\" contained a value saved in the vault. The Brain's note shows [secret:NAME] instead. The old field still has the original text; remove the secret there when you can.", c.title));
                    }
                }
                Err(e) => {
                    self.convert_record(key, format!("blocked:{h}"));
                    let what = if c.shape == Shape::List { "This list" } else { "This text" };
                    self.convert_heads_up(c, w, format!("Couldn't move \"{}\" into the Brain", c.title),
                        &format!("{what} stays as it was and keeps reaching the prompt until it's fixed."),
                        format!("{what} becomes Brain notes, but {e}. Remove that part (or ask the orchestrator to save it again without it); the app tries again when the text changes."));
                }
            }
        }
    }

    fn convert_list(&self, b: &Brain, c: &Convertible, ws: &str, key: &str, text: &str) -> Result<(), String> {
        let items = plan_items(text);
        precheck(&items)?;
        write_list(b, c, &items, Mode::Convert)?;
        self.archive_mirror(b, c, ws, key);
        Ok(())
    }

    /// The List mirror note is a backup once the row is converted: any note at its path that a
    /// mirror writer made (`import:`/`wrapper:` source; an older app puts one back on every
    /// run) goes to `archive/`, never deleted. A note there with another source is the user's:
    /// left alone, with one heads-up.
    fn archive_mirror(&self, b: &Brain, c: &Convertible, ws: &str, key: &str) {
        debug_assert!(c.shape == Shape::List, "Whole notes are the truth, never archived as mirrors");
        let rel = c.rel();
        if std::fs::symlink_metadata(b.root().join(&rel)).is_err() {
            return;
        }
        let Some((_, n)) = b.list().into_iter().find(|(r, _)| *r == rel) else { return };
        if source_hash(&n.source).is_some() {
            if let Err(e) = b.archive(&rel) {
                eprintln!("brain convert: can't archive the {} mirror: {e}", c.field);
            }
            return;
        }
        if n.source.starts_with("convert:") {
            return;
        }
        let flag = format!("mirror-kept:{key}");
        if self.store.lock().unwrap().brain_converted.contains_key(&flag) {
            return;
        }
        self.convert_record(flag, "1".into());
        self.convert_heads_up(c, ws, format!("A note named \"{}\" was left in place", c.title),
            "Its lessons are now one note each; this note looks like yours, so the app didn't move it.",
            format!("The note at {rel} wasn't written by the app. Archive it in the Brain tab if it only repeats the lessons."));
    }

    /// A Whole row whose field changed since the last pass (D2): its note wins when it was
    /// edited after being written from this same field text; otherwise the field text becomes
    /// the note and the note's old body goes to `archive/`.
    fn convert_whole(&self, b: &Brain, c: &Convertible, ws: &str, text: &str) -> Result<(), String> {
        let rel = c.rel();
        let note = b.list().into_iter().find(|(r, _)| *r == rel).map(|(_, n)| n);
        let field = crate::vault::redact(text.trim());
        match note {
            None if text.trim().is_empty() => Ok(()),
            None => self.write_whole_locked(b, c, ws, text),
            Some(n) => {
                let same_field = source_hash(&n.source) == Some(hash(text).as_str());
                if !text.trim().is_empty() && n.body.trim() == field {
                    // The note only holds the field (redacted): the field keeps its own text.
                    self.write_whole_locked(b, c, ws, text)
                } else if same_field || text.trim().is_empty() {
                    // Edited after the mirror was written from this field (or the field is
                    // empty, which never overwrites a note): the note wins.
                    self.write_whole_locked(b, c, ws, n.body.trim())
                } else {
                    precheck(&[(c.title.to_string(), field)])?;
                    b.archive(&rel)?;
                    self.write_whole_locked(b, c, ws, text)
                }
            }
        }
    }

    /// The one writer of a brief, rules or tuning note (D3): writes the note (pin and
    /// visibility kept, pinned when new) with `source: wrapper:<hash(field)>` and the same
    /// full text into the field, so an older app sees its mirror as current.
    pub(super) fn write_whole(&self, ws: &str, field: &str, text: &str) -> Result<(), String> {
        let c = row(field);
        if c.shape != Shape::Whole {
            return Err(format!("{field} is not a single-note field"));
        }
        let _g = self.convert_lock.lock().unwrap_or_else(|e| e.into_inner());
        let b = self.brain_ws_for_convert(ws).ok_or("the workspace folder can't be opened")?;
        self.write_whole_locked(&b, c, ws, text)?;
        Ok(())
    }

    fn write_whole_locked(&self, b: &Brain, c: &Convertible, ws: &str, text: &str) -> Result<(), String> {
        let text = text.trim();
        let rel = c.rel();
        let ex = b.list().into_iter().find(|(r, _)| *r == rel).map(|(_, n)| n);
        let note = Note {
            title: c.title.to_string(),
            kind: c.kind,
            tags: ex.as_ref().map(|n| n.tags.clone()).unwrap_or_default(),
            source: format!("wrapper:{}", hash(text)),
            confidence: Confidence::Stated,
            visibility: ex.as_ref().map_or(c.visibility, |n| n.visibility),
            pinned: ex.as_ref().is_none_or(|n| n.pinned),
            body: crate::vault::redact(text),
            ..Default::default()
        };
        b.write(&note).map_err(|e| e.to_string())?;
        let mut st = self.store.lock().unwrap();
        Self::set_whole_field(&mut st, c, ws, text);
        st.brain_converted.insert(conv_key(c, ws), hash(text));
        st.save();
        Ok(())
    }

    /// `save_lessons` on a converted List row (D8): each line of `text` becomes or updates a
    /// note through the duplicate guard (D17); nothing is deleted, nothing is cut, the field
    /// stays frozen. Under `convert_lock`, like every other write to a row's notes.
    pub(super) fn save_list(&self, ws: &str, field: &str, text: &str) -> Result<Written, String> {
        let c = row(field);
        if c.shape != Shape::List {
            return Err(format!("{field} is not a lesson list"));
        }
        let _g = self.convert_lock.lock().unwrap_or_else(|e| e.into_inner());
        let b = if c.central { self.brain_central() } else { self.brain_ws_for_convert(ws) }.ok_or("the Brain folder can't be opened")?;
        let items = plan_items(text);
        precheck(&items)?;
        write_list(&b, c, &items, Mode::Save)
    }

    /// The Brief tab's view (C): a converted brief, rules or tuning shows its note, the text
    /// the prompt carries; a converted lesson list comes as its notes in prompt order under
    /// `lesson_notes[field]` (null while the list isn't converted and its field is the truth).
    pub(super) fn brief_view(&self, ws: &str, project: &mut Value) {
        let notes_w = self.brain_ws(ws).map(|b| b.list()).unwrap_or_default();
        let notes_c = self.brain_central_existing().map(|b| b.list()).unwrap_or_default();
        let mut lists = serde_json::Map::new();
        for c in CONVERTIBLE.iter() {
            let converted = is_converted(&self.store.lock().unwrap(), c, ws);
            let notes = if c.central { &notes_c } else { &notes_w };
            match c.shape {
                Shape::Whole if converted => {
                    if let Some((_, n)) = notes.iter().find(|(r, _)| *r == c.rel()) {
                        project[c.field] = json!(n.body.trim());
                    }
                }
                Shape::Whole => {}
                Shape::List => {
                    let own: Vec<&(String, Note)> = notes.iter().filter(|(_, n)| c.owns(n)).collect();
                    let v = converted.then(|| own.iter().filter(|(_, n)| n.pinned).chain(own.iter().filter(|(_, n)| !n.pinned))
                        .map(|(r, n)| json!({"title": n.title, "body": n.body.trim(), "rel": r, "pinned": n.pinned, "scope": if c.central { "central" } else { "ws" }}))
                        .collect::<Vec<_>>());
                    lists.insert(c.field.to_string(), json!(v));
                }
            }
        }
        project["lesson_notes"] = Value::Object(lists);
    }

    /// App start: a daily snapshot of the central Brain, then convert the central rows and
    /// every known workspace's.
    pub(super) fn brain_convert_all(&self) {
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        let due = self.store.lock().unwrap().brain_converted.get("snapshot-day").is_none_or(|d| *d != day);
        if due {
            if let Some(b) = self.brain_central_existing() {
                let _ = brain::snapshot(b.root(), &self.paths.data_dir, "central");
            }
        }
        let wss: Vec<String> = self.store.lock().unwrap().projects.keys().cloned().collect();
        if due {
            for ws in &wss {
                if let Some(b) = self.brain_ws(ws) {
                    let _ = brain::snapshot(b.root(), &self.paths.data_dir, &snapshot_scope(row("brief"), ws));
                }
            }
            self.convert_record("snapshot-day".into(), day);
        }
        self.brain_convert(None);
        for ws in wss {
            self.brain_convert(Some(&ws));
        }
    }
}
