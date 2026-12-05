//! Content pipelines: the one folder check the output-folder watch (P3) and "open folder"
//! (P28) share (docs/pipeline-wave4-plan.md S0.4), and the check every Explorer or editor
//! spawn runs on its path first.
//!
//! `checked_dir` fails closed, in this order: a checked item id the pipeline has; the stage's
//! `output_dir` with `{item}` filled in, and `root`, both plain (`pipeline_preview::plain_path`:
//! relative, no `..`, drive, UNC or stream, no device name such as `con` or `LPT1.txt`, no
//! short name, nothing in `.orchestrator`); every part from the workspace down (`root`'s and the folder's) exists and is no
//! link or junction (any reparse point); after links resolve, the base is the workspace or
//! inside it and the folder is the base or inside it, not in the app's own data, config,
//! media or uploads folders; and it is a folder. The path comes back canonical, without
//! `\\?\` (a `\\?\UNC\` share is refused).

use crate::pipeline::{self, Manifest};
use crate::pipeline_decide::Dirs;
use crate::pipeline_preview::{key, plain_path, within};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

/// Stage `stage`'s `output_dir` for item `item` of `m` (workspace `ws`), checked as in the
/// module doc. `dirs`: the app's own folders (`v1_media::served_dirs`).
pub(super) fn checked_dir(ws: &str, m: &Manifest, item: &str, stage: &str, dirs: &Dirs) -> Result<PathBuf, String> {
    pipeline::check_id("item id", item)?;
    pipeline::check_id("stage id", stage)?;
    if !m.items.iter().any(|i| i.id == item) {
        return Err(format!("no item {item} in {}", m.id));
    }
    let s = m.stages.iter().find(|s| s.id == stage).ok_or(format!("no stage {stage} in {}", m.id))?;
    let rel = s.output_dir.as_deref().ok_or(format!("stage {stage} has no output_dir"))?.replace("{item}", item);
    let refuse = |why: &str| Err(format!("the folder {rel:?} of {item}/{stage} {why}"));
    let root = m.root.as_deref();
    if !plain_path(&rel) || root.is_some_and(|r| !plain_path(r)) {
        return refuse("isn't a plain relative path");
    }
    let ws = Path::new(ws);
    let base = pipeline::base_dir(ws, root)?;
    let full = pipeline::resolve(ws, root, &rel)?;
    // Each part below the workspace (`root`'s, then `output_dir`'s), not followed: a link or
    // junction anywhere is refused even when it points back inside.
    let mut at = ws.to_path_buf();
    for seg in root.into_iter().chain([rel.as_str()]).flat_map(|p| p.split(['/', '\\'])).filter(|s| !s.is_empty() && *s != ".") {
        at.push(seg);
        let Ok(md) = std::fs::symlink_metadata(&at) else { return refuse("doesn't exist") };
        if md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return refuse("goes through a link or junction");
        }
    }
    let Some(dir) = contained(ws, &base, &full) else { return refuse("leaves the workspace") };
    let dk = key(&dir);
    let app = |d: &PathBuf| {
        let k = key(&d.canonicalize().unwrap_or_else(|_| d.clone()));
        dk == k || within(&k, &dk)
    };
    if dirs.0.iter().chain(&dirs.1).any(app) {
        return refuse("is in the app's own folders");
    }
    if !std::fs::metadata(&dir).is_ok_and(|md| md.is_dir()) {
        return refuse("isn't a folder");
    }
    plain_dir(&dir)
}

/// `full` canonical, if after links resolve `base` is `ws` or inside it and `full` is `base`
/// or inside it (behind the part walk, so it holds even if a link is made in between).
fn contained(ws: &Path, base: &Path, full: &Path) -> Option<PathBuf> {
    let (wk, bk) = (key(&ws.canonicalize().ok()?), key(&base.canonicalize().ok()?));
    let dir = full.canonicalize().ok()?;
    let dk = key(&dir);
    ((bk == wk || within(&wk, &bk)) && (dk == bk || within(&bk, &dk))).then_some(dir)
}

/// `\\?\C:\x` -> `C:\x`; a `\\?\UNC\` share (or a name that isn't Unicode) is refused.
fn plain_dir(p: &Path) -> Result<PathBuf, String> {
    let s = p.to_str().ok_or("the folder's name isn't valid Unicode")?;
    if s.to_ascii_uppercase().starts_with(r"\\?\UNC\") {
        return Err("the folder is on a network share".into());
    }
    Ok(PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(s)))
}

/// `p` as a string safe to hand Explorer or an editor as one argument: a local absolute path
/// with a drive letter (`C:\…`; no `\\?\`, `\\.\`, share or relative form, nothing starting
/// with `-` or `/`), no `,` `;` `"` (Explorer's separators and quoting), no control
/// character, and no part starting with `/` (a switch such as `/select`).
pub(crate) fn shell_safe(p: &Path) -> Result<String, String> {
    let s = p.to_str().ok_or("the path isn't valid Unicode")?;
    let bad = |why: &str| Err(format!("can't open {s:?}: {why}"));
    let b = s.as_bytes();
    if !(b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\') {
        return bad("only a local path with a drive letter (C:\\...) can be opened");
    }
    if s.chars().any(|c| matches!(c, ',' | ';' | '"') || c.is_control()) {
        return bad("it has a comma, semicolon, quote or control character");
    }
    if s.split('\\').any(|part| part.starts_with('/')) {
        return bad("a part of it starts with '/'");
    }
    Ok(s.to_string())
}

#[cfg(test)]
#[path = "pipeline_dir_tests.rs"]
mod tests;
