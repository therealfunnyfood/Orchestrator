//! Content pipelines: open a stage's output folder (P28) and export an item's report (P29)
//! (docs/pipeline-wave4-plan.md Slice 3). Window only: each op takes a `WindowSeal`, and is
//! never an HTTP route, an MCP tool or a phone op.
//!
//! Open folder: the folder only from `checked_dir` (ids, a clean manifest, the stage's
//! `output_dir`, no link, inside the workspace), then `shell_safe`, then one argument to
//! Explorer (no shell). Tests never reach Explorer: under `cfg(test)` the opener only
//! records the path.
//!
//! Report: markdown the app builds from the manifest and its own data (decisions, the
//! handoff trail). Agent text is folded to one line and escaped (`esc`), so it never makes a
//! link, an image, HTML or a heading. Save writes `<workspace>/.orchestrator/pipelines/
//! reports/<pid>/<item>.md` from the checked ids (never a client path).

use super::pipeline_app::load_clean;
use super::pipeline_dir::checked_dir;
use super::{shell_safe, App};
use crate::pipeline::{self, Manifest};
use crate::pipeline_decide::{self as pd, Decision};
use crate::pipeline_preview::{key, plain_path, within};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

/// The largest report (preview or saved).
pub(super) const REPORT_MAX: usize = 1024 * 1024;

/// Opens one checked folder on the desktop.
pub(super) type Opener = fn(&Path) -> Result<(), String>;

/// The real opener; under `cfg(test)` a stub that records the path instead.
pub(super) fn opener() -> Opener {
    #[cfg(not(test))]
    {
        explorer
    }
    #[cfg(test)]
    {
        record
    }
}

/// Explorer's full path (in `%SystemRoot%`, never a `PATH` search): the one
/// resolver for this opener and `/api/open` (`web::open_command`).
pub(crate) fn explorer_exe() -> Result<PathBuf, String> {
    std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("explorer.exe")).ok_or("SystemRoot isn't set".into())
}

/// Explorer on `p`, run directly (no shell), after `shell_safe`.
#[cfg(not(test))]
fn explorer(p: &Path) -> Result<(), String> {
    let arg = super::shell_safe(p)?;
    std::process::Command::new(explorer_exe()?).arg(arg).spawn().map(|_| ()).map_err(|e| format!("couldn't open the folder: {e}"))
}

#[cfg(test)]
thread_local! {
    /// The paths the test opener was given, in order.
    pub(super) static OPENED: std::cell::RefCell<Vec<std::path::PathBuf>> = const { std::cell::RefCell::new(vec![]) };
}

#[cfg(test)]
fn record(p: &Path) -> Result<(), String> {
    OPENED.with(|o| o.borrow_mut().push(p.to_path_buf()));
    Ok(())
}

impl App {
    /// The window's "Open folder" on one stage of one item (IPC op "pipeline_open_folder"):
    /// `{pipeline, item, stage}`. Every refusal says "can't open that folder".
    pub fn pipeline_open_folder(self: &Arc<Self>, _w: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let no = |e: String| format!("can't open that folder: {e}");
        let ws = self.workspace();
        let (pid, item, stage) = (s("pipeline"), s("item"), s("stage"));
        pipeline::check_id("pipeline id", &pid).map_err(no)?;
        let m = load_clean(&ws, &pid).map_err(no)?;
        let dir = checked_dir(&ws, &m, &item, &stage, &crate::api::v1_media::served_dirs(self)).map_err(no)?;
        shell_safe(&dir).map_err(no)?;
        opener()(&dir).map_err(no)?;
        Ok(json!({"ok": true}))
    }

