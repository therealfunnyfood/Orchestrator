//! Content pipelines (manifest v1, docs/content-pipeline-protocol.md): one JSON file per
//! pipeline at `<workspace>/.orchestrator/pipelines/<id>.json` saying which items exist, which
//! stages each goes through and where each stage's outputs are. Agents change it only through
//! the `pipeline_update` MCP tool (written here, atomically, under a lock); the window reads it.
//!
//! The manifest is untrusted input: strict parse, size and count caps, ids from a small
//! alphabet, relative paths only. Decisions (approve, redo, pick) are never read from it:
//! they are the app's own state, so any decision-like field is dropped on parse and refused
//! by the tool. A stage without a `gate` is gated by the user (fail closed).

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const SCHEMA: &str = "content-pipeline/1";
/// Folder under `.orchestrator/`.
pub const SUBDIR: &str = "pipelines";
pub const MAX_BYTES: usize = 1024 * 1024;
pub const MAX_ITEMS: usize = 500;
pub const MAX_STAGES: usize = 30;
pub const MAX_ROLES: usize = 50;
pub const MAX_OUTPUTS: usize = 100;
pub const MAX_CHOICES: usize = 20;
/// Pipelines listed per workspace (the rest are ignored).
pub const MAX_PIPELINES: usize = 100;
const MAX_ID: usize = 64;
const MAX_LABEL: usize = 200;
const MAX_NOTE: usize = 2000;
const MAX_PATH: usize = 260;
const MAX_ERRORS: usize = 50;
pub const STATUSES: [&str; 7] = ["todo", "working", "review", "done", "redo", "failed", "skipped"];
pub const KINDS: [&str; 6] = ["text", "image", "audio", "video", "pdf", "data"];
/// Strictest first: a stage may move left (stricter), never right.
pub const GATES: [&str; 3] = ["user", "check", "auto"];
pub const CHECK_RESULTS: [&str; 3] = ["pass", "fail", "warn"];
/// A field whose name contains one of these is a decision: never read from the manifest.
const DECISION_WORDS: [&str; 10] = ["approv", "decision", "decide", "verdict", "pick", "reject", "redo", "accept", "select", "chose"];

/// Serialises every read-modify-write of a pipeline file.
static LOCK: Mutex<()> = Mutex::new(());

