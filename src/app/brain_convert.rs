//! Brain, part C3: old capped text fields become one Brain note per item.
//!
//! A field that holds a list (today the four lesson lists) is listed in `CONVERTIBLE`.
//! Once a field is converted, each of its lines is its own unpinned note (tagged with the
//! row's family and tag), the field's pinned mirror note is moved to `archive/` as the
//! backup, and the prompt shows the row's notes instead of the field (`brain_core`). The
//! field itself is never changed or cleared, so an older app still works off it; if an
//! older app changed it in between, the next start converts the new text again (only
//! lines with no note yet are added; nothing is ever deleted or overwritten).
//!
//! The row table is generic on purpose: another list-shaped field joins by adding a row.

use super::*;
use crate::brain::{self, Brain, Confidence, Kind, Note, Visibility};
use sha2::{Digest, Sha256};

/// One kind of old field that becomes one note per item.
pub(super) struct Convertible {
    /// The field's key ("lessons", "dev_lessons", ...): also its key in `brain_converted`
    /// (workspace fields as `<field>:<workspace>`).
    pub field: &'static str,
    /// The pinned mirror note the field had (archived on conversion).
    pub mirror_title: &'static str,
    pub kind: Kind,
    /// Every note of the family carries this tag ("lesson") ...
    pub family: &'static str,
    /// ... and its row's own tag ("lesson-user").
    pub tag: &'static str,
    pub visibility: Visibility,
    /// Central Brain (true) or the workspace's.
    pub central: bool,
}

/// The fields converted today. The first central and the first workspace row of a family
/// also take that family's notes that carry no row tag.
pub(super) const CONVERTIBLE: [Convertible; 4] = [
    Convertible { field: "lessons", mirror_title: "Lessons about the user", kind: Kind::Fact, family: "lesson", tag: "lesson-user", visibility: Visibility::Orchestrator, central: true },
    Convertible { field: "dev_lessons", mirror_title: "Dev lessons", kind: Kind::Gotcha, family: "lesson", tag: "lesson-dev", visibility: Visibility::Shared, central: true },
    Convertible { field: "business_lessons", mirror_title: "Business lessons", kind: Kind::Gotcha, family: "lesson", tag: "lesson-business", visibility: Visibility::Shared, central: true },
    Convertible { field: "project_lessons", mirror_title: "Project lessons", kind: Kind::Gotcha, family: "lesson", tag: "lesson-project", visibility: Visibility::Orchestrator, central: false },
];

pub(super) fn row(field: &str) -> &'static Convertible {
    CONVERTIBLE.iter().find(|c| c.field == field).expect("a CONVERTIBLE field")
}

/// Source of the notes a conversion writes.
const CONVERT_SOURCE: &str = "convert";