    /// The window's report export for one item (IPC op "pipeline_report"): `{pipeline, item,
    /// save}` → `{markdown, path?}`. `save: true` also writes it into the workspace
    /// (`save_report`).
    pub fn pipeline_report(self: &Arc<Self>, _w: &crate::WindowSeal, args: &Value) -> Result<Value, String> {
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let ws = self.workspace();
        let (pid, item) = (s("pipeline"), s("item"));
        pipeline::check_id("pipeline id", &pid)?;
        pipeline::check_id("item id", &item)?;
        let m = load_clean(&ws, &pid)?;
        // The decisions still in force, by the board's rule (a stale one is never in a cell).
        let floors = self.pipeline_floors(&ws, &pid, &m);
        let dirs = crate::api::v1_media::served_dirs(self);
        let decided: BTreeMap<String, Decision> = pd::cells(Path::new(&ws), &pid, &m, &floors, &self.pipeline_decisions(&ws, &pid), &dirs, false)
            .into_iter().filter(|c| c.item == item)
            .filter_map(|c| Some((c.stage, c.decision?)))
            .collect();
        let trail = self.pipeline_trail(&ws, &pid, &m);
        let markdown = report_md(&m, &item, &decided, trail.get(&item), crate::store::now())?;
        if args.get("save").and_then(Value::as_bool) != Some(true) {
            return Ok(json!({"markdown": markdown}));
        }
        let path = save_report(Path::new(&ws), &pid, &item, &markdown)?;
        Ok(json!({"markdown": markdown, "path": path.to_string_lossy()}))
    }
}

/// `s` safe as markdown text: newlines and other control characters (a run of them) fold to
/// one space; every character markdown or HTML gives a meaning (`\` `` ` `` `*` `_` `[` `]`
/// `(` `)` `!` `<` `>` `#` `|` `~`) is backslash-escaped; a leading `-`, `+`, `=` or
/// number-dot (a list or heading underline) is escaped too.
pub(super) fn esc(s: &str) -> String {
    let mut flat = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
            if !flat.ends_with(' ') {
                flat.push(' ');
            }
        } else {
            flat.push(c);
        }
    }
    let flat = flat.trim();
    let mut out = String::with_capacity(flat.len() + 8);
    if flat.starts_with(['-', '+', '=']) {
        out.push('\\');
    }
    let digits = flat.bytes().take_while(u8::is_ascii_digit).count();
    for (i, c) in flat.char_indices() {
        if matches!(c, '\\' | '`' | '*' | '_' | '[' | ']' | '(' | ')' | '!' | '<' | '>' | '#' | '|' | '~') || (c == '.' && digits > 0 && i == digits) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// An agent-written time, if it is RFC 3339 (shown re-formatted by the app), else "unknown".
fn when(t: Option<&str>) -> String {
    t.and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()).map_or("unknown".into(), |d| d.to_rfc3339())
}

