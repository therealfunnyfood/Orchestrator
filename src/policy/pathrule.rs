//! The one path rule of a shared workspace (docs/plan-shared-workspaces-v2.md §2.7, ported
//! from the 0.9.0 path rule): every file path a shared session touches goes through
//! `shared_path`, which refuses
//! whenever it can't decide. Order matters and each step is its own guard:
//! (a0) a lexical gate that opens nothing (UNC, device and verbatim prefixes, other drives,
//! drive- or root-relative paths, anything not under the root after folding `.`/`..` as
//! text); (a) Windows aliases refused before resolving (8.3 names, trailing dots or spaces,
//! streams, device names); (b) only then the OS's final path (links, junctions, long names)
//! compared component-wise with the resolved root; (c) deny names matched case-blind (§5.3).
//!
//! Matching is an allowlist in spirit: a path passes only when every check positively
//! succeeds. A false refusal is cheap; a false allow is not.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf, Prefix};

/// What the caller will do with the path: reads see the read-deny names, writes see both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Read,
    Write,
}

/// One shared workspace's limits: its root, and absolute folders or files reads never
/// reach even when they sit under the root (other workspaces' roots, the app's data dir,
/// the Claude config and the home credential files, §5.3 read-deny).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scope {
    pub root: PathBuf,
    pub read_deny: Vec<PathBuf>,
}

/// How a checked path is turned into the file the OS would open (step b). The real one asks
/// Windows; tests pass one that panics, to prove the lexical gate runs first.
pub trait Resolve {
    /// The final path of `p`, or of its nearest existing parent with the missing normal
    /// parts appended. `p` is absolute and already folded.
    fn final_path(&self, p: &Path) -> Result<PathBuf, String>;
}

/// The OS resolver: `std::fs::canonicalize` opens a handle (backup semantics, so folders
/// too) and asks `GetFinalPathNameByHandleW`, which follows symlinks and junctions and
/// expands short names.
pub struct Os;

impl Resolve for Os {
    fn final_path(&self, p: &Path) -> Result<PathBuf, String> {
        let mut rest: Vec<std::ffi::OsString> = Vec::new();
        let mut cur = p.to_path_buf();
        loop {
            match std::fs::canonicalize(&cur) {
                Ok(c) => return Ok(rest.iter().rev().fold(c, |acc, n| acc.join(n))),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    // Something here that exists but can't be followed is a link or reparse
                    // point whose target is gone (review HIGH-1): the leaf or any folder walked
                    // past. Only a part that is truly absent may be appended; any other answer
                    // refuses (fail closed).
                    match std::fs::symlink_metadata(&cur) {
                        Err(m) if m.kind() == std::io::ErrorKind::NotFound => {}
                        Ok(_) => return Err("a link or junction whose target doesn't exist".into()),
                        Err(m) => return Err(format!("the path can't be resolved ({m})")),
                    }
                    // Only normal parts are ever appended (the path was folded as text).
                    let name = cur.file_name().ok_or("nothing on this path exists")?.to_os_string();
                    rest.push(name);
                    cur = cur.parent().ok_or("nothing on this path exists")?.to_path_buf();
                }
                Err(e) => return Err(format!("the path can't be resolved ({e})")),
            }
        }
    }
}

/// An absolute path on a drive: the drive letter (upper case) and its parts.
#[derive(Clone, Debug, PartialEq)]
struct Parts {
    drive: char,
    names: Vec<String>,
}

impl Parts {
    fn path(&self) -> PathBuf {
        let mut p = PathBuf::from(format!("{}:\\", self.drive));
        for n in &self.names {
            p.push(n);
        }
        p
    }

    /// The parts below `root`, compared component by component with `same`, or None.
    fn below<'a>(&'a self, root: &Parts, same: fn(&str, &str) -> bool) -> Option<&'a [String]> {
        if self.drive != root.drive || self.names.len() < root.names.len() {
            return None;
        }
        let ok = root.names.iter().zip(&self.names).all(|(a, b)| same(a, b));
        ok.then(|| &self.names[root.names.len()..])
    }
}