type Extra = Map<String, Value>;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Manifest {
    pub schema: String,
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    #[serde(default)]
    pub roles: Vec<Role>,
    #[serde(default)]
    pub stages: Vec<Stage>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Role {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Stage {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_dir: Option<String>,
    #[serde(default)]
    pub kinds: Vec<String>,
    /// None only before `normalize`, which makes it "user".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<String>,
    /// None: the previous stage.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Vec<String>>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Item {
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created: Option<String>,
    #[serde(default)]
    pub stages: BTreeMap<String, StageState>,
    /// The board's thumbnail (P11): one of this item's listed files. Anything else is dropped
    /// by `normalize` with a reason in `ignored`, never an error. Read from the file through
    /// `cover_in`; written as `cover`.
    #[serde(default, skip_deserializing, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// The file's `cover` as read, any JSON type (a wrong type must not fail the whole file);
    /// `normalize` moves a string into `cover` and drops anything else with "isn't a string".
    #[serde(default, rename = "cover", skip_serializing)]
    pub cover_in: Option<Value>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct StageState {
    #[serde(default = "todo")]
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub outputs: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub choices: Vec<Choice>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

pub(crate) fn todo() -> String {
    "todo".into()
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Choice {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Check {
    pub result: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

/// A manifest as read: the manifest (None if it didn't parse), what's wrong with it, and
/// the decision-like fields that were dropped.
#[derive(Debug, Default)]
pub struct Parsed {
    pub manifest: Option<Manifest>,
    pub errors: Vec<String>,
    pub ignored: Vec<String>,
}

impl Parsed {
    pub fn to_json(&self) -> Value {
        json!({"pipeline": self.manifest, "ok": self.manifest.is_some() && self.errors.is_empty(),
               "errors": self.errors, "ignored": self.ignored})
    }
}

/// `[a-z0-9-]`, 1 to 64 characters.
pub fn check_id(what: &str, id: &str) -> Result<(), String> {
    if id.is_empty() || id.len() > MAX_ID || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-') {
        return Err(format!("{what} {id:?} must be 1-{MAX_ID} characters of a-z, 0-9 and -"));
    }
    Ok(())
}

/// A path from the manifest: relative, no `..`, no drive letter, UNC or `:` (ADS), no
/// control characters, no component Windows would turn into `..` (dots and spaces only).
pub fn check_path(p: &str) -> Result<(), String> {
    let bad = |why: &str| Err(format!("path {p:?} {why}"));
    if p.is_empty() || p.len() > MAX_PATH {
        return bad(&format!("must be 1-{MAX_PATH} bytes"));
    }
    if p.contains(':') {
        return bad("may not contain ':' (drive letters and streams aren't allowed)");
    }
    if p.starts_with('/') || p.starts_with('\\') || Path::new(p).has_root() || Path::new(p).is_absolute() {
        return bad("must be relative");
    }
    if p.chars().any(char::is_control) {
        return bad("has a control character");
    }
    for seg in p.split(['/', '\\']) {
        if seg != "." && !seg.is_empty() && seg.trim_end_matches(['.', ' ']).is_empty() {
            return bad("may not contain '..'");
        }
    }
    Ok(())
}

/// The folder a pipeline's paths are relative to: the workspace, or `root` inside it.
pub fn base_dir(ws: &Path, root: Option<&str>) -> Result<PathBuf, String> {
    match root {
        Some(r) => {
            check_path(r)?;
            Ok(ws.join(r.replace('\\', "/")))
        }
        None => Ok(ws.to_path_buf()),
    }
}

/// Where `rel` points: under the workspace, or under `root` inside it. Refuses anything
/// `check_path` refuses, and (defense in depth) anything that would land outside.
pub fn resolve(ws: &Path, root: Option<&str>, rel: &str) -> Result<PathBuf, String> {
    let base = base_dir(ws, root)?;
    check_path(rel)?;
    let full = base.join(rel.replace('\\', "/"));
    if !full.starts_with(ws) {
        return Err(format!("path {rel:?} leaves the workspace"));
    }
    Ok(full)
}

fn is_decision_key(k: &str) -> bool {
    let k = k.to_ascii_lowercase();
    DECISION_WORDS.iter().any(|w| k.contains(w))
}

/// Drop decision-like keys from `extra` (and from objects nested in it), noting each.
fn strip_extra(extra: &mut Extra, at: &str, ignored: &mut Vec<String>) {
    let keys: Vec<String> = extra.keys().cloned().collect();
    for k in keys {
        if is_decision_key(&k) {
            extra.remove(&k);
            ignored.push(format!("{at}.{k}"));
        } else if let Some(v) = extra.get_mut(&k) {
            strip_value(v, &format!("{at}.{k}"), ignored);
        }
    }
}

fn strip_value(v: &mut Value, at: &str, ignored: &mut Vec<String>) {
    match v {
        Value::Object(m) => strip_extra(m, at, ignored),
        Value::Array(a) => a.iter_mut().enumerate().for_each(|(i, v)| strip_value(v, &format!("{at}[{i}]"), ignored)),
        _ => {}
    }
}

/// Drop every decision-like field (the app owns decisions) and make each missing gate "user".
pub fn normalize(m: &mut Manifest) -> Vec<String> {
    let mut ig = vec![];
    strip_extra(&mut m.extra, "pipeline", &mut ig);
    for r in &mut m.roles {
        strip_extra(&mut r.extra, &format!("roles.{}", r.id), &mut ig);
    }
    for s in &mut m.stages {
        strip_extra(&mut s.extra, &format!("stages.{}", s.id), &mut ig);
        s.gate.get_or_insert_with(|| "user".into());
    }
    for it in &mut m.items {
        strip_extra(&mut it.extra, &format!("items.{}", it.id), &mut ig);
        match it.cover_in.take() {
            None | Some(Value::Null) => {}
            Some(Value::String(c)) => it.cover = Some(c),
            Some(_) => ig.push(format!("items.{}.cover: isn't a string", it.id)),
        }
        if let Some(c) = &it.cover {
            let listed = it.stages.values().any(|st| crate::pipeline_preview::listed(st).any(|x| x == c));
            let why = if !crate::pipeline_preview::plain_path(c) { Some("isn't a plain relative path") }
                else if !listed { Some("isn't a file one of this item's stages lists") } else { None };
            if let Some(why) = why {
                ig.push(format!("items.{}.cover: {why}", it.id));
                it.cover = None;
            }
        }
        for (sid, st) in &mut it.stages {
            let at = format!("items.{}.stages.{sid}", it.id);
            strip_extra(&mut st.extra, &at, &mut ig);
            for c in &mut st.choices {
                strip_extra(&mut c.extra, &format!("{at}.choices.{}", c.id), &mut ig);
            }
            if let Some(c) = &mut st.check {
                strip_extra(&mut c.extra, &format!("{at}.check"), &mut ig);
            }
        }
    }
    ig
}

/// Everything wrong with a (normalized) manifest; empty means valid.
pub fn validate(m: &Manifest) -> Vec<String> {
    let mut e: Vec<String> = vec![];
    let mut err = |r: Result<(), String>| {
        if let Err(x) = r {
            e.push(x);
        }
    };
    let text = |what: &str, s: &str, max: usize| if s.chars().count() > max { Err(format!("{what} is longer than {max} characters")) } else { Ok(()) };
    let opt_text = |what: &str, s: &Option<String>, max: usize| s.as_deref().map_or(Ok(()), |s| text(what, s, max));
    let in_set = |what: &str, v: &str, set: &[&str]| if set.contains(&v) { Ok(()) } else { Err(format!("{what} {v:?} must be one of {}", set.join(", "))) };
    let unique = |what: &str, ids: Vec<&str>| {
        let mut seen = BTreeSet::new();
        ids.into_iter().find(|i| !seen.insert(*i)).map_or(Ok(()), |d| Err(format!("{what} {d:?} appears twice")))
    };
    let path = |what: &str, p: &str| check_path(p).map_err(|x| format!("{what}: {x}"));
    if m.schema != SCHEMA {
        err(Err(format!("schema must be {SCHEMA:?}")));
    }
    err(check_id("pipeline id", &m.id));
    err(text("title", &m.title, MAX_LABEL));
    if let Some(r) = &m.root {
        err(path("root", r));
    }
    if m.roles.len() > MAX_ROLES {
        err(Err(format!("more than {MAX_ROLES} roles")));
    }
    if m.stages.len() > MAX_STAGES {
        err(Err(format!("more than {MAX_STAGES} stages")));
    }
    if m.items.len() > MAX_ITEMS {
        err(Err(format!("more than {MAX_ITEMS} items")));
    }
    for r in &m.roles {
        err(check_id("role id", &r.id));
        err(text("role label", &r.label, MAX_LABEL));
        err(opt_text("role thread", &r.thread, MAX_LABEL));
    }
    err(unique("role", m.roles.iter().map(|r| r.id.as_str()).collect()));
    let stage_ids: BTreeSet<&str> = m.stages.iter().map(|s| s.id.as_str()).collect();
    for s in &m.stages {
        let at = format!("stage {}", s.id);
        err(check_id("stage id", &s.id));
        err(text(&format!("{at} label"), &s.label, MAX_LABEL));
        if let Some(r) = &s.role {
            if !m.roles.iter().any(|x| &x.id == r) {
                err(Err(format!("{at}: role {r:?} isn't in roles")));
            }
        }
        if let Some(d) = &s.output_dir {
            err(path(&format!("{at} output_dir"), d));
        }
        for k in &s.kinds {
            err(in_set(&format!("{at} kind"), k, &KINDS));
        }
        err(in_set(&format!("{at} gate"), s.gate.as_deref().unwrap_or("user"), &GATES));
        for n in s.needs.iter().flatten() {
            if n == &s.id || !stage_ids.contains(n.as_str()) {
                err(Err(format!("{at}: needs {n:?}, which isn't another stage")));
            }
        }
    }
    err(unique("stage", m.stages.iter().map(|s| s.id.as_str()).collect()));
    for it in &m.items {
        let at = format!("item {}", it.id);
        err(check_id("item id", &it.id));
        err(text(&format!("{at} title"), &it.title, MAX_LABEL));
        err(opt_text(&format!("{at} created"), &it.created, 40));
        for (sid, st) in &it.stages {
            let at = format!("{at} stage {sid}");
            if !stage_ids.contains(sid.as_str()) {
                err(Err(format!("{at}: no such stage")));
            }
            err(in_set(&format!("{at} status"), &st.status, &STATUSES));
            err(opt_text(&format!("{at} agent"), &st.agent, MAX_LABEL));
            err(opt_text(&format!("{at} started"), &st.started, 40));
            err(opt_text(&format!("{at} finished"), &st.finished, 40));
            err(opt_text(&format!("{at} note"), &st.note, MAX_NOTE));
            if st.outputs.len() > MAX_OUTPUTS {
                err(Err(format!("{at}: more than {MAX_OUTPUTS} outputs")));
            }
            for o in &st.outputs {
                err(path(&format!("{at} output"), o));
            }
            if st.choices.len() > MAX_CHOICES {
                err(Err(format!("{at}: more than {MAX_CHOICES} choices")));
            }
            for c in &st.choices {
                err(check_id(&format!("{at} choice id"), &c.id));
                err(text(&format!("{at} choice label"), &c.label, MAX_LABEL));
                if let Some(p) = &c.path {
                    err(path(&format!("{at} choice {}", c.id), p));
                }
            }
            err(unique(&format!("{at} choice"), st.choices.iter().map(|c| c.id.as_str()).collect()));
            if let Some(c) = &st.check {
                err(in_set(&format!("{at} check result"), &c.result, &CHECK_RESULTS));
                if let Some(p) = &c.evidence {
                    err(path(&format!("{at} check evidence"), p));
                }
            }
        }
    }
    err(unique("item", m.items.iter().map(|i| i.id.as_str()).collect()));
    e.truncate(MAX_ERRORS);
    e
}

/// Strict parse: size cap, typed fields (a wrong type is an error), then normalize and validate.
pub fn parse(text: &str) -> Parsed {
    if text.len() > MAX_BYTES {
        return Parsed { errors: vec![format!("bigger than {MAX_BYTES} bytes")], ..Default::default() };
    }
    match serde_json::from_str::<Manifest>(text) {
        Err(e) => Parsed { errors: vec![format!("not a valid manifest: {e}")], ..Default::default() },
        Ok(mut m) => {
            let ignored = normalize(&mut m);
            let errors = validate(&m);
            Parsed { manifest: Some(m), errors, ignored }
        }
    }
}

fn rel(id: &str) -> String {
    format!("{SUBDIR}/{id}.json")
}

/// Read one pipeline file (no links on the way, size-capped). Err: missing or unreadable.
pub fn load(ws: &Path, id: &str) -> Result<Parsed, String> {
    use std::io::Read;
    check_id("pipeline id", id)?;
    let p = crate::tasks::confined(ws, &rel(id))?;
    crate::tasks::no_links(ws, &p)?;
    let f = std::fs::File::open(&p).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => format!("no pipeline {id}"),
        _ => format!("pipeline {id} can't be opened: {e}"),
    })?;
    if !f.metadata().map(|m| m.is_file()).unwrap_or(false) {
        return Err(format!("pipeline {id} isn't a regular file"));
    }
    let mut buf = Vec::new();
    f.take(MAX_BYTES as u64 + 1).read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8(buf).map_err(|_| format!("pipeline {id} isn't UTF-8"))?;
    let mut parsed = parse(&text);
    if let Some(m) = &parsed.manifest {
        if m.id != id {
            parsed.errors.push(format!("the file is {id}.json but its id is {:?}", m.id));
        }
    }
    Ok(parsed)
}

/// Every pipeline in the workspace, by id (at most MAX_PIPELINES).
pub fn list(ws: &Path) -> Vec<(String, Parsed)> {
    let mut ids = pipeline_ids(ws);
    ids.sort();
    ids.truncate(MAX_PIPELINES);
    ids.into_iter().filter_map(|id| load(ws, &id).ok().map(|p| (id, p))).collect()
}

/// The ids of the pipeline files in the workspace (names only: nothing is read or parsed).
fn pipeline_ids(ws: &Path) -> Vec<String> {
    let dir = crate::tasks::confined(ws, SUBDIR)
        .and_then(|d| crate::tasks::no_links(ws, &d).map(|_| d))
        .and_then(|d| std::fs::read_dir(d).map_err(|e| e.to_string()));
    let Ok(dir) = dir else { return vec![] };
    dir.flatten()
        .filter_map(|e| e.file_name().to_str()?.strip_suffix(".json").map(str::to_string))
        .filter(|id| check_id("", id).is_ok())
        .collect()
}

/// The window's list: one summary per pipeline, errors included.
pub fn list_json(ws: &Path) -> Value {
    let rows: Vec<Value> = list(ws).into_iter().map(|(id, p)| {
        let m = p.manifest.as_ref();
        json!({"id": id, "title": m.map_or("", |m| m.title.as_str()),
               "stages": m.map_or(0, |m| m.stages.len()), "items": m.map_or(0, |m| m.items.len()),
               "ok": m.is_some() && p.errors.is_empty(), "errors": p.errors, "ignored": p.ignored})
    }).collect();
    json!({"v": 1, "pipelines": rows})
}

/// Write `bytes` to `.orchestrator/<rel>` atomically: a new temp file beside it, synced, then
/// renamed over the old one, so a reader sees the old file or the new one, never half.
fn write_atomic(ws: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let p = crate::tasks::prepare(ws, rel)?;
    crate::durable::write_atomic(&p, bytes).map_err(|e| format!("can't write {rel}: {e}"))
}

pub(crate) fn gate_rank(g: Option<&str>) -> usize {
    GATES.iter().position(|x| Some(*x) == g).unwrap_or(0)
}

/// The first decision-like key anywhere in `v`.
fn find_decision_key(v: &Value) -> Option<String> {
    match v {
        Value::Object(m) => m.iter().find_map(|(k, v)| if is_decision_key(k) { Some(k.clone()) } else { find_decision_key(v) }),
        Value::Array(a) => a.iter().find_map(find_decision_key),
        _ => None,
    }
}

fn only_keys(what: &str, v: &Value, keys: &[&str]) -> Result<(), String> {
    let o = v.as_object().ok_or_else(|| format!("{what} must be an object"))?;
    match o.keys().find(|k| !keys.contains(&k.as_str())) {
        Some(k) => Err(format!("{what}: unknown field {k:?} (allowed: {})", keys.join(", "))),
        None => Ok(()),
    }
}

fn from<T: serde::de::DeserializeOwned>(what: &str, v: &Value) -> Result<T, String> {
    serde_json::from_value(v.clone()).map_err(|e| format!("{what}: {e}"))
}

fn opt_str(v: &Value, k: &str) -> Result<Option<String>, String> {
    match v.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("{k} must be a string")),
    }
}

fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// "now" means the current time (UTC, RFC 3339).
fn time_arg(v: &Value, k: &str) -> Result<Option<String>, String> {
    Ok(opt_str(v, k)?.map(|s| if s == "now" { now() } else { s }))
}

/// The `pipeline_update` tool, for the workspace `ws` only: create the pipeline or change it,
/// validate the result and write it atomically. Returns the new manifest and a summary.
/// Refuses decision-like fields and any gate change that loosens a stage.
pub fn update(ws: &Path, args: &Value) -> Result<(Manifest, String), String> {
    save(ws, args, false)
}

/// `update` for a pipeline that doesn't exist yet (a starter template, P4): refuses an id
/// that has a file (even a broken one) under the same lock hold, so it never merges into or
/// overwrites a pipeline. Caps and validation as `update`.
pub(crate) fn create(ws: &Path, args: &Value) -> Result<(Manifest, String), String> {
    save(ws, args, true)
}

/// The stage statuses whose `output_dir` the output-folder watch (P3) reads.
pub(crate) const WATCHED: [&str; 3] = ["working", "review", "redo"];

/// An output path as a comparison key: `/` separators, lowercase, no leading `./`.
pub(crate) fn out_key(p: &str) -> String {
    let k = p.replace('\\', "/").to_lowercase();
    k.trim_start_matches("./").to_string()
}

/// Add files the output-folder watch (P3) found: `(item, stage, paths)`, appended to that
/// stage's outputs under the lock, re-read from the file (an agent's update in between is
/// kept). Never removes or reorders an output and changes nothing else; a path already
/// there (any case or separator) is skipped, a stage no longer working, in review or redo
/// takes nothing, and no stage goes over `MAX_OUTPUTS`. Validated and written atomically
/// like `update`. `Some` the new manifest when anything was added.
pub(crate) fn add_outputs(ws: &Path, id: &str, adds: &[(String, String, Vec<String>)]) -> Result<Option<Manifest>, String> {
    check_id("pipeline id", id)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let p = load(ws, id)?;
    let mut m = match p.manifest {
        Some(m) if p.errors.is_empty() => m,
        _ => return Err(format!("pipeline {id} can't be read: {}", p.errors.join("; "))),
    };
    let mut n = 0;
    for (item, stage, paths) in adds {
        let Some(st) = m.items.iter_mut().find(|i| &i.id == item).and_then(|i| i.stages.get_mut(stage)) else { continue };
        if !WATCHED.contains(&st.status.as_str()) {
            continue;
        }
        for p in paths {
            if st.outputs.len() >= MAX_OUTPUTS {
                break;
            }
            if !st.outputs.iter().any(|o| out_key(o) == out_key(p)) {
                st.outputs.push(p.clone());
                n += 1;
            }
        }
    }
    if n == 0 {
        return Ok(None);
    }
    let errors = validate(&m);
    if !errors.is_empty() {
        return Err(format!("not saved: {}", errors.join("; ")));
    }
    let text = serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?;
    if text.len() > MAX_BYTES {
        return Err(format!("not saved: the manifest would be bigger than {MAX_BYTES} bytes"));
    }
    write_atomic(ws, &rel(id), text.as_bytes())?;
    Ok(Some(m))
}

/// `update` (`only_new`: false) and `create` (true).
fn save(ws: &Path, args: &Value, only_new: bool) -> Result<(Manifest, String), String> {
    if let Some(k) = find_decision_key(args) {
        return Err(format!("{k:?}: decisions (approve, redo, pick) are the user's, made in the window; agents can't set them"));
    }
    only_keys("pipeline_update", args, &["pipeline", "title", "root", "roles", "stages", "items", "updates"])?;
    let id = args.get("pipeline").and_then(Value::as_str).ok_or("pipeline (its id) is required")?;
    check_id("pipeline id", id)?;
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (mut m, made) = match load(ws, id) {
        Ok(_) if only_new => return Err(format!("not created: pipeline {id} already exists")),
        Ok(Parsed { manifest: Some(m), .. }) => (m, false),
        Ok(p) => return Err(format!("pipeline {id} can't be read: {}", p.errors.join("; "))),
        // Only a missing file means "no pipeline yet"; any other failure must never lead to a
        // fresh manifest written over what is there.
        Err(e) if e == format!("no pipeline {id}") => {
            // Count the files, don't parse them (up to 100 x 1 MB) under the lock.
            if pipeline_ids(ws).len() >= MAX_PIPELINES {
                return Err(format!("not created: the workspace already has {MAX_PIPELINES} pipelines"));
            }
            (Manifest { schema: SCHEMA.into(), id: id.into(), ..Default::default() }, true)
        }
        Err(e) => return Err(e),
    };
    if let Some(t) = opt_str(args, "title")? {
        m.title = t;
    }
    if let Some(r) = opt_str(args, "root")? {
        m.root = Some(r);
    }
    for v in args.get("roles").and_then(Value::as_array).into_iter().flatten() {
        only_keys("role", v, &["id", "label", "thread"])?;
        let r: Role = from("role", v)?;
        match m.roles.iter_mut().find(|x| x.id == r.id) {
            Some(x) => *x = r,
            None => m.roles.push(r),
        }
    }
    for v in args.get("stages").and_then(Value::as_array).into_iter().flatten() {
        only_keys("stage", v, &["id", "label", "role", "output_dir", "kinds", "gate", "needs"])?;
        let mut s: Stage = from("stage", v)?;
        match m.stages.iter_mut().find(|x| x.id == s.id) {
            Some(x) => {
                // Omitted: keep the gate it has. Given: never looser than before.
                if s.gate.is_none() {
                    s.gate = x.gate.clone();
                }
                if gate_rank(s.gate.as_deref()) > gate_rank(x.gate.as_deref()) {
                    return Err(format!("stage {}: gate {:?} would loosen {:?}; only the user can loosen a gate",
                        s.id, s.gate.as_deref().unwrap_or("user"), x.gate.as_deref().unwrap_or("user")));
                }
                *x = s;
            }
            None => m.stages.push(s),
        }
    }
    for v in args.get("items").and_then(Value::as_array).into_iter().flatten() {
        only_keys("item", v, &["id", "title", "created", "cover"])?;
        let iid = v.get("id").and_then(Value::as_str).ok_or("item id is required")?;
        let title = opt_str(v, "title")?;
        let created = time_arg(v, "created")?;
        let cover = opt_str(v, "cover")?;
        match m.items.iter_mut().find(|x| x.id == iid) {
            Some(x) => {
                if let Some(t) = title {
                    x.title = t;
                }
                if created.is_some() {
                    x.created = created;
                }
                if cover.is_some() {
                    x.cover = cover;
                }
            }
            None => m.items.push(Item {
                id: iid.into(), title: title.unwrap_or_default(),
                created: Some(created.unwrap_or_else(now)), cover, ..Default::default()
            }),
        }
    }
    let mut changed = 0;
    for v in args.get("updates").and_then(Value::as_array).into_iter().flatten() {
        only_keys("update", v, &["item", "stage", "status", "agent", "started", "finished", "outputs", "choices", "check", "note"])?;
        let iid = v.get("item").and_then(Value::as_str).ok_or("update: item is required")?;
        let sid = v.get("stage").and_then(Value::as_str).ok_or("update: stage is required")?;
        if !m.stages.iter().any(|s| s.id == sid) {
            return Err(format!("update: no stage {sid:?} in pipeline {id}"));
        }
        let it = m.items.iter_mut().find(|x| x.id == iid).ok_or_else(|| format!("update: no item {iid:?} (add it with items first)"))?;
        let st = it.stages.entry(sid.to_string()).or_insert_with(|| StageState { status: todo(), ..Default::default() });
        if let Some(s) = opt_str(v, "status")? {
            st.status = s;
        }
        if let Some(a) = opt_str(v, "agent")? {
            st.agent = Some(a);
        }
        if let Some(t) = time_arg(v, "started")? {
            st.started = Some(t);
        }
        if let Some(t) = time_arg(v, "finished")? {
            st.finished = Some(t);
        }
        if let Some(n) = opt_str(v, "note")? {
            st.note = Some(n);
        }
        if let Some(o) = v.get("outputs") {
            st.outputs = from("outputs", o)?;
        }
        if let Some(c) = v.get("choices") {
            for ch in c.as_array().into_iter().flatten() {
                only_keys("choice", ch, &["id", "label", "path"])?;
            }
            st.choices = from("choices", c)?;
        }
        if let Some(c) = v.get("check") {
            only_keys("check", c, &["result", "evidence"])?;
            st.check = Some(from("check", c)?);
        }
        changed += 1;
    }
    // A cover that isn't one of the item's listed files is dropped (not saved); say so.
    let dropped: Vec<String> = normalize(&mut m).into_iter().filter(|x| x.contains(".cover: ")).collect();
    let errors = validate(&m);
    if !errors.is_empty() {
        return Err(format!("not saved: {}", errors.join("; ")));
    }
    let text = serde_json::to_string_pretty(&m).map_err(|e| e.to_string())?;
    if text.len() > MAX_BYTES {
        return Err(format!("not saved: the manifest would be bigger than {MAX_BYTES} bytes"));
    }
    write_atomic(ws, &rel(id), text.as_bytes())?;
    let how = if made { "created" } else { "updated" };
    let mut msg = format!("{how} {}/{} ({} stages, {} items, {changed} stage updates)", crate::tasks::DIR, rel(id), m.stages.len(), m.items.len());
    if !dropped.is_empty() {
        msg.push_str(&format!("; not kept: {}", dropped.join("; ")));
    }
    Ok((m.clone(), msg))
}

#[cfg(test)]
#[path = "pipeline_tests.rs"]
pub(crate) mod tests;
