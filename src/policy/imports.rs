//! The import scan of a shared folder (docs/plan-shared-workspaces-v2.md §2.7, I20; decision
//! in docs/sw2/b1-probe.md). A shared session runs with `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1`, so
//! the CLI loads no CLAUDE.md itself; the app reads the folder's root `CLAUDE.md` (and
//! `.claude/CLAUDE.md`) plus every file they import, and puts that text in the session's
//! appended system prompt.
//!
//! The scan fails closed: an `@` import that resolves outside the root (`..`, `~`, a drive
//! path), is a network or device path, goes through a link or junction that points outside,
//! names a secret file or an alias, or can't be resolved refuses the session, naming the file
//! and line. `CLAUDE.local.md` is scanned too (one file; not loaded in a shared session). The
//! `.claude/rules` files are not walked (review LOW d): a shared session loads none of them
//! (`--setting-sources=` skips project rules, docs/sw2/b1-probe.md, and the CLI loads no
//! CLAUDE.md memory files), and `.claude/**` is write-denied as a dot name. Every file the scan
//! reached, and every in-root import target that doesn't exist yet, is the import closure:
//! the hook write-denies it.

use super::hook::same_file;
use super::pathrule::{self, Resolve, Scope};
use std::path::{Path, PathBuf};

/// The CLI follows imports at most this many hops from a top file (memory docs: "a maximum
/// depth of four hops"); the scan reads exactly what the CLI would.
pub const MAX_HOPS: usize = 4;

/// The most files one scan reads, and the most context text it hands on (more refuses).
const MAX_FILES: usize = 200;
const MAX_CONTEXT: usize = 256 * 1024;

/// What a scan found.
#[derive(Debug, Default)]
pub struct Closure {
    /// Every file the scan reached (resolved, inside the root): the hook's write-deny list.
    pub files: Vec<PathBuf>,
    /// The root CLAUDE.md files and their imports, ready for the system prompt ("" = none).
    pub context: String,
}

/// Top files whose closure goes into the session's context.
const LOADED: [&str; 2] = ["CLAUDE.md", ".claude/CLAUDE.md"];

/// Scan the shared folder `scope.root`. `home` is what `@~/...` means.
pub fn scan(scope: &Scope, home: Option<&Path>, os: &dyn Resolve) -> Result<Closure, String> {
    let root = pathrule::resolve_import(scope, &scope.root, ".", home, os).map_err(|e| format!("the shared folder can't be resolved: {e}"))?;
    let mut w = Walker { scope, home, os, root, files: vec![], parts: vec![] };
    let mut tops: Vec<(String, bool)> = LOADED.iter().map(|t| (t.to_string(), true)).collect();
    tops.push(("CLAUDE.local.md".into(), false));
    for (top, loaded) in tops {
        let start = pathrule::resolve_import(scope, &scope.root, &top, home, os).map_err(|e| format!("{top}: {e}"))?;
        if start.is_file() {
            w.walk(start, loaded)?;
        }
    }
    let mut out = Closure { files: w.files, context: String::new() };
    if !w.parts.is_empty() {
        out.context = format!("[The shared folder's CLAUDE.md and the files it imports, read by the app]\n{}", w.parts.join("\n"));
        if out.context.len() > MAX_CONTEXT {
            return Err(format!("the shared folder's CLAUDE.md and its imports are over {} KB", MAX_CONTEXT / 1024));
        }
    }
    Ok(out)
}

/// One scan's state: what it reached and the context text so far.
struct Walker<'a> {
    scope: &'a Scope,
    home: Option<&'a Path>,
    os: &'a dyn Resolve,
    /// The resolved root (for names in messages and headers).
    root: PathBuf,
    files: Vec<PathBuf>,
    parts: Vec<String>,
}

impl Walker<'_> {
    /// One top file and its imports, breadth first, `MAX_HOPS` deep. A file already reached
    /// isn't read again (loaded top files come first, so their text is in `parts`).
    fn walk(&mut self, start: PathBuf, loaded: bool) -> Result<(), String> {
        let mut queue = vec![(start, 0usize)];
        let mut i = 0;
        while i < queue.len() {
            let (file, hop) = queue[i].clone();
            i += 1;
            if self.files.iter().any(|f| same_file(f, &file)) {
                continue;
            }
            self.files.push(file.clone());
            if self.files.len() > MAX_FILES {
                return Err(format!("the shared folder's CLAUDE.md files reach over {MAX_FILES} files"));
            }
            let name = show(&file, &self.root);
            let bytes = std::fs::read(&file).map_err(|e| format!("{name}: can't be read ({e})"))?;
            let text = String::from_utf8_lossy(&bytes);
            if loaded {
                self.parts.push(format!("--- {name} ---\n{}", text.trim_end()));
            }
            if hop >= MAX_HOPS {
                continue;
            }
            let dir = file.parent().unwrap_or(&self.root).to_path_buf();
            for (line, token) in tokens(&text) {
                let next = pathrule::resolve_import(self.scope, &dir, &token, self.home, self.os)
                    .map_err(|e| format!("{name}:{line}: the import @{token} is refused in a shared workspace: {e}"))?;
                if next.is_file() {
                    queue.push((next, hop + 1));
                } else if !self.files.iter().any(|f| same_file(f, &next)) {
                    // Missing (or a folder): nothing loads now, but it joins the closure so a
                    // session can't create it with an outside import in it (review LOW b).
                    self.files.push(next);
                    if self.files.len() > MAX_FILES {
                        return Err(format!("the shared folder's CLAUDE.md files reach over {MAX_FILES} files"));
                    }
                }
            }
        }
        Ok(())
    }
}

/// `file` relative to `root` when it is under it (for messages and headers).
fn show(file: &Path, root: &Path) -> String {
    file.strip_prefix(root).map(|r| r.display().to_string()).unwrap_or_else(|_| file.display().to_string())
}

/// The `@` import tokens of a memory file, with their 1-based line: an `@` at the start of a
/// line or after whitespace, up to the next whitespace (`\ ` is a space). Fenced code blocks
/// and code spans are skipped, as the CLI does; a quoted path isn't an import. Over-reading
/// only refuses more.
pub fn tokens(text: &str) -> Vec<(usize, String)> {
    let mut out = vec![];
    let mut fence: Option<&str> = None;
    for (n, line) in text.lines().enumerate() {
        let t = line.trim_start();
        if let Some(f) = fence {
            if t.starts_with(f) {
                fence = None;
            }
            continue;
        }
        if let Some(f) = ["```", "~~~"].into_iter().find(|f| t.starts_with(f)) {
            fence = Some(f);
            continue;
        }
        let mut plain = String::with_capacity(line.len());
        let mut code = false;
        for c in line.chars() {
            if c == '`' {
                code = !code;
                plain.push(' ');
            } else {
                plain.push(if code { ' ' } else { c });
            }
        }
        let chars: Vec<char> = plain.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '@' && (i == 0 || chars[i - 1].is_whitespace()) {
                let mut tok = String::new();
                let mut j = i + 1;
                while j < chars.len() && !chars[j].is_whitespace() {
                    if chars[j] == '\\' && j + 1 < chars.len() && chars[j + 1] == ' ' {
                        tok.push(' ');
                        j += 2;
                        continue;
                    }
                    tok.push(chars[j]);
                    j += 1;
                }
                if !tok.is_empty() && !tok.starts_with('"') && !tok.starts_with('\'') {
                    out.push((n + 1, tok));
                }
                i = j;
            } else {
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "imports_tests.rs"]
mod tests;