/// Is `b` inside the root's name `a` as typed: the same chars, ASCII letters in any case (NTFS
/// always folds those). Never a 1-to-n case map: `Straße` and `STRASSE` are two folders on
/// NTFS (review-share-s2box MED-1), so a non-ASCII case difference is refused (a false refusal).
fn same_typed(a: &str, b: &str) -> bool {
    a.chars().count() == b.chars().count() && a.chars().zip(b.chars()).all(|(x, y)| x == y || x.eq_ignore_ascii_case(&y))
}

/// The resolved root and the resolved path both come from the OS with their names as stored:
/// the same folder is spelled the same, so they compare exactly (a case-sensitive folder's
/// `WS` sibling is never `ws`).
fn same_resolved(a: &str, b: &str) -> bool {
    a == b
}

/// Read-deny folders compare as widely as possible: matching too much only refuses more.
fn same_deny(a: &str, b: &str) -> bool {
    same_typed(a, b) || fold(a) == fold(b)
}

/// A name for deny matching: upper case, Unicode-wide (matching too much only refuses more).
/// Never used to decide that a path is inside the root.
fn fold(s: &str) -> String {
    s.to_uppercase()
}

/// Characters no checked path may hold: controls, and the ones Windows refuses or treats as
/// wildcards.
fn bad_char(c: char) -> bool {
    c.is_control() || matches!(c, '"' | '<' | '>' | '|' | '*' | '?')
}

/// Step (a0): parse an absolute or relative path as text, opening nothing. Refuses UNC,
/// `//host`, `\\?\`, `\\.\` and `\??\` prefixes, drive-relative (`C:x`) and root-relative
/// (`\x`) paths. A relative path is joined to `base`. `.` and `..` are folded as text; a
/// `..` above the drive root is refused. Every raw part is also alias-checked (step a).
fn lexical(path: &str, base: &Parts) -> Result<Parts, String> {
    if path.is_empty() || path != path.trim() {
        return Err("an empty or padded path".into());
    }
    if path.chars().any(bad_char) {
        return Err("a path with control or wildcard characters".into());
    }
    let t = path.replace('/', "\\");
    if t.starts_with("\\\\") || t.starts_with("\\??\\") {
        return Err("a network, device or verbatim path".into());
    }
    let b = t.as_bytes();
    let (mut out, rest) = if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        if b.get(2) != Some(&b'\\') {
            return Err("a drive-relative path".into());
        }
        (Parts { drive: (b[0] as char).to_ascii_uppercase(), names: vec![] }, &t[3..])
    } else if t.starts_with('\\') {
        return Err("a path relative to the drive root".into());
    } else {
        (base.clone(), t.as_str())
    };
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                out.names.pop().ok_or("a path above the drive root")?;
            }
            p => {
                if let Some(why) = alias(p) {
                    return Err(format!("{why} ({p})"));
                }
                out.names.push(p.to_string());
            }
        }
    }
    Ok(out)
}

/// Windows device names, with or without an extension (`NUL.txt` is `NUL`).
const DEVICES: [&str; 27] = [
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM0", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7",
    "COM8", "COM9", "LPT0", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9", "CLOCK$",
];

/// Step (a): why this path part may name another file than it says, or None.
fn alias(part: &str) -> Option<&'static str> {
    let short = part.char_indices().any(|(i, c)| c == '~' && part[i + 1..].starts_with(|d: char| d.is_ascii_digit()));
    if short {
        return Some("an 8.3 short name");
    }
    if part.ends_with(['.', ' ']) {
        return Some("a name ending in a dot or space");
    }
    if part.contains(':') {
        return Some("an alternate data stream");
    }
    let base = fold(part.split('.').next().unwrap_or("").trim_end_matches(' '));
    // COM and LPT with superscript digits are devices too.
    let sup = (base.starts_with("COM") || base.starts_with("LPT")) && base.chars().count() == 4 && base.ends_with(['¹', '²', '³']);
    if DEVICES.contains(&base.as_str()) || sup {
        return Some("a device name");
    }
    None
}