/// The app's own clock (seconds since 1970) as local RFC 3339.
fn app_time(at: f64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(at as i64, 0).single().map_or("unknown".into(), |d| d.to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
}

/// `secs` as "1h 2m 3s".
fn span(secs: f32) -> String {
    let s = secs.round() as u64;
    match (s / 3600, s / 60 % 60, s % 60) {
        (0, 0, x) => format!("{x}s"),
        (0, m, x) => format!("{m}m {x}s"),
        (h, m, x) => format!("{h}h {m}m {x}s"),
    }
}

/// Item `item` of `m` as markdown: its stages (label, status, check result, work time from
/// the item's own `started`/`finished`), outputs, the user's decisions (`decided`, by stage)
/// and the handoff trail's events for it (`trail`, if any). `now`: the export time.
pub(super) fn report_md(m: &Manifest, item: &str, decided: &BTreeMap<String, Decision>, trail: Option<&Value>, now: f64) -> Result<String, String> {
    let it = m.items.iter().find(|i| i.id == item).ok_or(format!("no item {item} in {}", m.id))?;
    let title = if it.title.trim().is_empty() { &it.id } else { &it.title };
    let mut md = format!("# Report: {}\n\n", esc(title));
    md += &format!("- Pipeline: {} · {}\n- Item: {}\n- Exported: {}\n\n## Stages\n", esc(&m.title), esc(&m.id), esc(&it.id), app_time(now));
    for s in &m.stages {
        let label = if s.label.trim().is_empty() { &s.id } else { &s.label };
        md += &format!("\n### {}\n\n", esc(label));
        let Some(st) = it.stages.get(&s.id) else {
            md += "- Status: not started\n";
            continue;
        };
        md += &format!("- Status: {}\n", esc(&st.status));
        if let Some(c) = &st.check {
            md += &format!("- Check: {}\n", esc(&c.result));
        }
        let (a, b) = (st.started.as_deref(), st.finished.as_deref());
        let took = super::pipeline_eta::manifest_secs(a, b).map_or("unknown".into(), span);
        md += &format!("- Work time: {took} · started {}, finished {}\n", when(a), when(b));
        if let Some(d) = decided.get(&s.id) {
            md += &format!("- Decision: {} at {} · from the {}\n", esc(&d.verdict), app_time(d.at), esc(&d.source));
        }
        if !st.outputs.is_empty() {
            md += "- Outputs:\n";
            for o in &st.outputs {
                md += &format!("  - {}\n", esc(o));
            }
        }
    }
    let events = trail.and_then(Value::as_array).filter(|e| !e.is_empty());
    if let Some(events) = events {
        md += "\n## Handoffs\n\n";
        let f = |e: &Value, k: &str| e.get(k).and_then(Value::as_str).map(esc);
        for e in events {
            let at = e.get("at").and_then(Value::as_f64).map_or("unknown".into(), app_time);
            let what = match (f(e, "verdict"), f(e, "status")) {
                (Some(v), _) => format!("{v} · from the {}", f(e, "source").unwrap_or_default()),
                (None, Some(st)) => f(e, "agent").map_or(st.clone(), |a| format!("{st} by {a}")),
                (None, None) => continue,
            };
            md += &format!("- {at}: {} {what}\n", f(e, "stage").unwrap_or_default());
        }
    }
    if md.len() > REPORT_MAX {
        return Err("the report is over 1 MB".into());
    }
    Ok(md)
}

/// Write `md` to `<ws>/.orchestrator/pipelines/reports/<pid>/<item>.md`, built from the
/// checked ids only (a device name such as `con` refused). Every part from the workspace
/// down, made one at a time if missing, must be a plain folder (no link or junction) and the folder
/// inside the workspace once links resolve; an existing report must be a plain file with one
/// hard link (`open_attachment`'s handle checks). Written to a temp file, then renamed over.
pub(super) fn save_report(ws: &Path, pid: &str, item: &str, md: &str) -> Result<PathBuf, String> {
    let no = |why: &str| Err(format!("can't save the report: {why}"));
    pipeline::check_id("pipeline id", pid)?;
    pipeline::check_id("item id", item)?;
    if !plain_path(pid) || !plain_path(item) {
        return no("that name is reserved by Windows");
    }
    if md.len() > REPORT_MAX {
        return no("it is over 1 MB");
    }
    // One part at a time, each made (if missing) inside a parent already checked, then
    // checked itself: nothing is ever made through a link.
    let mut at = ws.to_path_buf();
    for p in [".orchestrator", "pipelines", "reports", pid] {
        at.push(p);
        if let Err(e) = std::fs::create_dir(&at) {
            if e.kind() != std::io::ErrorKind::AlreadyExists {
                return Err(format!("can't save the report: {e}"));
            }
        }
        let plain = std::fs::symlink_metadata(&at).is_ok_and(|md| md.is_dir() && md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0);
        if !plain {
            return no("its folder goes through a link or junction");
        }
    }
    let dir = at;
    let (Ok(wc), Ok(dc)) = (ws.canonicalize(), dir.canonicalize()) else { return no("its folder is gone") };
    if !within(&key(&wc), &key(&dc)) {
        return no("its folder leaves the workspace");
    }
    let target = dir.join(format!("{item}.md"));
    if std::fs::symlink_metadata(&target).is_ok() && crate::api::v1_media::open_attachment(&target, &[], &[]).is_none() {
        return no("the old report isn't a plain file");
    }
    let tmp = dir.join(format!("{item}.md.tmp-{:016x}", rand::random::<u64>()));
    let wrote = std::fs::OpenOptions::new().write(true).create_new(true).open(&tmp)
        .and_then(|mut f| std::io::Write::write_all(&mut f, md.as_bytes()))
        .and_then(|_| std::fs::rename(&tmp, &target));
    if let Err(e) = wrote {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("can't save the report: {e}"));
    }
    Ok(target)
}

#[cfg(test)]
#[path = "pipeline_export_tests.rs"]
mod tests;
