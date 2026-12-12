//! Brain: a vault of plain Markdown notes per workspace plus one central vault.
//!
//! Files are the source of truth (Obsidian can edit them); the search index is in memory
//! and rebuilt whenever the folder's stamp (file count, newest mtime, total size) changes.
//! No `App` dependency: everything here is synchronous and testable on a scratch folder.
//! Agents never pass a write path: a note's file is `<type folder>/<slug(title)>.md`.

use crate::tasks;
use crate::vault::{self, Cut, Shape};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Pinned-note budgets (`budget`). Lesson notes are outside them: every visible lesson is in
/// the prompt in full, whatever its size.
pub const CORE_TOKENS_WS: usize = 6000;
pub const CORE_TOKENS_CENTRAL: usize = 2500;
/// Past this many tokens of visible lessons the user gets one heads-up (a merge suggestion).
/// Only a trigger: nothing is cut, hidden or shortened.
pub const LESSON_TOKENS: usize = 5000;
/// Snapshots kept per scope (`snapshot`).
pub const SNAPSHOTS_KEPT: usize = 14;
pub const INDEX_TOKENS: usize = 600;
pub const RECALL_TOKENS: usize = 800;
pub const NOTE_MAX_CHARS: usize = 8000;
/// Longest title read or search hit shown (after redaction).
const TITLE_MAX_CHARS: usize = 200;

/// A short metadata field (title, path, tag, source) as shown to a reader: saved secrets redacted.
fn redact_field(s: &str) -> String {
    vault::redact_clip(s, Shape::AsIs, Cut::Chars(TITLE_MAX_CHARS)).0
}
/// A note file bigger than this is never read (a note is capped far below it).
const FILE_MAX_BYTES: u64 = 256 * 1024;
const OURS_GITIGNORE: &str = "*\n!brain/\n!brain/**\nbrain/.obsidian/\n";

pub enum Scope {
    Workspace(PathBuf),
    Central(PathBuf),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Kind {
    Rule,
    Decision,
    HowTo,
    Gotcha,
    #[default]
    Fact,
    Person,
    Glossary,
}

impl Kind {
    pub const ALL: [Kind; 7] = [Kind::Rule, Kind::Decision, Kind::HowTo, Kind::Gotcha, Kind::Fact, Kind::Person, Kind::Glossary];
    pub fn folder(self) -> &'static str {
        match self {
            Kind::Rule => "rules",
            Kind::Decision => "decisions",
            Kind::HowTo => "how-to",
            Kind::Gotcha => "gotchas",
            Kind::Fact => "facts",
            Kind::Person => "people",
            Kind::Glossary => "glossary",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Kind::Rule => "rule",
            Kind::Decision => "decision",
            Kind::HowTo => "how-to",
            Kind::Gotcha => "gotcha",
            Kind::Fact => "fact",
            Kind::Person => "person",
            Kind::Glossary => "glossary",
        }
    }
    pub fn parse(s: &str) -> Option<Kind> {
        let s = s.trim().to_ascii_lowercase();
        Kind::ALL.into_iter().find(|k| k.name() == s || k.folder() == s)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Confidence {
    #[default]
    Stated,
    Inferred,
}

/// Who may read a note of the central Brain. Fail closed: anything but an explicit
/// `shared` is `Orchestrator`. Workspace-vault notes ignore the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Visibility {
    Shared,
    #[default]
    Orchestrator,
}

impl Visibility {
    pub fn name(self) -> &'static str {
        match self {
            Visibility::Shared => "shared",
            Visibility::Orchestrator => "orchestrator",
        }
    }
    pub fn parse(s: &str) -> Visibility {
        if s.trim().eq_ignore_ascii_case("shared") { Visibility::Shared } else { Visibility::Orchestrator }
    }
}

/// The one worker-visibility filter: may a worker thread read this central note? Only an
/// explicit `shared` counts; missing or garbage visibility is orchestrator-only.
pub fn worker_visible(n: &Note) -> bool {
    n.visibility == Visibility::Shared
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Note {
    pub title: String,
    pub kind: Kind,
    pub tags: Vec<String>,
    pub created: String,
    pub updated: String,
    pub source: String,
    pub confidence: Confidence,
    pub visibility: Visibility,
    pub pinned: bool,
    pub expires: Option<String>,
    pub supersedes: Vec<String>,
    pub body: String,
}

#[derive(Clone, Debug)]
pub struct Hit {
    pub title: String,
    pub rel: String,
    pub kind: Kind,
    pub snippet: String,
    pub score: f32,
}

#[derive(Debug, PartialEq)]
pub enum WriteError {
    /// Which detector fired.
    Secret(&'static str),
    Path(String),
    BrokenLink(String),
    TooLong(usize),
    Io(String),
    /// A field that must be a plain value (`YYYY-MM-DD`) wasn't.
    BadField(String),
}

impl std::fmt::Display for WriteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WriteError::Secret(w) => write!(f, "refused: this looks like a secret ({w}); notes never hold secrets"),
            WriteError::Path(e) => write!(f, "bad note path: {e}"),
            WriteError::BrokenLink(l) => write!(f, "[[{l}]] doesn't match any note; write that note first or remove the link"),
            WriteError::TooLong(n) => write!(f, "note body is {n} chars; the limit is {NOTE_MAX_CHARS}. Split it into smaller notes"),
            WriteError::Io(e) => write!(f, "can't write the note: {e}"),
            WriteError::BadField(e) => write!(f, "bad note field: {e}"),
        }
    }
}