/// §5.3 deny patterns (case-blind, any depth): a file or folder with one of these names is
/// never read or written by a shared session, and its values are redacted (envscan).
pub const DENY_PATTERNS: [&str; 15] = [
    ".env*", "*.pem", "*.key", "*.p12", "*.pfx", "id_rsa*", "id_ed25519*", "*.kdbx", ".npmrc", ".netrc",
    ".git-credentials", "credentials*", "secrets.*", "*.keystore", "service-account*.json",
];

/// Does `name` match a simple glob (`*` only), case-blind?
fn glob_match(pat: &str, name: &str) -> bool {
    let (p, n) = (fold(pat), fold(name));
    let segs: Vec<&str> = p.split('*').collect();
    if segs.len() == 1 {
        return p == n;
    }
    let (first, last) = (segs[0], segs[segs.len() - 1]);
    if !n.starts_with(first) || n.len() < first.len() + last.len() || !n.ends_with(last) {
        return false;
    }
    let mut at = first.len();
    let end = n.len() - last.len();
    for mid in &segs[1..segs.len() - 1] {
        match n[at..end].find(mid) {
            Some(i) => at += i + mid.len(),
            None => return false,
        }
    }
    true
}

/// Is this file or folder name on the deny-pattern list?
pub fn deny_name(name: &str) -> bool {
    DENY_PATTERNS.iter().any(|p| glob_match(p, name))
}

/// Dot names an edit may still write: they configure nothing that runs.
const INERT_DOT_FILES: [&str; 3] = [".gitignore", ".gitkeep", ".editorconfig"];

/// Context files the CLI loads by itself (I20): never written by a shared session, at any
/// depth, in any letter case (compared folded, as `fold` gives them).
pub const CONTEXT_FILES: [&str; 2] = ["CLAUDE.MD", "CLAUDE.LOCAL.MD"];

/// §2.7 write-deny for the parts below the root: every dot-named file or folder at any depth
/// (bar the inert files, as the last part only; R35), `HEAD` at any depth, IDE workspace
/// files, the CLI's context files (I20), and the deny patterns.
fn write_denied(rel: &[String]) -> Option<String> {
    for (i, n) in rel.iter().enumerate() {
        let last = i + 1 == rel.len();
        if n.starts_with('.') && !(last && INERT_DOT_FILES.iter().any(|f| fold(f) == fold(n))) {
            return Some(format!("{n} is a dot-named file or folder"));
        }
        let f = fold(n);
        if f == "HEAD" {
            return Some("a file named HEAD".into());
        }
        if CONTEXT_FILES.contains(&f.as_str()) {
            return Some(format!("{n} is a file the CLI loads as context"));
        }
        if f.ends_with(".CODE-WORKSPACE") || f.ends_with(".SUBLIME-PROJECT") {
            return Some(format!("{n} is an editor workspace file"));
        }
    }
    None
}

fn read_denied(rel: &[String]) -> Option<String> {
    rel.iter().find(|n| deny_name(n)).map(|n| format!("{n} matches a secret-file pattern"))
}

/// Step (c) on one view of the path (the text or the resolved one).
fn denied(rel: &[String], access: Access) -> Option<String> {
    read_denied(rel).or_else(|| if access == Access::Write { write_denied(rel) } else { None })
}

/// A resolved path back as drive parts: only `C:\…` and `\\?\C:\…`; anything else (a share,
/// a device, a volume GUID) is refused.
fn from_resolved(p: &Path) -> Result<Parts, String> {
    let mut comps = p.components();
    let drive = match comps.next() {
        Some(Component::Prefix(x)) => match x.kind() {
            Prefix::Disk(d) | Prefix::VerbatimDisk(d) => (d as char).to_ascii_uppercase(),
            _ => return Err("the path resolves off this drive (a share or device)".into()),
        },
        _ => return Err("the resolved path has no drive".into()),
    };
    let mut names = vec![];
    for c in comps {
        match c {
            Component::RootDir => {}
            Component::Normal(n) => names.push(n.to_str().ok_or("a name that isn't valid text")?.to_string()),
            _ => return Err("the resolved path isn't plain".into()),
        }
    }
    Ok(Parts { drive, names })
}