pub(super) fn text_hash(s: &str) -> String {
    Sha256::digest(s.trim().as_bytes()).iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// The `brain_converted` key of row `c` (for a workspace row, of workspace `ws`).
pub(super) fn conv_key(c: &Convertible, ws: &str) -> String {
    if c.central { c.field.to_string() } else { format!("{}:{ws}", c.field) }
}

/// Has row `c` been converted (for `ws`)? Then its notes, not its field, reach prompts.
pub(super) fn is_converted(st: &crate::store::Store, c: &Convertible, ws: &str) -> bool {
    st.brain_converted.get(&conv_key(c, ws)).is_some_and(|v| !v.starts_with("blocked:"))
}

impl Convertible {
    /// Is `n` one of this row's notes? Tagged with the row's tag, or (the family's default
    /// row only) with the family tag and no row tag of the family.
    pub(super) fn owns(&self, n: &Note) -> bool {
        let has = |t: &str| n.tags.iter().any(|x| x.eq_ignore_ascii_case(t));
        if has(self.tag) {
            return true;
        }
        let default = CONVERTIBLE.iter().find(|c| c.family == self.family && c.central == self.central).map(|c| c.field) == Some(self.field);
        let prefix = format!("{}-", self.family);
        default && has(self.family) && !n.tags.iter().any(|t| t.to_ascii_lowercase().starts_with(&prefix))
    }

    fn mirror_rel(&self) -> String {
        format!("{}/{}.md", self.kind.folder(), brain::slug(self.mirror_title))
    }
}

/// Does `n` belong to any row of the family `family`?
pub(super) fn in_family(n: &Note, family: &str) -> bool {
    n.tags.iter().any(|t| t.eq_ignore_ascii_case(family) || t.to_ascii_lowercase().starts_with(&format!("{family}-")))
}

/// A list line without its bullet or number.
fn strip_bullet(line: &str) -> &str {
    let t = line.trim().trim_start_matches(['-', '*', '•', '+']).trim_start();
    let digits = t.chars().take_while(char::is_ascii_digit).count();
    if digits > 0 && digits < 4 {
        if let Some(rest) = t[digits..].strip_prefix(". ").or_else(|| t[digits..].strip_prefix(") ")) {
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
    let label = t.find(": ").map(|i| t[..i].trim()).filter(|l| (3..=MAX).contains(&l.chars().count()));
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
            if s.is_empty() { t.chars().take(MAX).collect() } else { s }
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

/// Write `items` as notes of row `c`. A note already at an item's file that belongs to the
/// family is kept (`replace` false) or given the new text (`replace` true, keeping its pin);
/// a note there that is not the family's is never touched: the item takes the next free
/// "title (n)". Nothing is written when any item looks like a secret.
/// Returns (written, kept).
pub(super) fn write_items(b: &Brain, c: &Convertible, items: &[(String, String)], source: &str, replace: bool) -> Result<(usize, usize), String> {
    for (i, (t, body)) in items.iter().enumerate() {
        if let Some(which) = brain::secret_like(&format!("{t}\n{body}")) {
            return Err(format!("line {} looks like a secret ({which}); remove it from the list", i + 1));
        }
    }
    let known = b.list();
    let (mut written, mut kept) = (0, 0);
    for (title, body) in items {
        let mut name = title.clone();
        let mut n = 1;
        let existing = loop {
            let rel = format!("{}/{}.md", c.kind.folder(), brain::slug(&name));
            match known.iter().find(|(r, _)| *r == rel).map(|(_, k)| k) {
                Some(k) if !in_family(k, c.family) => {
                    n += 1;
                    name = format!("{title} ({n})");
                }
                other => break other,
            }
        };
        if let Some(k) = existing {
            if !replace || k.body.trim() == body.trim() {
                kept += 1;
                continue;
            }
        }
        let note = Note {
            title: name,
            kind: c.kind,
            tags: vec![c.family.to_string(), c.tag.to_string()],
            source: source.to_string(),
            confidence: Confidence::Stated,
            visibility: existing.map_or(c.visibility, |k| k.visibility),
            pinned: existing.is_some_and(|k| k.pinned),
            body: body.clone(),
            ..Default::default()
        };
        b.write(&note).map_err(|e| e.to_string())?;
        written += 1;
    }
    Ok((written, kept))
}

impl App {
    /// The workspace's Brain, made if needed (a list with items is being saved into it).
    fn brain_ws_for_convert(&self, ws: &str) -> Option<Brain> {
        std::path::Path::new(ws).is_dir().then(|| Brain::open(&brain::Scope::Workspace(std::path::PathBuf::from(ws))).ok()).flatten()
    }

    /// The field text of row `c` (for a workspace row, of `ws`).
    pub(super) fn conv_text(&self, c: &Convertible, ws: &str) -> String {
        let st = self.store.lock().unwrap();
        match c.field {
            "lessons" => st.lessons.clone(),
            "dev_lessons" => st.dev_lessons.clone(),
            "business_lessons" => st.business_lessons.clone(),
            "project_lessons" => st.notes(ws).map(|n| n.lessons.clone()).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// The one-time lesson tasks (moving project lessons out, sorting by workspace type)
    /// rewrite the old lists, so the lists wait for them.
    fn lesson_tasks_pending(&self) -> bool {
        let st = self.store.lock().unwrap();
        let dev_ws = st.projects.values().any(|n| n.kind != "business");
        !st.lessons.trim().is_empty() && !st.brain_converted.contains_key("lessons")
            && (!st.lessons_split || (!st.lessons_scoped && dev_ws))
    }

    /// Convert the central rows and (with `ws`) that workspace's rows whose field text
    /// isn't converted yet. Cheap when there's nothing new (one hash per row).
    pub(super) fn brain_convert(&self, ws: Option<&str>) {
        if self.lesson_tasks_pending() {
            return;
        }
        for c in CONVERTIBLE.iter() {
            let w = if c.central { "" } else { match ws { Some(w) => w, None => continue } };
            let key = conv_key(c, w);
            let text = self.conv_text(c, w);
            let h = text_hash(&text);
            let prev = self.store.lock().unwrap().brain_converted.get(&key).cloned();
            if prev.as_deref() == Some(h.as_str()) || prev.as_deref() == Some(&format!("blocked:{h}")) {
                continue;
            }
            // An empty list doesn't make a workspace Brain folder just to convert nothing.
            let b = if c.central { self.brain_central() } else if text.trim().is_empty() { self.brain_ws(w) } else { self.brain_ws_for_convert(w) };
            let Some(b) = b else {
                if text.trim().is_empty() {
                    let mut st = self.store.lock().unwrap();
                    st.brain_converted.insert(key, h);
                    st.save();
                }
                continue;
            };
            let res = write_items(&b, c, &plan_items(&text), &format!("{CONVERT_SOURCE}:{}", c.field), false);
            let val = match &res {
                Ok(_) => {
                    // The mirror note is the backup copy: moved to archive/, never deleted.
                    if b.read(&c.mirror_rel()).is_ok() {
                        let _ = b.archive(&c.mirror_rel());
                    }
                    h
                }
                Err(_) => format!("blocked:{h}"),
            };
            {
                let mut st = self.store.lock().unwrap();
                st.brain_converted.insert(key, val);
                st.save();
            }
            if let Err(e) = res {
                self.need_add(crate::needs::Need {
                    workspace: if c.central { self.workspace() } else { w.to_string() },
                    kind: "heads_up".into(),
                    title: format!("Couldn't move \"{}\" into the Brain", c.mirror_title),
                    tldr: "That list stays as it was (and keeps working) until the line is fixed.".into(),
                    details: format!("Each lesson becomes its own Brain note, but {e}. Edit the list in an older copy of the app or ask the orchestrator to save the lesson again without it."),
                    priority: "week".into(), source: "app".into(), ..Default::default()
                });
            }
        }
    }

    /// Convert every known workspace and the central lists (app start).
    pub(super) fn brain_convert_all(&self) {
        let wss: Vec<String> = self.store.lock().unwrap().projects.keys().cloned().collect();
        self.brain_convert(None);
        for ws in wss {
            self.brain_convert(Some(&ws));
        }
    }

    /// Save list items as notes of row `c` (save_lessons after conversion): one note per
    /// line, no size cap, nothing deleted. Returns a short report.
    pub(super) fn save_items(&self, c: &Convertible, ws: &str, text: &str) -> Result<String, String> {
        let b = if c.central { self.brain_central() } else { self.brain_ws_for_convert(ws) };
        let b = b.ok_or("the Brain folder can't be opened")?;
        let items = plan_items(text);
        let (written, kept) = write_items(&b, c, &items, "orchestrator", true)?;
        Ok(format!("{}: {written} note(s) saved, {kept} unchanged (tag {}; one note per line, nothing deleted)", c.field, c.tag))
    }
}