type Stamp = (usize, u128, u64);

pub struct Brain {
    root: PathBuf,
    /// The folder `root` sits in (`.orchestrator/` or the data dir): link checks start here.
    base: PathBuf,
    idx: Mutex<Option<(Stamp, Bm25)>>,
    write: Mutex<()>,
}

// ---------------------------------------------------------------- paths

fn is_reserved(name: &str) -> bool {
    // Windows ignores trailing spaces and everything after the first dot when it picks a device name.
    let stem = name.split('.').next().unwrap_or("").trim_end().to_uppercase();
    if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") {
        return true;
    }
    let num = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT"));
    num.is_some_and(|n| {
        let mut c = n.chars();
        matches!((c.next(), c.next()), (Some('1'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}'), None))
    })
}

/// `YYYY-MM-DD` and nothing else (a plain value that can't carry a newline).
fn is_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10
        && b.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() })
        && matches!((b[5] - b'0') * 10 + (b[6] - b'0'), 1..=12)
        && matches!((b[8] - b'0') * 10 + (b[9] - b'0'), 1..=31)
}

/// The checked path of `rel` inside the Brain folder `root`: relative, no `..`, no drive,
/// UNC or stream (`:`) syntax, no reserved device names, no trailing dot or space, a `.md`
/// file, not one of the app's own files, not in `.obsidian/`, and never through a link.
pub fn guard(root: &Path, rel: &str) -> Result<PathBuf, String> {
    let bad = |why: &str| Err(format!("{rel:?} is not a usable note path: {why}"));
    if rel.contains(':') {
        return bad("no ':' allowed");
    }
    if rel.chars().any(|c| c.is_control() || "<>\"|?*".contains(c)) {
        return bad("characters Windows can't keep in a file name");
    }
    let path = tasks::confined_under(root, rel)?;
    let comps: Vec<String> = Path::new(rel).components().filter_map(|c| match c {
        std::path::Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
        _ => None,
    }).collect();
    if comps.is_empty() {
        return bad("empty");
    }
    for c in &comps {
        if is_reserved(c) {
            return bad("reserved device name");
        }
        if c.ends_with('.') || c.ends_with(' ') {
            return bad("trailing dot or space");
        }
        if c.eq_ignore_ascii_case(".obsidian") {
            return bad(".obsidian is the editor's own folder");
        }
    }
    if !rel.to_ascii_lowercase().ends_with(".md") {
        return bad("only .md notes");
    }
    if comps.len() == 1 && ["index.md", "brain.md", "log.md"].contains(&comps[0].to_ascii_lowercase().as_str()) {
        return bad("that file belongs to the app");
    }
    tasks::no_links_under(root, &path)?;
    Ok(path)
}

pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = vault::redact_clip(out.trim_matches('-'), Shape::AsIs, Cut::Chars(80)).0;
    let mut out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        out = "note".into();
    }
    if is_reserved(&out) {
        out.push_str("-note");
    }
    out
}

pub(crate) fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// About 4 characters per token.
pub fn tokens(s: &str) -> usize {
    s.chars().count().div_ceil(4)
}

// ---------------------------------------------------------------- secrets

/// Whether `s` holds something that looks like a secret: a saved vault value, or a
/// common credential shape. Returns which detector fired.
pub fn secret_like(s: &str) -> Option<&'static str> {
    if vault::redact(s) != s {
        return Some("a saved secret");
    }
    generic_secret(s)
}