/// The root as parts: an absolute path on a drive, as text (it's the host's own folder, so
/// its own names are not alias-checked).
fn root_parts(root: &Path) -> Result<Parts, String> {
    let s = root.to_str().ok_or("the workspace folder isn't valid text")?;
    let t = s.replace('/', "\\");
    let b = t.as_bytes();
    if !(b.len() >= 3 && b[1] == b':' && b[0].is_ascii_alphabetic() && b[2] == b'\\') {
        return Err("the workspace folder isn't a plain path on a drive".into());
    }
    let mut out = Parts { drive: (b[0] as char).to_ascii_uppercase(), names: vec![] };
    for part in t[3..].split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                out.names.pop().ok_or("the workspace folder climbs above its drive")?;
            }
            p => out.names.push(p.to_string()),
        }
    }
    Ok(out)
}

/// `shared_path` with the OS resolver. B1 wires it (`SessionPolicy`, the MCP path checks).
#[cfg(test)]
pub fn shared_path(scope: &Scope, path: &str, access: Access) -> Result<PathBuf, String> {
    shared_path_with(scope, path, access, &Os)
}

/// Check one path a shared session would touch; Ok = its resolved final path. Relative paths
/// are taken against the root. Writes must name something strictly below the root.
pub fn shared_path_with(scope: &Scope, path: &str, access: Access, os: &dyn Resolve) -> Result<PathBuf, String> {
    check(scope, path, None, access, os)
}

/// The import resolver (plan §2.7, I20) the import scan (B1, `policy::imports`) reuses: one
/// `@` token written in a file in folder `from`, as the CLI would read it (`~` = `home`,
/// a drive path as is, anything else relative to `from`), through every `shared_path` step
/// for reading. Ok = its resolved final path, inside the root; any token that resolves
/// outside, names an alias or a secret file, or can't be resolved is an Err (fail closed).
/// `policy::imports` calls it.
pub fn resolve_import(scope: &Scope, from: &Path, token: &str, home: Option<&Path>, os: &dyn Resolve) -> Result<PathBuf, String> {
    let t = token.replace('/', "\\");
    if t == "~" || t.starts_with("~\\") {
        let home = home.ok_or_else(|| format!("{token}: no home folder to read ~ against"))?;
        let full = home.join(t[1..].trim_start_matches('\\'));
        let full = full.to_str().ok_or_else(|| format!("{token}: the home folder isn't valid text"))?;
        return check(scope, full, None, Access::Read, os);
    }
    check(scope, token, Some(from), Access::Read, os)
}

/// `shared_path_with`, a relative `path` taken against `base` (default: the root).
fn check(scope: &Scope, path: &str, base: Option<&Path>, access: Access, os: &dyn Resolve) -> Result<PathBuf, String> {
    let refuse = |why: String| Err(format!("{path} is outside what a shared workspace may touch: {why}"));
    let root = match root_parts(&scope.root) {
        Ok(r) => r,
        Err(e) => return refuse(e),
    };
    let base = match base.map(root_parts) {
        None => root.clone(),
        Some(Ok(b)) => b,
        Some(Err(e)) => return refuse(e),
    };
    // (a0) + (a): text only.
    let lex = match lexical(path, &base) {
        Ok(l) => l,
        Err(e) => return refuse(e),
    };
    let Some(rel) = lex.below(&root, same_typed) else { return refuse("not under the workspace folder".into()) };
    if access == Access::Write && rel.is_empty() {
        return refuse("the workspace folder itself".into());
    }
    if let Some(why) = denied(rel, access) {
        return refuse(why);
    }
    // (b): only now ask the OS, for the root and the path.
    let (rroot, rpath) = match (os.final_path(&root.path()).and_then(|p| from_resolved(&p)), os.final_path(&lex.path()).and_then(|p| from_resolved(&p))) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(e), _) | (_, Err(e)) => return refuse(e),
    };
    let Some(rrel) = rpath.below(&rroot, same_resolved) else { return refuse("it resolves outside the workspace folder (a link or junction)".into()) };
    if access == Access::Write && rrel.is_empty() {
        return refuse("the workspace folder itself".into());
    }
    if rrel.iter().any(|n| alias(n).is_some()) {
        return refuse("its resolved name is an alias".into());
    }
    // (c) again on the resolved names, then the absolute read-deny list.
    if let Some(why) = denied(rrel, access) {
        return refuse(why);
    }
    for d in &scope.read_deny {
        // An entry the rule can't read refuses (review LOW-1): never skipped.
        let dl = match root_parts(d) {
            Ok(dl) => dl,
            // Most often another workspace on a network path (re-review LOW-C): refused, with why.
            Err(_) => return refuse(format!(
                "{} (another workspace or a never-shared folder) is not on a drive, so paths can't be checked against it; \
                 move that workspace to a drive or close it, or end the share",
                d.display()
            )),
        };
        if lex.below(&dl, same_deny).is_some() {
            return refuse(format!("{} is never shared", d.display()));
        }
        // A deny folder that resolves is compared resolved too (fail closed if it can't be).
        match os.final_path(&dl.path()).and_then(|p| from_resolved(&p)) {
            Ok(rd) if rpath.below(&rd, same_deny).is_some() => return refuse(format!("{} is never shared", d.display())),
            Ok(_) => {}
            Err(e) => return refuse(e),
        }
    }
    Ok(rpath.path())
}

/// Glob characters in a search pattern (Glob's `pattern`, Grep's `glob`).
fn wild(part: &str) -> bool {
    part.contains(['*', '?', '[', ']', '{', '}'])
}

/// Check a search pattern taken against `base` (a folder that already passed `shared_path`):
/// no `..`, no alias in any part, no part naming a deny pattern (wildcards dropped, so
/// `**/.env*` and `*.key` are refused), and its literal leading folder passes `shared_path`.
/// The deny-name part is a speed bump only (`*.pe?` and `.?nv` pass it): the guard for what a
/// folder search reads is the CLI's read-deny rules plus redaction (§5.3).
pub fn shared_pattern_with(scope: &Scope, base: &Path, pattern: &str, os: &dyn Resolve) -> Result<(), String> {
    let refuse = |why: &str| Err(format!("the search pattern {pattern} is refused in a shared workspace: {why}"));
    if pattern.is_empty() || pattern != pattern.trim() || pattern.chars().any(|c| c.is_control() || matches!(c, '"' | '<' | '>' | '|')) {
        return refuse("empty, padded or odd characters");
    }
    let t = pattern.replace('/', "\\");
    if t.starts_with('\\') {
        return refuse("a network, device or root-relative pattern");
    }
    // An absolute pattern keeps its drive (`C:\`) as the literal start; the parts are checked.
    let b = t.as_bytes();
    let (drive, body) = if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' { (Some(&t[..3]), &t[3..]) } else { (None, t.as_str()) };
    let mut literal = vec![];
    let mut in_wild = false;
    for part in body.split('\\') {
        if part == ".." {
            return refuse("it climbs with ..");
        }
        let bare: String = part.chars().filter(|c| !matches!(c, '*' | '?' | '[' | ']' | '{' | '}')).collect();
        if !bare.is_empty() && (alias(&bare).is_some() || deny_name(&bare)) {
            return refuse("it names an alias or a secret-file pattern");
        }
        if part.contains(',') && wild(part) {
            // Brace lists hide several names in one part: refused (fail closed).
            return refuse("brace lists");
        }
        in_wild |= wild(part);
        if !in_wild {
            literal.push(part);
        }
    }
    let lit = literal.join("\\");
    let start = match drive {
        Some(d) => format!("{d}{lit}"),
        None if lit.is_empty() => base.to_string_lossy().into_owned(),
        None => base.join(&lit).to_string_lossy().into_owned(),
    };
    shared_path_with(scope, &start, Access::Read, os).map(|_| ())
}