fn generic_secret(s: &str) -> Option<&'static str> {
    if s.contains("-----BEGIN ") && s.contains("PRIVATE KEY") {
        return Some("a private key");
    }
    let word_ch = |c: char| c.is_ascii_alphanumeric() || "_-.:".contains(c);
    for raw in s.split(|c: char| !word_ch(c)) {
        let t = raw.trim_matches(|c| c == '.' || c == ':');
        let all = |x: &str, f: fn(char) -> bool| x.chars().all(f);
        let key_ch: fn(char) -> bool = |c| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        for p in ["sk-", "sk_"] {
            if let Some(rest) = t.strip_prefix(p) {
                if t.len() >= 20 && all(rest, key_ch) {
                    return Some("an API key");
                }
            }
        }
        if t.len() == 39 && t.strip_prefix("AIza").is_some_and(|r| all(r, key_ch)) {
            return Some("an API key");
        }
        for p in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
            if t.len() >= 20 && t.strip_prefix(p).is_some_and(|r| all(r, key_ch)) {
                return Some("a GitHub token");
            }
        }
        if t.starts_with("github_pat_") && t.len() >= 30 {
            return Some("a GitHub token");
        }
        if t.len() == 20 && (t.starts_with("AKIA") || t.starts_with("ASIA")) && all(t, |c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
            return Some("a cloud access key ID");
        }
        if t.len() >= 20 && ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-", "xapp-"].iter().any(|p| t.starts_with(p)) {
            return Some("a chat-app bot token");
        }
        if let Some((id, tok)) = t.split_once(':') {
            if (8..=10).contains(&id.len()) && all(id, |c| c.is_ascii_digit()) && tok.len() >= 35 && all(tok, key_ch) {
                return Some("a chat-app bot token");
            }
        }
        let parts: Vec<&str> = t.split('.').collect();
        if parts.len() == 3 {
            if t.starts_with("eyJ") && t.len() >= 30 && parts.iter().all(|p| p.len() >= 2 && all(p, key_ch)) {
                return Some("a JWT");
            }
            if t.starts_with(['M', 'N', 'O']) && parts[0].len() >= 23 && parts[1].len() >= 6 && parts[2].len() >= 27 && parts.iter().all(|p| all(p, key_ch)) {
                return Some("a chat-app bot token");
            }
        }
    }
    // password|token|secret|api_key = <16+ chars>
    let lower = s.to_ascii_lowercase();
    for kw in ["password", "passwd", "token", "secret", "api_key", "api-key", "apikey"] {
        for (i, _) in lower.match_indices(kw) {
            let mut j = i + kw.len();
            let b = lower.as_bytes();
            while j < b.len() && (b[j] == b'"' || b[j] == b'\'' || b[j] == b' ' || b[j] == b'\t') {
                j += 1;
            }
            if j < b.len() && (b[j] == b'=' || b[j] == b':') {
                j += 1;
                while j < b.len() && (b[j] == b'"' || b[j] == b'\'' || b[j] == b' ' || b[j] == b'\t') {
                    j += 1;
                }
                let run = s.as_bytes().iter().skip(j).take_while(|c| c.is_ascii_alphanumeric() || b"_-+/=.".contains(c)).count();
                if run >= 16 {
                    return Some("a credential assignment");
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------- note format

fn jstr(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

fn jlist(v: &[String]) -> String {
    serde_json::to_string(v).unwrap_or_else(|_| "[]".into())
}

pub fn render(n: &Note) -> String {
    let mut o = String::from("---\n");
    o += &format!("title: {}\ntype: {}\ntags: {}\ncreated: {}\nupdated: {}\nsource: {}\nconfidence: {}\nvisibility: {}\npinned: {}\n",
        jstr(&n.title), n.kind.name(), jlist(&n.tags), n.created, n.updated, jstr(&n.source),
        if n.confidence == Confidence::Inferred { "inferred" } else { "stated" }, n.visibility.name(), n.pinned);
    if let Some(e) = &n.expires {
        o += &format!("expires: {e}\n");
    }
    o += &format!("supersedes: {}\n---\n", jlist(&n.supersedes));
    o + &n.body
}

fn scalar(v: &str) -> String {
    let v = v.trim();
    if v.starts_with('"') {
        if let Ok(s) = serde_json::from_str::<String>(v) {
            return s;
        }
    }
    v.trim_matches(|c| c == '"' || c == '\'').to_string()
}

fn list(v: &str) -> Vec<String> {
    let v = v.trim();
    if let Ok(l) = serde_json::from_str::<Vec<String>>(v) {
        return l;
    }
    v.trim_start_matches('[').trim_end_matches(']').split(',').map(scalar).filter(|s| !s.is_empty()).collect()
}

/// Parse a note file. Lenient for notes made in an editor: no frontmatter means the title
/// is the file name and the kind comes from the folder.
pub fn parse(text: &str, rel: &str) -> Note {
    let folder_kind = rel.split('/').next().and_then(Kind::parse).unwrap_or_default();
    let stem = rel.rsplit('/').next().unwrap_or(rel).trim_end_matches(".md").to_string();
    let mut n = Note { title: stem, kind: folder_kind, ..Default::default() };
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = text.strip_prefix("---\r\n").or_else(|| text.strip_prefix("---\n"));
    let Some(rest) = rest else {
        n.body = text.to_string();
        return n;
    };
    let mut lines = rest.split_inclusive('\n');
    let mut closed = false;
    for line in lines.by_ref() {
        if line.trim_end() == "---" {
            closed = true;
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            match k.trim() {
                "title" => n.title = scalar(v),
                "type" => n.kind = Kind::parse(&scalar(v)).unwrap_or(folder_kind),
                "tags" => n.tags = list(v),
                "created" => n.created = Some(scalar(v)).filter(|d| is_date(d)).unwrap_or_default(),
                "updated" => n.updated = Some(scalar(v)).filter(|d| is_date(d)).unwrap_or_default(),
                "source" => n.source = scalar(v),
                "confidence" => n.confidence = if scalar(v) == "inferred" { Confidence::Inferred } else { Confidence::Stated },
                "visibility" => n.visibility = Visibility::parse(&scalar(v)),
                "pinned" => n.pinned = scalar(v) == "true",
                "expires" => n.expires = Some(scalar(v)).filter(|d| is_date(d)),
                "supersedes" => n.supersedes = list(v),
                _ => {}
            }
        }
    }
    // Unterminated frontmatter: the whole file is the body.
    n.body = if closed { lines.collect() } else { text.to_string() };
    n
}

fn hook(body: &str) -> String {
    let line = body.lines().map(|l| l.trim().trim_start_matches('#').trim()).find(|l| !l.is_empty()).unwrap_or("");
    vault::redact_line(line, Shape::OneLine, 100)
}

/// Whether `name` (a title or slug, as in a `[[link]]` or a read) means the note at `rel`.
pub(crate) fn names_note(rel: &str, n: &Note, name: &str) -> bool {
    n.title.to_lowercase() == name.to_lowercase() || rel.rsplit('/').next().is_some_and(|f| f.trim_end_matches(".md") == slug(name))
}

/// `[[Name]]` and `[[Name|alias]]` targets in a body.
pub(crate) fn wikilinks(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    for seg in body.split("[[").skip(1) {
        let Some((inner, _)) = seg.split_once("]]") else { continue };
        if !inner.contains('\n') {
            let name = inner.split(['|', '#']).next().unwrap_or("").trim();
            if !name.is_empty() {
                out.push(name.to_string());
            }
        }
    }
    out
}

// ---------------------------------------------------------------- BM25

struct DocEntry {
    rel: String,
    title: String,
    kind: Kind,
    hook: String,
    body: String,
    tf: HashMap<String, f32>,
    len: f32,
}

#[derive(Default)]
struct Bm25 {
    docs: Vec<DocEntry>,
    df: HashMap<String, usize>,
    avg: f32,
}

fn terms(s: &str) -> Vec<String> {
    s.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_string).collect()
}

impl Bm25 {
    fn build(notes: Vec<(String, Note)>) -> Bm25 {
        let mut b = Bm25::default();
        for (rel, n) in notes {
            let mut tf: HashMap<String, f32> = HashMap::new();
            for (text, w) in [(n.title.clone(), 3.0), (n.tags.join(" "), 2.0), (n.body.clone(), 1.0)] {
                for t in terms(&text) {
                    *tf.entry(t).or_default() += w;
                }
            }
            let len = tf.values().sum::<f32>();
            for t in tf.keys() {
                *b.df.entry(t.clone()).or_default() += 1;
            }
            b.docs.push(DocEntry { hook: hook(&n.body), rel, title: n.title, kind: n.kind, body: n.body, tf, len });
        }
        b.avg = if b.docs.is_empty() { 1.0 } else { (b.docs.iter().map(|d| d.len).sum::<f32>() / b.docs.len() as f32).max(1.0) };
        b
    }

    fn search(&self, q: &str, limit: usize) -> Vec<Hit> {
        let qt = terms(q);
        let n = self.docs.len() as f32;
        let mut hits: Vec<Hit> = Vec::new();
        for d in &self.docs {
            let mut score = 0.0f32;
            for t in &qt {
                let f = d.tf.get(t).copied().unwrap_or(0.0);
                if f == 0.0 {
                    continue;
                }
                let df = *self.df.get(t).unwrap_or(&1) as f32;
                let idf = ((n - df + 0.5) / (df + 0.5) + 1.0).ln();
                score += idf * f * 2.2 / (f + 1.2 * (0.25 + 0.75 * d.len / self.avg));
            }
            if score <= 0.0 {
                continue;
            }
            let line = d.body.lines().find(|l| terms(l).iter().any(|w| qt.contains(w))).unwrap_or(&d.hook);
            let snippet = vault::redact_line(line.trim(), Shape::OneLine, 160);
            hits.push(Hit { title: redact_field(&d.title), rel: redact_field(&d.rel), kind: d.kind, snippet, score });
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
        hits.into_iter().take(limit).collect()
    }
}

// ---------------------------------------------------------------- Brain

const BRAIN_MD: &str = "# Brain\n\nNotes the assistant keeps about this scope. One Markdown file per note, grouped in folders by type:\n\
rules, decisions, how-to, gotchas, facts, people, glossary. `INDEX.md` is regenerated after every write and `log.md` records changes.\n\
You can edit these files in any editor; changes are picked up on the next read.\n";

impl Brain {
    pub fn open(scope: &Scope) -> Result<Brain, String> {
        let (base, root) = match scope {
            Scope::Workspace(ws) => {
                let marker = tasks::prepare(ws, "brain/BRAIN.md")?;
                let root = marker.parent().map(Path::to_path_buf).ok_or("no brain folder")?;
                (ws.join(tasks::DIR), root)
            }
            Scope::Central(data) => {
                let root = data.join("brain");
                tasks::no_links_under(data, &root)?;
                std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
                tasks::no_links_under(data, &root)?;
                (data.clone(), root)
            }
        };
        let b = Brain { root, base, idx: Mutex::new(None), write: Mutex::new(()) };
        b.check_root()?;
        for k in Kind::ALL {
            std::fs::create_dir_all(b.root.join(k.folder())).map_err(|e| e.to_string())?;
        }
        std::fs::create_dir_all(b.root.join("archive")).map_err(|e| e.to_string())?;
        let brain_md = b.root.join("BRAIN.md");
        if std::fs::symlink_metadata(&brain_md).is_err() {
            crate::durable::write_atomic(&brain_md, BRAIN_MD.as_bytes()).map_err(|e| e.to_string())?;
        }
        b.check_root()?;
        Ok(b)
    }

    /// The Brain folder (for `obsidian_uri`).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Like `open`, but never writes: `None` when the Brain folder doesn't exist yet (no folders,
    /// `BRAIN.md` or `.gitignore` are created). For the window's reads.
    pub fn open_read(scope: &Scope) -> Result<Option<Brain>, String> {
        let (base, root) = match scope {
            Scope::Workspace(ws) => (ws.join(tasks::DIR), ws.join(tasks::DIR).join("brain")),
            Scope::Central(data) => (data.clone(), data.join("brain")),
        };
        tasks::no_links_under(&base, &root)?;
        if !root.is_dir() {
            return Ok(None);
        }
        Ok(Some(Brain { root, base, idx: Mutex::new(None), write: Mutex::new(()) }))
    }

    fn check_root(&self) -> Result<(), String> {
        tasks::no_links_under(&self.base, &self.root)
    }

    fn path(&self, rel: &str) -> Result<PathBuf, String> {
        let p = guard(&self.root, rel)?;
        tasks::no_links_under(&self.base, &p)?;
        Ok(p)
    }

    /// `(rel, path, mtime ns, len)` of every note file, one level under each type folder.
    fn files(&self) -> Vec<(String, PathBuf, u128, u64)> {
        let mut out = Vec::new();
        if self.check_root().is_err() {
            return out;
        }
        for k in Kind::ALL {
            let dir = self.root.join(k.folder());
            if tasks::no_links_under(&self.base, &dir).is_err() {
                continue;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
                if !m.is_file() || !name.to_ascii_lowercase().ends_with(".md") || m.len() > FILE_MAX_BYTES {
                    continue;
                }
                let mt = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
                out.push((format!("{}/{name}", k.folder()), e.path(), mt, m.len()));
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }

    fn stamp(files: &[(String, PathBuf, u128, u64)]) -> Stamp {
        (files.len(), files.iter().map(|f| f.2).max().unwrap_or(0), files.iter().map(|f| f.3).sum())
    }

    fn load(&self, rel: &str) -> Result<Note, String> {
        let p = self.path(rel)?;
        let m = std::fs::symlink_metadata(&p).map_err(|_| format!("no note {rel:?}"))?;
        if !m.is_file() || m.len() > FILE_MAX_BYTES {
            return Err(format!("{rel:?} is not a readable note"));
        }
        let text = std::fs::read_to_string(&p).map_err(|e| format!("can't read {rel}: {e}"))?;
        Ok(parse(&text, rel))
    }

    pub fn list(&self) -> Vec<(String, Note)> {
        Self::read_all(&self.files())
    }

    fn read_all(files: &[(String, PathBuf, u128, u64)]) -> Vec<(String, Note)> {
        files.iter().filter_map(|(rel, p, _, _)| {
            let text = std::fs::read_to_string(p).ok()?;
            Some((rel.clone(), parse(&text, rel)))
        }).collect()
    }

    pub fn search(&self, q: &str, limit: usize) -> Vec<Hit> {
        let files = self.files();
        let stamp = Self::stamp(&files);
        let mut g = self.idx.lock().unwrap();
        if g.as_ref().map(|(s, _)| *s) != Some(stamp) {
            *g = Some((stamp, Bm25::build(Self::read_all(&files))));
        }
        g.as_ref().map(|(_, b)| b.search(q, limit)).unwrap_or_default()
    }

    /// A note by relative path (`decisions/x.md`) or by title / slug.
    pub fn read(&self, rel_or_title: &str) -> Result<Note, String> {
        let q = rel_or_title.trim();
        let rel = if q.to_ascii_lowercase().ends_with(".md") {
            q.to_string()
        } else {
            self.resolve(q).ok_or_else(|| format!("no note titled {q:?}"))?
        };
        let mut n = self.load(&rel)?;
        n.body = vault::redact_clip(&n.body, Shape::AsIs, Cut::Chars(NOTE_MAX_CHARS)).0;
        n.title = redact_field(&n.title);
        n.source = redact_field(&n.source);
        n.tags = n.tags.iter().map(|t| redact_field(t)).collect();
        n.supersedes = n.supersedes.iter().map(|t| redact_field(t)).collect();
        Ok(n)
    }

    fn resolve(&self, name: &str) -> Option<String> {
        self.list().into_iter().find(|(rel, n)| names_note(rel, n, name)).map(|(rel, _)| rel)
    }

    fn log(&self, line: &str) {
        use std::io::Write;
        let p = self.root.join("log.md");
        if matches!(std::fs::symlink_metadata(&p), Ok(m) if m.file_type().is_symlink()) {
            return;
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&p) {
            let _ = writeln!(f, "- {} {line}", chrono::Local::now().format("%Y-%m-%d %H:%M"));
        }
    }

    pub fn write(&self, n: &Note) -> Result<String, WriteError> {
        let title = n.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Err(WriteError::Path("a note needs a title".into()));
        }
        if (!n.created.is_empty() && !is_date(&n.created)) || n.expires.as_deref().is_some_and(|e| !is_date(e)) {
            return Err(WriteError::BadField("created and expires must be YYYY-MM-DD".into()));
        }
        let all = [title.as_str(), &n.tags.join(" "), &n.body, &n.source, &n.supersedes.join(" "), &n.created, n.expires.as_deref().unwrap_or("")].join("\n");
        if let Some(which) = secret_like(&all) {
            self.log("refused: looks like a secret");
            return Err(WriteError::Secret(which));
        }
        let len = n.body.chars().count();
        if len > NOTE_MAX_CHARS {
            return Err(WriteError::TooLong(len));
        }
        let rel = format!("{}/{}.md", n.kind.folder(), slug(&title));
        let _g = self.write.lock().unwrap();
        let path = self.path(&rel).map_err(WriteError::Path)?;
        let known: Vec<(String, Note)> = self.list();
        let me = slug(&title);
        for l in wikilinks(&n.body).into_iter().chain(n.supersedes.iter().cloned()) {
            if slug(&l) != me && !known.iter().any(|(r, k)| names_note(r, k, &l)) {
                return Err(WriteError::BrokenLink(l));
            }
        }
        let mut note = n.clone();
        note.title = title;
        let existing = known.iter().find(|(r, _)| *r == rel).map(|(_, k)| k);
        note.created = match existing {
            Some(k) if !k.created.is_empty() => k.created.clone(),
            _ if !n.created.is_empty() => n.created.clone(),
            _ => today(),
        };
        note.updated = today();
        self.store(&path, &note)?;
        self.log(&format!("wrote {rel}"));
        // A title is one name across the type folders (reads and [[links]] resolve by it), so a
        // type change must not leave the old copy behind. Only the same writer's own copy goes:
        // same non-empty source, and never a thread's pinned note.
        let thread = note.source.starts_with("thread:");
        for (r, k) in known.iter().filter(|(r, k)| *r != rel && (slug(&k.title) == me || r.rsplit('/').next() == Some(&format!("{me}.md")))) {
            if !note.source.is_empty() && k.source == note.source && !(thread && k.pinned) {
                if let Ok(old) = self.path(r) {
                    if std::fs::remove_file(old).is_ok() {
                        self.log(&format!("moved {r} to {rel}"));
                        self.regen_index();
                    }
                }
            }
        }
        Ok(rel)
    }

    fn store(&self, path: &Path, note: &Note) -> Result<(), WriteError> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| WriteError::Io(e.to_string()))?;
        }
        tasks::no_links_under(&self.base, path).map_err(WriteError::Path)?;
        crate::durable::write_atomic(path, render(note).as_bytes()).map_err(|e| WriteError::Io(e.to_string()))?;
        self.regen_index();
        Ok(())
    }

    pub fn set_pinned(&self, rel: &str, pinned: bool) -> Result<(), String> {
        let _g = self.write.lock().unwrap();
        let path = self.path(rel)?;
        let mut n = self.load(rel)?;
        n.pinned = pinned;
        n.updated = today();
        self.store(&path, &n).map_err(|e| e.to_string())?;
        self.log(&format!("{} {rel}", if pinned { "pinned" } else { "unpinned" }));
        Ok(())
    }

    /// Move a note out of its type folder into `archive/` (kept on disk, out of every read, search
    /// and index). Only the tidy's approved items call it. Never overwrites an archived file.
    pub fn archive(&self, rel: &str) -> Result<String, String> {
        let _g = self.write.lock().unwrap();
        let from = self.path(rel)?;
        let m = std::fs::symlink_metadata(&from).map_err(|_| format!("no note {rel:?}"))?;
        if !m.is_file() {
            return Err(format!("{rel:?} is not a note"));
        }
        let name = rel.rsplit('/').next().unwrap_or(rel).trim_end_matches(".md");
        let dir = self.root.join("archive");
        tasks::no_links_under(&self.base, &dir)?;
        let mut to_rel = format!("archive/{name}.md");
        let mut n = 1;
        while std::fs::symlink_metadata(self.root.join(&to_rel)).is_ok() {
            n += 1;
            to_rel = format!("archive/{name}-{n}.md");
        }
        let to = self.root.join(&to_rel);
        tasks::no_links_under(&self.base, &to)?;
        std::fs::rename(&from, &to).map_err(|e| format!("can't archive {rel}: {e}"))?;
        self.log(&format!("archived {rel} to {to_rel}"));
        self.regen_index();
        Ok(to_rel)
    }

    fn regen_index(&self) {
        let mut notes = self.list();
        notes.sort_by(|a, b| b.1.pinned.cmp(&a.1.pinned).then(a.1.kind.folder().cmp(b.1.kind.folder())).then(a.1.title.cmp(&b.1.title)));
        let mut o = String::from("# Index\n\nRegenerated by the app after every write; don't edit.\n");
        let mut last = "";
        for (_, n) in &notes {
            let f = n.kind.folder();
            if f != last {
                o += &format!("\n## {f}\n");
                last = f;
            }
            o += &format!("- [[{}]]{} — {}\n", n.title, if n.pinned { " (pinned)" } else { "" }, hook(&n.body));
        }
        let p = self.root.join("INDEX.md");
        if !matches!(std::fs::symlink_metadata(&p), Ok(m) if m.file_type().is_symlink()) {
            let _ = crate::durable::write_atomic(&p, o.as_bytes());
        }
    }

    /// Of the notes `keep` accepts (by path and note): pinned titles plus the 30 most recently
    /// updated, one line each with its hook.
    pub fn index_slice_where(&self, max_tokens: usize, keep: &dyn Fn(&str, &Note) -> bool) -> String {
        let mut notes: Vec<(String, Note)> = self.list().into_iter().filter(|(r, n)| keep(r, n)).collect();
        notes.sort_by(|a, b| b.1.updated.cmp(&a.1.updated).then(a.1.title.cmp(&b.1.title)));
        let mut pick: Vec<&(String, Note)> = notes.iter().filter(|(_, n)| n.pinned).collect();
        pick.extend(notes.iter().filter(|(_, n)| !n.pinned).take(30));
        let mut out = String::new();
        for (rel, n) in pick {
            let line = vault::redact_line(&format!("- {}{} [{rel}]: {}", n.title, if n.pinned { " (pinned)" } else { "" }, hook(&n.body)), Shape::OneLine, 220);
            if tokens(&out) + tokens(&line) + 1 > max_tokens {
                break;
            }
            out += &line;
            out.push('\n');
        }
        out
    }
}

// ---------------------------------------------------------------- budget, snapshots

/// The notes that are a workspace's brief, rules and tuning (one note each, always in the
/// prompt while pinned): (type, title). `brain_convert`'s Whole rows use these.
pub const WHOLE: [(Kind, &str); 3] = [(Kind::Fact, "Project brief"), (Kind::Rule, "Project rules"), (Kind::HowTo, "Tuning notes")];

pub fn whole_rel(kind: Kind, title: &str) -> String {
    format!("{}/{}.md", kind.folder(), slug(title))
}

pub fn is_whole(rel: &str) -> bool {
    WHOLE.iter().any(|(k, t)| whole_rel(*k, t) == rel)
}

/// A lesson note: tagged `lesson` or `lesson-*`. Lessons are outside `budget`.
pub fn is_lesson(n: &Note) -> bool {
    n.tags.iter().any(|t| t.eq_ignore_ascii_case("lesson") || t.to_ascii_lowercase().starts_with("lesson-"))
}

/// An old list field's pinned mirror (`import:`/`wrapper:` source, not a `WHOLE` note): a
/// backup that conversion archives, never charged or listed (its lessons render one by one).
pub fn is_mirror(rel: &str, n: &Note) -> bool {
    (n.source.starts_with("import:") || n.source.starts_with("wrapper:")) && !is_whole(rel)
}

/// Who reads the pinned notes being charged.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Audience {
    /// An orchestrator or the Command chat: every pinned note.
    Orchestrator,
    /// A thread's rules: pinned notes of type rule only.
    Rules,
}

/// What `budget` decided: paths within the limit, in order, and those past it. The prompt
/// carries both (nothing is left out, user decision 12-12); `over` only triggers a tidy.
#[derive(Debug, Default, PartialEq)]
pub struct Budget {
    /// Tokens of everything kept.
    pub used: usize,
    /// Tokens of everything charged, kept or not.
    pub need: usize,
    pub kept: Vec<String>,
    pub over: Vec<String>,
}

/// The cost of a pinned note as a prompt section (heading plus body, redacted).
pub fn note_tokens(n: &Note) -> usize {
    tokens(&vault::redact(&n.title)) + 8 + tokens(&vault::redact(n.body.trim()))
}

/// The one budget: which pinned notes of one Brain fit this audience's limit. Only what
/// the prompt carries is charged: lessons (always in full, outside every budget) and notes the
/// audience doesn't get, and old list mirrors, are skipped. In a workspace Brain the brief,
/// rules and tuning notes (`WHOLE`) come first and are never over; in the central Brain
/// (`central`) a note at such a path is an ordinary note and is charged like the rest. The
/// rest are kept by type and title while they fit, the others go to `over`. Used by the prompt
/// (which renders both), the over-budget check and
/// the tidy scan, so they give one answer.
pub fn budget(notes: &[(String, Note)], audience: Audience, limit: usize, central: bool) -> Budget {
    let charged = |r: &str, n: &Note| n.pinned && !is_lesson(n) && !is_mirror(r, n) && (audience == Audience::Orchestrator || n.kind == Kind::Rule);
    let fixed_at = |r: &str| !central && is_whole(r);
    let mut fixed: Vec<&(String, Note)> = notes.iter().filter(|(r, n)| charged(r, n) && fixed_at(r)).collect();
    fixed.sort_by_key(|(r, _)| WHOLE.iter().position(|(k, t)| whole_rel(*k, t) == *r));
    let mut rest: Vec<&(String, Note)> = notes.iter().filter(|(r, n)| charged(r, n) && !fixed_at(r)).collect();
    rest.sort_by(|a, b| a.1.kind.folder().cmp(b.1.kind.folder()).then(a.1.title.cmp(&b.1.title)));
    let mut out = Budget::default();
    for (r, n) in fixed {
        out.used += note_tokens(n);
        out.need += note_tokens(n);
        out.kept.push(r.clone());
    }
    for (r, n) in rest {
        let t = note_tokens(n);
        out.need += t;
        if out.used + t > limit {
            out.over.push(r.clone());
            continue;
        }
        out.used += t;
        out.kept.push(r.clone());
    }
    out
}

/// Copy every note file of the Brain at `root` to `<data>/brain-snapshots/<scope>-<stamp>/`
/// (same folder layout, `.md` files only, links skipped), then keep the newest
/// `SNAPSHOTS_KEPT` of that scope. `scope` names the Brain (`central`, `ws-...`). Returns the
/// snapshot folder.
pub fn snapshot(root: &Path, data: &Path, scope: &str) -> Result<PathBuf, String> {
    let base = data.join("brain-snapshots");
    tasks::no_links_under(data, &base)?;
    std::fs::create_dir_all(&base).map_err(|e| e.to_string())?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let mut dir = base.join(format!("{scope}-{stamp}"));
    let mut n = 1;
    while std::fs::symlink_metadata(&dir).is_ok() {
        n += 1;
        dir = base.join(format!("{scope}-{stamp}-{n}"));
    }
    fn copy(from: &Path, to: &Path) -> Result<(), String> {
        for e in std::fs::read_dir(from).map_err(|e| e.to_string())?.flatten() {
            let Ok(m) = std::fs::symlink_metadata(e.path()) else { continue };
            let name = e.file_name();
            if m.is_dir() && name != ".obsidian" {
                copy(&e.path(), &to.join(&name))?;
            } else if m.is_file() && e.path().extension().is_some_and(|x| x.eq_ignore_ascii_case("md")) {
                std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
                std::fs::copy(e.path(), to.join(&name)).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    copy(root, &dir)?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let prefix = format!("{scope}-");
    let mut all: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&base).map_err(|e| e.to_string())?.flatten()
        .filter(|e| e.file_name().to_string_lossy().strip_prefix(&prefix).is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())))
        .filter(|e| std::fs::symlink_metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .map(|e| (e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), e.path())).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    for (_, old) in all.into_iter().skip(SNAPSHOTS_KEPT) {
        let _ = std::fs::remove_dir_all(old);
    }
    Ok(dir)
}

// ---------------------------------------------------------------- git switch, Obsidian

/// Turn "commit Brain notes" on or off by rewriting `.orchestrator/.gitignore`, only when
/// it holds exactly the app's own content; anything else is the user's and is left alone.
pub fn set_commit(ws_root: &Path, on: bool) -> Result<(), String> {
    let dir = ws_root.join(tasks::DIR);
    let p = dir.join(".gitignore");
    tasks::no_links_under(&dir, &p)?;
    let want = if on { OURS_GITIGNORE } else { "*\n" };
    match std::fs::read_to_string(&p) {
        Ok(cur) if cur == "*\n" || cur == OURS_GITIGNORE => {
            if cur == want {
                return Ok(());
            }
        }
        Ok(_) => return Err(format!("{} has your own rules; the app won't overwrite it. Edit it by hand", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            tasks::no_links_under(&dir, &p)?;
        }
        Err(e) => return Err(e.to_string()),
    }
    crate::durable::write_atomic(&p, want.as_bytes()).map_err(|e| e.to_string())
}

fn pct(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            o += &format!("%{b:02X}");
        }
    }
    o
}

/// `obsidian://open?path=<encoded absolute path>` for the vault folder or one note in it.
pub fn obsidian_uri(root: &Path, rel: Option<&str>) -> Result<String, String> {
    let path = match rel {
        Some(r) => guard(root, r)?,
        None => root.to_path_buf(),
    };
    // The Brain folder and its parent (`.orchestrator` or the data folder), then the path.
    tasks::no_links_under(root.parent().unwrap_or(root), &path)?;
    Ok(format!("obsidian://open?path={}", pct(&path.to_string_lossy().replace('\\', "/"))))
}

#[cfg(test)]
#[path = "brain_tests.rs"]
pub(crate) mod tests;