/// Every path argument of the tools a shared session may call, as `tool` and a dotted field
/// (`[]` steps into arrays). The hook and the MCP gateway check exactly these; a test fails
/// on any path-like property of a shared tool's input schema that isn't listed.
pub const PATH_ARGS: &[(&str, &[&str])] = &[
    ("Read", &["file_path"]),
    ("Edit", &["file_path"]),
    ("Write", &["file_path"]),
    ("MultiEdit", &["file_path"]),
    ("NotebookEdit", &["notebook_path"]),
    ("Glob", &["path", "pattern"]),
    ("Grep", &["path", "glob"]),
    ("spawn_thread", &["cwd"]),
    ("queue_item", &["attachments[]"]),
    ("task_split", &["subtasks[].files[]"]),
    ("pipeline_update", &["root", "stages[].output_dir", "updates[].outputs[]", "updates[].choices[].path", "items[].cover"]),
];

/// Property names that hold a path (§5.4a's registry test).
pub fn path_like(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    ["cwd", "path", "file", "dir", "folder", "attachment", "glob", "project"].iter().any(|k| n.contains(k))
}

/// The path-like properties in `tool`'s input schema that `PATH_ARGS` doesn't list (dotted,
/// as there; numbers and flags aren't paths). Empty = every path argument is checked.
/// Test-only: the registry tests call it.
#[cfg(test)]
pub fn unregistered_path_args(tool: &str, schema: &serde_json::Value) -> Vec<String> {
    let known: &[&str] = PATH_ARGS.iter().find(|(t, _)| *t == tool).map(|(_, f)| *f).unwrap_or(&[]);
    let mut found = vec![];
    walk_schema(schema, "", &mut found);
    found.retain(|f| !known.contains(&f.as_str()));
    found.sort();
    found
}

#[cfg(test)]
fn walk_schema(s: &serde_json::Value, prefix: &str, out: &mut Vec<String>) {
    use serde_json::Value;
    let Some(props) = s.get("properties").and_then(Value::as_object) else { return };
    for (k, v) in props {
        let mut name = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        let mut inner = v;
        while inner.get("type").and_then(Value::as_str) == Some("array") {
            name.push_str("[]");
            match inner.get("items") {
                Some(i) => inner = i,
                None => break,
            }
        }
        // A number or a flag can't carry a path (`spawn_thread`'s `task_file` is a task id).
        let scalar = matches!(inner.get("type").and_then(Value::as_str), Some("integer" | "number" | "boolean"));
        if path_like(k) && !scalar {
            out.push(name.clone());
        }
        walk_schema(inner, &name, out);
    }
}

/// Other workspaces' roots as read-deny entries for shared root `root`: all but the root
/// itself and the folders that contain it (review LOW-2: those would refuse every path, and
/// dropping them changes nothing else, since everything they'd deny under the root is the root).
/// `SessionPolicy` builds the scope with it.
pub fn other_roots(root: &Path, others: Vec<PathBuf>) -> Vec<PathBuf> {
    let Ok(r) = root_parts(root) else { return others };
    others.into_iter().filter(|o| root_parts(o).map_or(true, |op| r.below(&op, same_typed).is_none())).collect()
}

/// The home credential files and folders and the Claude config (§2.7 read-deny), for
/// `SessionPolicy`'s scope.
pub const HOME_DENY: [&str; 12] = [
    ".claude", ".claude.json", ".ssh", ".aws", ".azure", ".config\\gh", ".docker", ".kube", ".npmrc", ".netrc",
    ".git-credentials", ".config\\claude",
];

/// The read-deny entries under `home`, and the CLI's config dir (`CLAUDE_CONFIG_DIR` may move
/// it out of the home: its transcripts and memory files, H3).
pub fn home_deny(home: Option<&Path>, claude_config: Option<&Path>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = home.map(|h| HOME_DENY.iter().map(|d| h.join(d)).collect()).unwrap_or_default();
    out.extend(claude_config.map(Path::to_path_buf));
    out
}

#[cfg(test)]
#[path = "pathrule_tests.rs"]
pub(crate) mod tests;
