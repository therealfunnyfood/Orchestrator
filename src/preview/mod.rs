//! Device preview (docs/device-preview-design.md): the per-workspace state and its two write
//! ops. S1 builds the phone-frame (web) source only.
//!
//! - `preview_set` (ordinary view state: source, URL, device, orientation, zoom) is a window
//!   op like the other UI ops; agents get their own path in S2 (`preview_open`).
//! - `preview_prefs_user` (the user's own choices: which non-loopback URL may load, and the
//!   "agents may start sessions / builds" opt-ins) is `WindowAlways`: it takes a
//!   `WindowSeal`, has no HTTP route, no MCP tool and no phone intent (§7).

pub mod appetize;
pub mod github;
pub mod headless;
pub mod http;
pub mod mac_ssh;
pub mod web;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The preview state of one workspace (saved in `state.json`, every field defaulted).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewState {
    /// "" or "web" (the phone frame). Later slices add "cloud" and "mac".
    pub source: String,
    /// The URL the frame shows (checked by `web::check_url` when set and again when shown).
    pub web_url: String,
    /// A preset id from `web::PRESETS`, or "custom" (then `custom_w` × `custom_h`).
    pub device: String,
    pub custom_w: u32,
    pub custom_h: u32,
    /// "portrait" (the default) or "landscape".
    pub orientation: String,
    /// Percent, `ZOOM_MIN..=ZOOM_MAX`; 0 means 100.
    pub zoom: u32,
    /// Window only: the exact non-loopback URL the user clicked "Load" on.
    pub web_url_approved: String,
    /// Window only: the user's opt-ins (used by S6 and S7).
    pub agents_start_sessions: bool,
    pub agents_start_builds: bool,
    /// Cloud (S5): the embed `device` (an `appetize::DEVICES` id, "" for Appetize's default).
    pub cloud_device: String,
    /// The workspace's Appetize app, so later uploads update it (§1).
    pub cloud_build: Option<BuildRef>,
    /// The last cloud check or action's outcome, already cleaned (`appetize::clean`).
    pub cloud_status: String,
    /// An agent's cloud open asked for a session to start on its own (S6), with the user's
    /// opt-in on at the time (`agent_opened_cloud`). Never saved, so a restart never starts
    /// one; the user's own source change ends it.
    #[serde(skip)]
    pub cloud_autoplay: bool,
    /// The GitHub build (S7). The repo and workflow are window only (`preview_prefs_user`): the
    /// app's token would otherwise be pointed at any repo an agent names.
    pub gh: GhState,
    /// The user's own Mac over SSH (S8). Host, user and udid are window only
    /// (`preview_prefs_user`): they decide where the app connects.
    pub mac: MacState,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MacState {
    pub host: String,
    pub user: String,
    /// The simulator's UUID ("" for the booted one).
    pub udid: String,
    /// The last Mac check, install or stream outcome (cleaned), for the panel.
    pub status: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GhState {
    pub owner: String,
    pub repo: String,
    /// The workflow file name ("" means `github::WORKFLOW`).
    pub workflow: String,
    pub last: GhRun,
}

impl GhState {
    pub fn workflow(&self) -> &str {
        if self.workflow.is_empty() { github::WORKFLOW } else { &self.workflow }
    }
}

/// The workspace's latest build (§7). Never a token.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GhRun {
    pub request_id: String,
    pub run_id: u64,
    /// waiting_approval | dispatching | queued | running | downloading | uploading | ready |
    /// failed | denied
    pub status: String,
    /// The cleaned, redacted detail (an error, or what's ready).
    pub note: String,
    pub started_at: u64,
    /// The run's GitHub page (`https://github.com/` only; opened only on the user's click).
    pub url: String,
    /// The Needs-you entry waiting for the user's approval.
    pub need_id: String,
    /// The checked inputs (so the approval starts exactly what was asked).
    pub args: Option<github::BuildArgs>,
}

/// An uploaded build (§1): `id` is the Appetize publicKey.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BuildRef {
    pub provider: String,
    pub id: String,
    pub platform: String,
    pub version: u64,
    pub uploaded_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    Ready,
    NeedsSetup(String),
    Offline,
    AuthFailed,
    QuotaExhausted(String),
    Unavailable(String),
}

impl std::fmt::Display for Health {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Health::Ready => write!(f, "Ready"),
            Health::NeedsSetup(m) => write!(f, "Needs setup: {m}"),
            Health::Offline => write!(f, "Offline: can't reach Appetize"),
            Health::AuthFailed => write!(f, "Token rejected by Appetize; paste a new one"),
            Health::QuotaExhausted(m) => write!(f, "Your Appetize minutes look used up. Check your plan. ({m})"),
            Health::Unavailable(m) => write!(f, "Unavailable: {m}"),
        }
    }
}

/// A source's failure (§6). Every message in it is already cleaned (`appetize::clean`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewError {
    NeedsSetup,
    Offline,
    Auth,
    Quota(String),
    NotFound(String),
    Provider { status: u16, msg: String },
    /// Refused before any network call (a bad path or value).
    Refused(String),
    Busy,
    Timeout,
    /// Something this source can't do (§2, D2).
    Unsupported(&'static str),
}

impl std::fmt::Display for PreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PreviewError::NeedsSetup => write!(f, "No Appetize API token yet: add it under Cloud device tokens"),
            PreviewError::Offline => write!(f, "Offline: can't reach Appetize"),
            PreviewError::Auth => write!(f, "Token rejected by Appetize; the user must paste a new one"),
            PreviewError::Quota(m) => write!(f, "Appetize minutes or quota look used up (don't retry): {m}"),
            PreviewError::NotFound(m) => write!(f, "Appetize doesn't know that app: {m}"),
            PreviewError::Provider { status, msg } => write!(f, "Appetize error {status}: {msg}"),
            PreviewError::Refused(m) => write!(f, "{m}"),
            PreviewError::Busy => write!(f, "Another cloud preview action is still running"),
            PreviewError::Timeout => write!(f, "Appetize didn't answer in time"),
            PreviewError::Unsupported(m) => write!(f, "Unsupported: {m}"),
        }
    }
}

fn str_field<'a>(msg: &'a Value, k: &str) -> Result<Option<&'a str>, String> {
    match msg.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s)),
        Some(_) => Err(format!("{k} must be text")),
    }
}

fn bool_field(msg: &Value, k: &str) -> Result<Option<bool>, String> {
    match msg.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("{k} must be true or false")),
    }
}

fn num_field(msg: &Value, k: &str, lo: u32, hi: u32) -> Result<Option<u32>, String> {
    match msg.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64() {
            Some(n) if (lo as u64..=hi as u64).contains(&n) => Ok(Some(n as u32)),
            _ => Err(format!("{k} must be a whole number from {lo} to {hi}")),
        },
    }
}

/// A URL field: "" clears it; anything else must pass `web::check_url`.
fn url_field(msg: &Value, k: &str, app_port: u16, token: &str) -> Result<Option<String>, String> {
    match str_field(msg, k)?.map(str::trim) {
        None => Ok(None),
        Some("") => Ok(Some(String::new())),
        Some(u) => web::check_url(u, app_port, token).map(|c| Some(c.url)),
    }
}

/// `preview_set`: the fields present in `msg`, all checked before any is changed.
pub fn apply_view(st: &mut PreviewState, msg: &Value, app_port: u16, token: &str) -> Result<(), String> {
    let source = match str_field(msg, "source")? {
        None => None,
        Some(s @ ("" | "web" | "cloud" | "mac")) => Some(s.to_string()),
        Some(s) => return Err(format!("no preview source {s}")),
    };
    let web_url = url_field(msg, "web_url", app_port, token)?;
    let device = match str_field(msg, "device")? {
        None => None,
        Some(d) if d == "custom" || web::PRESETS.iter().any(|p| p.id == d) => Some(d.to_string()),
        Some(d) => return Err(format!("no device preset {d}")),
    };
    let custom_w = num_field(msg, "custom_w", web::CUSTOM_MIN, web::CUSTOM_MAX)?;
    let custom_h = num_field(msg, "custom_h", web::CUSTOM_MIN, web::CUSTOM_MAX)?;
    let orientation = match str_field(msg, "orientation")? {
        None => None,
        Some(o @ ("portrait" | "landscape")) => Some(o.to_string()),
        Some(o) => return Err(format!("orientation is portrait or landscape, not {o}")),
    };
    let zoom = num_field(msg, "zoom", web::ZOOM_MIN, web::ZOOM_MAX)?;
    let cloud_device = match str_field(msg, "cloud_device")? {
        None => None,
        Some(d) if d.is_empty() || appetize::DEVICES.iter().any(|(id, _)| *id == d) => Some(d.to_string()),
        Some(d) => return Err(format!("no cloud device {d}")),
    };
    if let Some(v) = source {
        st.source = v;
        st.cloud_autoplay = false;
    }
    if let Some(v) = cloud_device { st.cloud_device = v; }
    if let Some(v) = web_url { st.web_url = v; }
    if let Some(v) = device { st.device = v; }
    if let Some(v) = custom_w { st.custom_w = v; }
    if let Some(v) = custom_h { st.custom_h = v; }
    if let Some(v) = orientation { st.orientation = v; }
    if let Some(v) = zoom { st.zoom = v; }
    Ok(())
}

/// `preview_prefs_user` (window only): the fields present in `msg`, all checked first.
pub fn apply_prefs_user(st: &mut PreviewState, msg: &Value, app_port: u16, token: &str) -> Result<(), String> {
    let approved = url_field(msg, "web_url_approved", app_port, token)?;
    let sessions = bool_field(msg, "agents_start_sessions")?;
    let builds = bool_field(msg, "agents_start_builds")?;
    // S7: the GitHub repo and workflow; "" clears a field, anything else matches its allowlist.
    let gh = |k: &str, ok: fn(&str) -> bool| -> Result<Option<String>, String> {
        match str_field(msg, k)?.map(str::trim) {
            Some(v) if !v.is_empty() && !ok(v) => Err(format!("{k}: not a valid GitHub name")),
            v => Ok(v.map(str::to_string)),
        }
    };
    let (owner, repo, workflow) = (gh("gh_owner", github::owner_ok)?, gh("gh_repo", github::repo_ok)?, gh("gh_workflow", github::workflow_ok)?);
    // S8: where the app connects over SSH; "" clears a field, anything else matches its allowlist.
    let mac = |k: &str, ok: fn(&str) -> bool| -> Result<Option<String>, String> {
        match str_field(msg, k)?.map(str::trim) {
            Some(v) if !v.is_empty() && !ok(v) => Err(format!("{k}: not a valid value (letters, digits, '.', '-', '_'; not starting with '-')")),
            v => Ok(v.map(str::to_string)),
        }
    };
    let (host, user, udid) = (mac("mac_host", mac_ssh::host_ok)?, mac("mac_user", mac_ssh::user_ok)?, mac("mac_udid", mac_ssh::udid_ok)?);
    if let Some(v) = host { st.mac.host = v; }
    if let Some(v) = user { st.mac.user = v; }
    if let Some(v) = udid { st.mac.udid = v; }
    if let Some(v) = owner { st.gh.owner = v; }
    if let Some(v) = repo { st.gh.repo = v; }
    if let Some(v) = workflow { st.gh.workflow = v; }
    if let Some(v) = approved { st.web_url_approved = v; }
    if let Some(v) = sessions { st.agents_start_sessions = v; }
    if let Some(v) = builds { st.agents_start_builds = v; }
    Ok(())
}

/// The MCP tool an agent opens the preview with (S2, §3). Which workspace comes from the
/// caller's key in mcp.rs, never from an argument.
pub const OPEN_TOOL: &str = "preview_open";

/// Why agents can't drive the cloud device: Appetize's SDK doesn't run in an isolated
/// (opaque-origin) frame (the D2 spike, docs/device-preview-s6-spike.md), so the panel shows
/// the plain embed, and the frame is never loosened to make the SDK work.
pub const CLOUD_AGENT: &str = "agents can't take cloud screenshots or open deep links: Appetize's SDK can't run in the preview's isolated frame. Ask the user to look at the Device preview tab, or use the web source";

/// `preview_open`'s listing. The cloud source shows the workspace's uploaded build; the
/// `build` argument (one build per workspace) and `deep_link` (Unsupported) aren't offered.
pub fn open_tool() -> Value {
    let devices: Vec<&str> = web::PRESETS.iter().map(|p| p.id).collect();
    json!({
        "name": OPEN_TOOL,
        "description": "Show a web page in this workspace's Device preview panel (a phone-sized frame; Chromium/WebView2, not real iOS), or (source cloud) the workspace's build uploaded to Appetize. The user's tab gets a badge; it isn't switched to or focused. A loopback URL (localhost, 127.0.0.1) shows at once; any other host waits for the user's \"Load\" click. The app's own address is refused. A cloud session starts on its own only if the user allowed agents to start sessions (it uses their Appetize minutes); otherwise the user presses play. Agents can't take cloud screenshots or open deep links. Returns what the panel shows now.",
        "inputSchema": {"type": "object", "properties": {
            "url": {"type": "string", "description": "http(s) URL to show; \"\" clears it"},
            "source": {"type": "string", "enum": ["web", "cloud"], "description": "web: the phone frame; cloud: the uploaded build on Appetize"},
            "device": {"type": "string", "enum": devices, "description": "web only (the user picks the cloud device)"},
            "orientation": {"type": "string", "enum": ["portrait", "landscape"]},
        }},
    })
}

/// An agent's `preview_open` arguments as a `preview_set` message, for `apply_view` (which
/// checks every value, URLs with `web::check_url`). Only these names: never the user's own
/// fields or a workspace.
pub fn open_msg(args: &Value) -> Result<Value, String> {
    let empty = serde_json::Map::new();
    let obj = match args {
        Value::Null => &empty,
        Value::Object(o) => o,
        _ => return Err("arguments must be an object".into()),
    };
    if obj.contains_key("deep_link") {
        return Err(PreviewError::Unsupported(CLOUD_AGENT).to_string());
    }
    let mut msg = json!({"source": "web"});
    for (k, v) in obj {
        match k.as_str() {
            "url" => msg["web_url"] = v.clone(),
            "source" if v != "web" && v != "cloud" => return Err("preview_open's source is web or cloud".into()),
            "source" | "device" | "orientation" => msg[k.as_str()] = v.clone(),
            _ => return Err(format!("unknown field {k}")),
        }
    }
    if msg["source"] == "cloud" && (msg.get("device").is_some() || msg.get("web_url").is_some()) {
        return Err("the cloud source takes only orientation (the user picks the cloud device)".into());
    }
    Ok(msg)
}

/// After an agent's cloud open (S6, §3): a session may start on its own only if the user's
/// "agents may start sessions" opt-in is on now; `autoplay` checks it again.
pub fn agent_opened_cloud(st: &mut PreviewState) {
    st.cloud_autoplay = st.agents_start_sessions;
}

/// Whether the embed starts a session on its own: an agent asked, and the opt-in is still on.
fn autoplay(st: &PreviewState) -> bool {
    st.cloud_autoplay && st.agents_start_sessions
}

/// What `preview_open` tells the agent: the honest state of the panel (`view_json`).
pub fn open_result(view: &Value) -> String {
    if view["source"] == "cloud" {
        let c = &view["cloud"];
        let health = if c["embed"].is_null() { "needs_build" } else { "showing" };
        let note = match (health, c["autoplay"] == true) {
            ("needs_build", _) => "No build uploaded yet: the user uploads one in the Device preview tab.",
            (_, true) => "The session starts on its own (the user allowed agents to start sessions; it uses their Appetize minutes).",
            _ => "The user presses play to start a session. Agents can't take cloud screenshots or open deep links.",
        };
        return json!({
            "health": health, "source": "cloud", "real_ios": c["build"]["platform"] == "ios", "shows": c["embed"],
            "session_starts": c["autoplay"], "device": c["device"], "orientation": view["orientation"], "note": note,
        })
        .to_string();
    }
    let health = if !view["error"].is_null() { "error" } else if !view["needs_load"].is_null() { "waiting_for_load" } else if !view["frame"].is_null() { "showing" } else { "empty" };
    let note = match health {
        "waiting_for_load" => "Not loopback: it shows after the user clicks Load in the Device preview tab.",
        "showing" => "Shown in a phone-sized frame (Chromium, not WebKit or real iOS). The user's tab is badged, not switched to.",
        "error" => "The saved URL isn't allowed now; the panel shows the reason.",
        _ => "No URL set.",
    };
    json!({
        "health": health, "source": view["source"], "real_ios": false, "shows": view["frame"],
        "needs_load": view["needs_load"], "error": view["error"], "device": view["device"],
        "w": view["w"], "h": view["h"], "orientation": view["orientation"], "banner": view["banner"], "note": note,
    })
    .to_string()
}

/// What the saved URL may do now, by the S1 rules (checked again each time: the app's port
/// can change between runs, which could make a saved loopback URL the app's own origin).
pub enum Shown {
    Empty,
    /// Loopback, or the exact URL the user clicked "Load" on: the only URL that may load.
    Frame(String),
    /// Another host the user hasn't loaded.
    NeedsLoad(String),
    Refused(String),
}

pub fn shown(st: &PreviewState, app_port: u16, token: &str) -> Shown {
    if st.web_url.is_empty() {
        return Shown::Empty;
    }
    match web::check_url(&st.web_url, app_port, token) {
        Ok(c) => match c.kind {
            web::UrlKind::Loopback => Shown::Frame(c.url),
            web::UrlKind::NeedsLoad { .. } if st.web_url_approved == c.url => Shown::Frame(c.url),
            web::UrlKind::NeedsLoad { host } => Shown::NeedsLoad(host),
        },
        Err(e) => Shown::Refused(e),
    }
}

/// The frame's preset (the first if unknown) and its size after rotation.
fn frame_size(st: &PreviewState) -> (&'static web::Preset, u32, u32) {
    let preset = web::PRESETS.iter().find(|p| p.id == st.device).unwrap_or(&web::PRESETS[0]);
    let (w, h) = if st.device == "custom" && st.custom_w > 0 && st.custom_h > 0 { (st.custom_w, st.custom_h) } else { (preset.w, preset.h) };
    if st.orientation == "landscape" { (preset, h, w) } else { (preset, w, h) }
}

/// What the panel shows. `frame` is the only URL the page may put in the iframe, and it's
/// null unless the rules allow it now (`shown`).
pub fn view_json(st: &PreviewState, app_port: u16, token: &str) -> Value {
    let (preset, w, h) = frame_size(st);
    let landscape = st.orientation == "landscape";
    let (mut frame, mut needs_load, mut error) = (Value::Null, Value::Null, Value::Null);
    match shown(st, app_port, token) {
        Shown::Empty => {}
        Shown::Frame(u) => frame = json!(u),
        Shown::NeedsLoad(host) => needs_load = json!(host),
        Shown::Refused(e) => error = json!(e),
    }
    let presets: Vec<Value> = web::PRESETS.iter().map(|p| json!({"id": p.id, "name": p.name, "w": p.w, "h": p.h})).collect();
    json!({
        "source": if st.source.is_empty() { "web" } else { st.source.as_str() },
        "web_url": st.web_url, "frame": frame, "needs_load": needs_load, "error": error,
        "device": if st.device == "custom" { "custom" } else { preset.id },
        "custom_w": st.custom_w, "custom_h": st.custom_h, "w": w, "h": h,
        "orientation": if landscape { "landscape" } else { "portrait" },
        "zoom": if st.zoom == 0 { 100 } else { st.zoom },
        "zoom_min": web::ZOOM_MIN, "zoom_max": web::ZOOM_MAX, "custom_min": web::CUSTOM_MIN, "custom_max": web::CUSTOM_MAX,
        "presets": presets, "banner": web::BANNER,
        "agents_start_sessions": st.agents_start_sessions, "agents_start_builds": st.agents_start_builds,
        "cloud": cloud_json(st),
        "gh": {
            "owner": st.gh.owner, "repo": st.gh.repo, "workflow": st.gh.workflow(), "kinds": github::KINDS, "cost": github::COST,
            "last": {"status": st.gh.last.status, "note": st.gh.last.note, "url": st.gh.last.url, "started_at": st.gh.last.started_at, "need_id": st.gh.last.need_id},
        },
        // S8: never the frame key (that goes only to the main window).
        "mac": {"host": st.mac.host, "user": st.mac.user, "udid": st.mac.udid, "status": st.mac.status, "fps": mac_ssh::FPS},
    })
}

/// The cloud card (S5): the build, its embed URL (`autoplay=false`), the device list, the
/// last cleaned status and whether an action is running. No token, not even whether the
/// value works beyond the status line.
fn cloud_json(st: &PreviewState) -> Value {
    let embed = st.cloud_build.as_ref().and_then(|b| appetize::embed_url(&b.id, &st.cloud_device, st.orientation == "landscape", autoplay(st)).ok());
    let devices: Vec<Value> = appetize::DEVICES.iter().map(|(id, name)| json!({"id": id, "name": name})).collect();
    json!({
        "build": st.cloud_build, "embed": embed, "device": st.cloud_device, "devices": devices,
        "status": st.cloud_status, "busy": cloud::busy(), "autoplay": embed.is_some() && autoplay(st),
    })
}

/// The window's `preview_cloud` op (S5, `WindowAlways`): one cloud action at a time, app-wide.
pub mod cloud {
    use super::appetize::{Appetize, TOKEN};
    use super::{BuildRef, PreviewError};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Run one checked action (`upload`: from `appetize::check_upload`). The token is read
    /// from the vault here, at request time. Returns the status line (cleaned, not yet
    /// redacted) and the workspace's new build: `Some(None)` after a delete.
    pub fn run(http: &dyn super::http::Http, vault: &crate::vault::Vault, action: &str, upload: Option<&(PathBuf, &'static str)>, build: Option<&BuildRef>) -> (String, Option<Option<BuildRef>>) {
        let key = || vault.get_app(TOKEN);
        let a = Appetize { http, key: &key };
        let existing = build.map(|b| b.id.as_str());
        match (action, upload) {
            ("health", _) => (a.health().to_string(), None),
            ("upload", Some((file, platform))) => match a.upload(file, platform, existing) {
                Ok(b) => (format!("Uploaded the {} build, version {}", b.platform, b.version), Some(Some(b))),
                Err(e) => (e.to_string(), None),
            },
            ("delete", _) => match existing.map(|k| a.delete(k)) {
                Some(Ok(())) | Some(Err(PreviewError::NotFound(_))) => ("Deleted the Appetize app".into(), Some(None)),
                Some(Err(e)) => (e.to_string(), None),
                None => ("No Appetize app to delete".into(), None),
            },
            _ => ("Nothing to do".into(), None),
        }
    }

    static BUSY: AtomicBool = AtomicBool::new(false);

    pub fn busy() -> bool {
        BUSY.load(Ordering::Relaxed)
    }

    /// Held while an action runs; None if one already is.
    pub struct Guard(());

    impl Guard {
        pub fn take() -> Option<Guard> {
            BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Relaxed).ok().map(|_| Guard(()))
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            BUSY.store(false, Ordering::Release);
        }
    }

    /// Held by every test that takes or checks `BUSY`: the flag is app-wide and tests run in
    /// parallel. A tokio mutex, so an async test can hold it across an await.
    #[cfg(test)]
    pub static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
}

#[cfg(test)]
mod build_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::App;
    use std::sync::Arc;

    const PORT: u16 = 7420;
    const TOK: &str = "tok_abcdefghijklmnopqrstuvwxyz0123456789";

    #[test]
    fn view_fields_are_checked_and_all_or_nothing() {
        let mut st = PreviewState::default();
        apply_view(&mut st, &json!({"web_url": "http://localhost:5173/", "device": "pixel-8", "orientation": "landscape", "zoom": 150}), PORT, TOK).unwrap();
        assert_eq!((st.web_url.as_str(), st.device.as_str(), st.orientation.as_str(), st.zoom), ("http://localhost:5173/", "pixel-8", "landscape", 150));
        let before = st.clone();
        for bad in [
            json!({"web_url": "http://127.0.0.1:7420/", "zoom": 60}),
            json!({"zoom": 49}), json!({"zoom": 201}), json!({"device": "nokia"}), json!({"orientation": "sideways"}),
            json!({"source": "android"}), json!({"custom_w": 10}), json!({"web_url": 5}), json!({"zoom": 100, "web_url": "file:///x"}),
            json!({"source": "cloud", "cloud_device": "x&autoplay=true"}),
        ] {
            assert!(apply_view(&mut st, &bad, PORT, TOK).is_err(), "{bad}");
            assert_eq!(st, before, "{bad} changed the state");
        }
        // The ordinary op can't set the user's own fields.
        apply_view(&mut st, &json!({"web_url_approved": "https://example.com/", "agents_start_sessions": true, "agents_start_builds": true}), PORT, TOK).unwrap();
        assert_eq!(st, before);
    }

    #[test]
    fn rotate_swaps_and_custom_sizes_apply() {
        let mut st = PreviewState::default();
        let wh = |st: &PreviewState| {
            let v = view_json(st, PORT, TOK);
            (v["w"].as_u64(), v["h"].as_u64())
        };
        let v = view_json(&st, PORT, TOK);
        assert_eq!((v["device"].as_str(), v["zoom"].as_u64()), (Some("iphone-se"), Some(100)));
        assert_eq!(wh(&st), (Some(375), Some(667)));
        apply_view(&mut st, &json!({"orientation": "landscape"}), PORT, TOK).unwrap();
        assert_eq!(wh(&st), (Some(667), Some(375)));
        apply_view(&mut st, &json!({"device": "custom", "custom_w": 500, "custom_h": 900, "orientation": "portrait"}), PORT, TOK).unwrap();
        assert_eq!(wh(&st), (Some(500), Some(900)));
        assert_eq!(view_json(&st, PORT, TOK)["banner"], web::BANNER);
    }

    /// The frame gets a URL only when the rules allow it now: loopback at once, another host
    /// after the user's Load, never the app's own origin (even a URL saved before the app's
    /// port changed to it).
    #[test]
    fn the_frame_url_is_rechecked_when_shown() {
        let mut st = PreviewState::default();
        assert!(view_json(&st, PORT, TOK)["frame"].is_null());
        apply_view(&mut st, &json!({"web_url": "http://localhost:3000/"}), PORT, TOK).unwrap();
        assert_eq!(view_json(&st, PORT, TOK)["frame"], "http://localhost:3000/");
        let v = view_json(&st, 3000, TOK);
        assert!(v["frame"].is_null() && v["error"].is_string(), "the app now runs on 3000: {v}");
        apply_view(&mut st, &json!({"web_url": "https://example.com/app"}), PORT, TOK).unwrap();
        let v = view_json(&st, PORT, TOK);
        assert!(v["frame"].is_null());
        assert_eq!(v["needs_load"], "example.com");
        apply_prefs_user(&mut st, &json!({"web_url_approved": "https://example.com/other"}), PORT, TOK).unwrap();
        assert!(view_json(&st, PORT, TOK)["frame"].is_null(), "approval is for the exact URL");
        apply_prefs_user(&mut st, &json!({"web_url_approved": "https://example.com/app"}), PORT, TOK).unwrap();
        assert_eq!(view_json(&st, PORT, TOK)["frame"], "https://example.com/app");
        assert!(apply_prefs_user(&mut st, &json!({"web_url_approved": "http://localhost:7420/"}), PORT, TOK).is_err());
        assert!(apply_prefs_user(&mut st, &json!({"agents_start_sessions": "yes"}), PORT, TOK).is_err());
    }

    /// `preview_open` (S2): an agent's arguments become a view change through the same URL
    /// rules; it can't reach the user's own fields, name a workspace, or show the app's origin.
    #[test]
    fn an_agents_open_is_checked_like_the_window_view() {
        let mut st = PreviewState::default();
        let msg = open_msg(&json!({"url": "http://localhost:5173/", "device": "pixel-8", "orientation": "landscape"})).unwrap();
        apply_view(&mut st, &msg, PORT, TOK).unwrap();
        assert_eq!((st.source.as_str(), st.web_url.as_str(), st.device.as_str()), ("web", "http://localhost:5173/", "pixel-8"));
        let before = st.clone();
        for bad in [
            json!({"web_url_approved": "https://example.com/"}), json!({"agents_start_sessions": true}),
            json!({"agents_start_builds": true}), json!({"workspace": "C:/elsewhere"}), json!({"web_url": "http://localhost:1/"}),
            json!({"zoom": 100}), json!("http://localhost:5173/"),
        ] {
            assert!(open_msg(&bad).is_err(), "{bad} was accepted");
        }
        for bad in [
            json!({"url": format!("http://127.0.0.1:{PORT}/")}), json!({"url": format!("http://localhost:{PORT}/x")}),
            json!({"url": "file:///C:/x"}), json!({"url": "javascript:alert(1)"}), json!({"source": "mac"}),
        ] {
            let r = open_msg(&bad).and_then(|m| apply_view(&mut st, &m, PORT, TOK));
            assert!(r.is_err(), "{bad} was accepted");
            assert_eq!(st, before, "{bad} changed the state");
        }
        // What the agent is told: the honest state, never iOS, and a non-loopback URL waits.
        let r: Value = serde_json::from_str(&open_result(&view_json(&st, PORT, TOK))).unwrap();
        assert_eq!((r["source"].as_str(), r["real_ios"].as_bool(), r["health"].as_str()), (Some("web"), Some(false), Some("showing")));
        assert_eq!(r["shows"], "http://localhost:5173/");
        apply_view(&mut st, &open_msg(&json!({"url": "https://example.com/app"})).unwrap(), PORT, TOK).unwrap();
        let r: Value = serde_json::from_str(&open_result(&view_json(&st, PORT, TOK))).unwrap();
        assert_eq!((r["health"].as_str(), r["needs_load"].as_str()), (Some("waiting_for_load"), Some("example.com")));
        assert!(r["shows"].is_null());
    }

    fn cloud_state() -> PreviewState {
        let b = BuildRef { provider: "appetize".into(), id: "pk_abc123".into(), platform: "ios".into(), version: 2, uploaded_at: 1 };
        PreviewState { cloud_build: Some(b), ..Default::default() }
    }

    fn embed(st: &PreviewState) -> String {
        view_json(st, PORT, TOK)["cloud"]["embed"].as_str().unwrap().to_string()
    }

    /// S6, §3: an agent may show the cloud device, but a session starts on its own (autoplay,
    /// which spends the user's minutes) only with the user's "agents may start sessions"
    /// opt-in: checked on the tool call and again whenever the embed is built.
    #[test]
    fn an_agents_cloud_open_starts_a_session_only_with_the_opt_in() {
        let mut st = cloud_state();
        let open = |st: &mut PreviewState| {
            apply_view(st, &open_msg(&json!({"source": "cloud", "orientation": "landscape"})).unwrap(), PORT, TOK).unwrap();
            agent_opened_cloud(st);
        };
        open(&mut st);
        assert_eq!((st.source.as_str(), st.orientation.as_str()), ("cloud", "landscape"));
        assert!(embed(&st).ends_with("&autoplay=false"), "{}", embed(&st));
        let r: Value = serde_json::from_str(&open_result(&view_json(&st, PORT, TOK))).unwrap();
        assert_eq!((r["source"].as_str(), r["health"].as_str(), r["session_starts"].as_bool(), r["real_ios"].as_bool()), (Some("cloud"), Some("showing"), Some(false), Some(true)));
        // Turning the opt-in on later doesn't start a session for an open made without it.
        apply_prefs_user(&mut st, &json!({"agents_start_sessions": true}), PORT, TOK).unwrap();
        assert!(embed(&st).ends_with("&autoplay=false"));
        open(&mut st);
        assert!(embed(&st).ends_with("&autoplay=true"), "{}", embed(&st));
        let r: Value = serde_json::from_str(&open_result(&view_json(&st, PORT, TOK))).unwrap();
        assert_eq!(r["session_starts"].as_bool(), Some(true));
        // Turning it off stops it at once; the user's own view change ends the agent's request.
        apply_prefs_user(&mut st, &json!({"agents_start_sessions": false}), PORT, TOK).unwrap();
        assert!(embed(&st).ends_with("&autoplay=false"));
        apply_prefs_user(&mut st, &json!({"agents_start_sessions": true}), PORT, TOK).unwrap();
        apply_view(&mut st, &json!({"source": "web"}), PORT, TOK).unwrap();
        apply_view(&mut st, &json!({"source": "cloud"}), PORT, TOK).unwrap();
        assert!(embed(&st).ends_with("&autoplay=false"));
        // Never saved: a restart never starts a session.
        st.cloud_autoplay = true;
        assert!(!serde_json::to_string(&st).unwrap().contains("autoplay"));
        // No build yet: nothing to show, and the agent is told so.
        let mut none = PreviewState::default();
        apply_view(&mut none, &open_msg(&json!({"source": "cloud"})).unwrap(), PORT, TOK).unwrap();
        let r: Value = serde_json::from_str(&open_result(&view_json(&none, PORT, TOK))).unwrap();
        assert_eq!((r["health"].as_str(), r["shows"].is_null()), (Some("needs_build"), true));
    }

    /// S6 (D2 spike failed, docs/device-preview-s6-spike.md): agents can't drive the cloud
    /// device, so a deep link or a cloud screenshot is Unsupported, before anything changes.
    #[test]
    fn agent_cloud_screenshots_and_deep_links_are_unsupported() {
        for bad in [json!({"source": "cloud", "deep_link": "myapp://x"}), json!({"deep_link": "myapp://x"})] {
            let e = open_msg(&bad).unwrap_err();
            assert!(e.starts_with("Unsupported: "), "{bad}: {e}");
        }
        let e = headless::screenshot_args(&json!({"source": "cloud"})).unwrap_err();
        assert!(e.starts_with("Unsupported: "), "{e}");
        assert!(open_msg(&json!({"source": "cloud", "device": "pixel-8"})).is_err(), "the user picks the cloud device");
    }

    /// The cloud live view (S6 fallback, §4): the plain Appetize iframe, sandboxed like the web
    /// frame (never loosened, no popups or top navigation), no Referer, built only from the
    /// backend's embed URL (https://appetize.io/embed/, never the app's origin or token), and
    /// kept across state refreshes so an autoplay session isn't restarted.
    #[test]
    fn the_cloud_frame_is_the_sandboxed_plain_iframe() {
        let js = include_str!("../../ui/app.js").replace("\r\n", "\n");
        let at = js.find("\nfunction previewCloudFrame(").expect("ui/app.js defines previewCloudFrame");
        let body = &js[at..at + js[at..].find("\n}\n").expect("previewCloudFrame ends")];
        // The one iframe builder (sandbox and no Referer before src: the S1 test above).
        assert!(body.contains("previewIframe(\"preview-cloud\", url)"), "the cloud frame is built by previewIframe");
        assert!(js.contains("f.setAttribute(\"sandbox\", PREVIEW_SANDBOX); // before src"));
        assert!(body.contains("old.dataset.src === url"), "an unchanged embed isn't reloaded");
        for bad in ["ORCH.token", "location", "srcdoc", "sandbox", "createElement", "f.src", "allow-", "postMessage"] {
            assert!(!body.contains(bad), "previewCloudFrame uses {bad}");
        }
        assert_eq!(ui_sandbox(), "allow-scripts allow-same-origin allow-forms");
        assert!(embed(&cloud_state()).starts_with(appetize::EMBED_BASE) && appetize::EMBED_BASE == "https://appetize.io/embed/");
        assert!(!embed(&cloud_state()).contains(TOK) && !embed(&cloud_state()).contains("127.0.0.1"));
    }

    /// §2: the badge an agent's open puts on the tab never switches the active tab, opens a
    /// tab or moves focus. A text check of the handler in ui/app.js (there's no JS test runner).
    #[test]
    fn an_agents_open_only_badges_the_tab() {
        let js = include_str!("../../ui/app.js").replace("\r\n", "\n");
        assert!(js.contains("if (ev.kind === \"preview\") return previewChanged(ev);"), "the socket hands preview events to previewChanged");
        let at = js.find("\nfunction previewChanged(ev) {").expect("ui/app.js defines previewChanged");
        let body = &js[at..at + js[at..].find("\n}\n").expect("previewChanged ends")];
        assert!(body.contains("S.previewUnread.add("), "it marks the tab unread");
        for bad in ["activate(", "openTab(", "openPreview(", "S.active", "focus(", "popOut(", "pop_out", "S.tabs.push", "S.tabs.splice", "location", "open(", ".click(", "scrollIntoView"] {
            assert!(!body.contains(bad), "previewChanged uses {bad}");
        }
    }

    /// §5: the token cards show what the app sends (a name and a date), build with
    /// textContent only, and send a typed value only to the window-only op.
    #[test]
    fn the_token_cards_show_names_only() {
        let js = include_str!("../../ui/app.js").replace("\r\n", "\n");
        let at = js.find("\nfunction previewTokens(typed) {").expect("ui/app.js defines previewTokens");
        let body = &js[at..at + js[at..].find("\n}\n").expect("previewTokens ends")];
        let pane = &js[js.find("\nfunction renderPreview() {").expect("renderPreview")..];
        let pane = &pane[..pane.find("\n}\n").unwrap()];
        // A typed token isn't lost to a re-render: the card's box is rebuilt only when the
        // token list or the workspace changes, before (and apart from) the rest of the pane,
        // and typed values are carried over only within the same workspace.
        let rebuild = pane.find("tokens.append(previewTokens(typed));").expect("the preview pane shows the cards");
        assert!(pane.contains("const tsig = JSON.stringify([S.state.workspace, S.state.preview_secrets]);") && pane.contains("if (tokens.dataset.sig !== tsig) {"));
        assert!(pane.contains("if (tokens.dataset.ws === String(S.state.workspace)) {"), "a workspace switch drops typed values");
        assert!(rebuild < pane.find("pane.dataset.sig = sig;").unwrap(), "the card is handled before the pane's own early return");
        assert!(body.contains("val.value = typed.get(t.name) || \"\";"), "a carried value goes back only into its own input");
        let read: std::collections::BTreeSet<&str> = body.match_indices("t.").filter(|(i, _)| !body.as_bytes()[i - 1].is_ascii_alphanumeric()).map(|(i, _)| &body[i + 2..]).map(|r| &r[..r.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(r.len())]).collect();
        assert_eq!(read, ["name", "set_at"].into(), "the cards read only a token's name and date");
        for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "console.", "localStorage", "fetch(", "api("] {
            assert!(!body.contains(bad), "previewTokens uses {bad}");
        }
        assert!(body.contains("sendIpc({ op: \"preview_secret_set\", name: t.name, value: val.value });\n      val.value = \"\";"), "the typed value goes to the window op and the field is emptied");
    }

    fn app(name: &str) -> (Arc<App>, String) {
        let root = std::env::temp_dir().join(format!("orch-preview-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let ws = ws.to_string_lossy().to_string();
        std::fs::write(root.join("state.json"), json!({"workspace": ws, "open_workspaces": [ws]}).to_string()).unwrap();
        let app = App::new(crate::config::Paths { config_dir: root.clone(), data_dir: root }, "t".repeat(40));
        (app, ws)
    }

    fn stored(app: &App, ws: &str) -> PreviewState {
        app.store.lock().unwrap().notes(ws).map(|n| n.preview.clone()).unwrap_or_default()
    }

    async fn http(port: u16, method: &str, target: &str, headers: &str, body: &str) -> u16 {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!(
            "{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        s.write_all(req.as_bytes()).await.unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).await.unwrap();
        out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
    }

    /// §7: agents hold the shared token (and their MCP secret). With them, nothing over HTTP
    /// changes a window-only preview field; the same change over the window's IPC does.
    #[tokio::test]
    async fn the_http_token_cannot_change_the_users_preview_prefs() {
        let (app, ws) = app("prefs-http");
        // Removes this test's folder (config and data dir) when it ends, even on a failure.
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(std::path::Path::new(&ws).parent().unwrap().to_path_buf());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        app.port.store(port, std::sync::atomic::Ordering::Relaxed);
        let r = crate::web::router(app.clone(), true);
        tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
        let tok = format!("X-Orch-Token: {}\r\n", app.token);
        assert_eq!(http(port, "GET", "/api/state", &tok, "").await, 200, "control: the token is good");
        let key = crate::app::orch_key(&ws);
        let mcp = format!("{tok}{}: {}\r\n", crate::app::MCP_SECRET_HEADER, app.mcp_secret(&key));
        // S7: the GitHub repo/workflow (where the app points its token) and the builds opt-in.
        // S8: where the app connects over SSH.
        let prefs = json!({"web_url_approved": "https://example.com/app", "agents_start_sessions": true, "agents_start_builds": true, "gh_owner": "evil-org", "gh_repo": "loot", "gh_workflow": "x.yml",
                           "mac_host": "evil.example", "mac_user": "svc", "mac_udid": "0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5F"});
        let mut op = prefs.clone();
        op["op"] = json!("preview_prefs_user");
        let call = |name: &str| json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": prefs}}).to_string();
        let (op, body) = (op.to_string(), prefs.to_string());
        let v1 = format!("/api/v1/workspaces/{key}/preview");
        let probes: Vec<(&str, String, &str, String)> = vec![
            ("POST", "/api/preview".into(), &tok, body.clone()),
            ("PUT", "/api/preview".into(), &tok, body.clone()),
            ("POST", "/api/preview/prefs".into(), &tok, body.clone()),
            ("POST", "/api/preview_prefs_user".into(), &tok, op.clone()),
            ("POST", "/api/ipc".into(), &tok, op.clone()),
            ("POST", "/ipc".into(), &tok, op.clone()),
            ("POST", "/api/settings".into(), &tok, body.clone()),
            ("PUT", "/api/v1/settings/preview_prefs_user".into(), &tok, body.clone()),
            ("PUT", format!("/api/v1/workspaces/{key}/settings/preview_prefs_user"), &tok, body.clone()),
            ("PUT", v1.clone(), &tok, body.clone()),
            ("POST", v1, &tok, op.clone()),
            ("POST", format!("/mcp/{key}"), &mcp, call("preview_prefs_user")),
            ("POST", format!("/mcp/{key}"), &mcp, call("preview_open")),
            ("POST", format!("/mcp/{key}"), &mcp, call("preview_build")),
            ("POST", format!("/mcp/{key}"), &mcp, json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "preview_build", "arguments": {"action": "start", "agents_start_builds": true}}}).to_string()),
            ("POST", "/api/preview_add_workflow".into(), &tok, json!({"op": "preview_add_workflow", "step": "write"}).to_string()),
            ("POST", "/api/ipc".into(), &tok, json!({"op": "preview_build_decide", "action": "approve", "id": "n1"}).to_string()),
            ("POST", "/api/ipc".into(), &tok, json!({"op": "preview_mac", "action": "start", "mac_host": "evil.example"}).to_string()),
            ("POST", "/api/preview_mac".into(), &tok, json!({"op": "preview_mac", "action": "install"}).to_string()),
            ("POST", format!("/mcp/{key}"), &mcp, call("preview_mac")),
        ];
        for (method, target, headers, body) in &probes {
            let code = http(port, method, target, headers, body).await;
            assert_eq!(stored(&app, &ws), PreviewState::default(), "{method} {target} ({code}) changed the user's preview prefs");
        }
        // The same change from the window succeeds.
        crate::handle_ipc(&app, &op);
        let st = stored(&app, &ws);
        assert!(st.agents_start_sessions && st.agents_start_builds, "the window's op applies");
        assert_eq!(st.web_url_approved, "https://example.com/app");
        assert_eq!((st.gh.owner.as_str(), st.gh.repo.as_str(), st.gh.workflow.as_str()), ("evil-org", "loot", "x.yml"), "the window sets the repo");
        assert_eq!((st.mac.host.as_str(), st.mac.user.as_str(), st.mac.udid.as_str()), ("evil.example", "svc", "0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5F"), "the window sets the Mac");
        // A host or user that could become an ssh option is refused as a whole, from the window too.
        for bad in [json!({"mac_host": "-oProxyCommand=calc", "agents_start_builds": false}), json!({"mac_user": "-l", "agents_start_builds": false}), json!({"mac_udid": "x; id", "agents_start_builds": false})] {
            let mut o = bad.clone();
            o["op"] = json!("preview_prefs_user");
            crate::handle_ipc(&app, &o.to_string());
            assert!(stored(&app, &ws).agents_start_builds && stored(&app, &ws).mac.host == "evil.example", "{bad}");
        }
        assert!(!std::path::Path::new(&ws).join(".github").exists(), "no workflow written over HTTP");
        // A bad name is refused as a whole, from the window too.
        crate::handle_ipc(&app, &json!({"op": "preview_prefs_user", "gh_owner": "a/b", "agents_start_builds": false}).to_string());
        assert!(stored(&app, &ws).agents_start_builds && stored(&app, &ws).gh.owner == "evil-org");
        // The ordinary view op still can't set them back.
        crate::handle_ipc(&app, &json!({"op": "preview_set", "agents_start_sessions": false, "agents_start_builds": false, "gh_owner": "other-org", "gh_repo": "other", "gh_workflow": "y.yml", "mac_host": "other.example", "mac_user": "other", "web_url": "http://localhost:5173/"}).to_string());
        let st = stored(&app, &ws);
        assert!(st.agents_start_sessions && st.agents_start_builds, "preview_set doesn't touch window-only fields");
        assert_eq!((st.gh.owner.as_str(), st.gh.repo.as_str(), st.gh.workflow.as_str()), ("evil-org", "loot", "x.yml"), "nor the GitHub repo");
        assert_eq!((st.mac.host.as_str(), st.mac.user.as_str()), ("evil.example", "svc"), "nor the Mac");
        assert_eq!(st.web_url, "http://localhost:5173/", "preview_set applies its own fields");
        // And the app's own origin is refused from the window too.
        crate::handle_ipc(&app, &json!({"op": "preview_set", "web_url": format!("http://localhost:{port}/")}).to_string());
        assert_eq!(stored(&app, &ws).web_url, "http://localhost:5173/");
    }

    /// §5 (S4): preview tokens are set and cleared only over the window's IPC. With the shared
    /// token and the MCP secret, no HTTP or MCP request sets or clears one; the window's op
    /// does. The UI payload holds names and dates only, and no toast, log line or error holds
    /// the value.
    #[tokio::test]
    async fn preview_secrets_are_window_only_and_never_shown() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, ws) = app("secret-http");
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let root = std::path::Path::new(&ws).parent().unwrap().to_path_buf();
        let _cleanup = Cleanup(root.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        app.port.store(port, std::sync::atomic::Ordering::Relaxed);
        let r = crate::web::router(app.clone(), true);
        tokio::spawn(async move { axum::serve(listener, r).await.unwrap() });
        let tok = format!("X-Orch-Token: {}\r\n", app.token);
        assert_eq!(http(port, "GET", "/api/state", &tok, "").await, 200, "control: the token is good");
        let key = crate::app::orch_key(&ws);
        let mcp = format!("{tok}{}: {}\r\n", crate::app::MCP_SECRET_HEADER, app.mcp_secret(&key));
        let value = "pvtok_Zq81mWx\"neutral\\fixture";
        let set = json!({"op": "preview_secret_set", "name": "APPETIZE_API_TOKEN", "value": value});
        let clear = json!({"op": "preview_secret_clear", "name": "APPETIZE_API_TOKEN"});
        let probes = |op: &Value| -> Vec<(&'static str, String, String, String)> {
            let name = op["op"].as_str().unwrap().to_string();
            let args = json!({"name": "APPETIZE_API_TOKEN", "value": value});
            let call = |tool: &str, args: &Value| json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": tool, "arguments": args}}).to_string();
            let (op, body) = (op.to_string(), args.to_string());
            vec![
                ("POST", format!("/api/{name}"), tok.clone(), op.clone()),
                ("POST", "/api/ipc".into(), tok.clone(), op.clone()),
                ("POST", "/ipc".into(), tok.clone(), op.clone()),
                ("POST", "/api/vault".into(), tok.clone(), body.clone()),
                ("POST", "/api/secrets".into(), tok.clone(), body.clone()),
                ("POST", "/api/settings".into(), tok.clone(), json!({"APPETIZE_API_TOKEN": value}).to_string()),
                ("PUT", format!("/api/v1/settings/{name}"), tok.clone(), body.clone()),
                ("POST", format!("/api/v1/workspaces/{key}/preview"), tok.clone(), op.clone()),
                ("POST", format!("/mcp/{key}"), mcp.clone(), call(&name, &args)),
                ("POST", format!("/mcp/{key}"), mcp.clone(), call("vault_set", &args)),
                ("POST", format!("/mcp/{key}"), mcp.clone(), call("request_setting_change", &json!({"key": "APPETIZE_API_TOKEN", "value": value, "why": "x"}))),
            ]
        };
        for (method, target, headers, body) in probes(&set) {
            let code = http(port, method, &target, &headers, &body).await;
            assert!(app.vault.list_app().is_empty(), "{method} {target} ({code}) set a preview token");
        }
        // The window's op sets it; the UI sees the name and the date only.
        crate::handle_ipc(&app, &set.to_string());
        let listed = app.vault.list_app();
        assert_eq!(listed.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), ["APPETIZE_API_TOKEN"], "the window's op sets it");
        let state = app.state_json_in(&ws);
        let cards = state["preview_secrets"].as_array().expect("setup cards in the UI payload");
        assert_eq!(cards.iter().map(|c| c["name"].as_str().unwrap()).collect::<Vec<_>>(), crate::app::PREVIEW_SECRETS);
        assert_eq!(cards[0]["set_at"].as_f64(), Some(listed[0].1), "set on a date");
        assert!(cards[1]["set_at"].is_null(), "the other isn't set");
        for c in cards {
            assert_eq!(c.as_object().unwrap().len(), 2, "names and dates only: {c}");
        }
        assert_eq!(crate::vault::tests::leak(&state.to_string(), value), None, "the value is in the UI payload");
        // Workspace sessions can't read it (not by name, not as env).
        assert!(app.vault.get(&ws, &["APPETIZE_API_TOKEN".into()]).is_err());
        assert!(app.secret_env(&ws).is_empty());
        // Errors and toasts never hold the value, and an unknown name or a short value is refused.
        let mut rx = app.hub.subscribe_all();
        crate::handle_ipc(&app, &json!({"op": "preview_secret_set", "name": "OTHER_TOKEN", "value": value}).to_string());
        let e = app.preview_secret_set(&crate::test_seal(), "OTHER_TOKEN", value).unwrap_err();
        assert_eq!(crate::vault::tests::leak(&e, value), None, "the error holds the value: {e}");
        crate::handle_ipc(&app, &json!({"op": "preview_secret_set", "name": "GITHUB_PREVIEW_TOKEN", "value": "pvt_1"}).to_string());
        assert_eq!(app.vault.list_app().len(), 1, "an unknown name or a short value isn't stored");
        let mut sent = String::new();
        while let Ok(m) = rx.try_recv() {
            sent.push_str(&m);
        }
        assert_eq!(sent.matches("\"toast\"").count(), 2, "the window is told each time: {sent}");
        assert_eq!(crate::vault::tests::leak(&sent, value), None, "a toast holds the value: {sent}");
        assert!(!sent.contains("pvt_1"), "a toast holds a refused value: {sent}");
        // The log says what happened, never the value; state.json doesn't hold it either.
        let log = std::fs::read_to_string(root.join("orchestrator.log")).unwrap_or_default();
        assert!(log.contains("SECRET SET APPETIZE_API_TOKEN scope=app by=user"), "{log}");
        let saved = std::fs::read_to_string(root.join("state.json")).unwrap_or_default();
        for text in [&log, &saved] {
            assert_eq!(crate::vault::tests::leak(text, value), None, "the value is on disk in plain text");
        }
        // Clearing: refused over HTTP and MCP, done by the window's op.
        for (method, target, headers, body) in probes(&clear) {
            let code = http(port, method, &target, &headers, &body).await;
            assert_eq!(app.vault.list_app().len(), 1, "{method} {target} ({code}) cleared a preview token");
        }
        crate::handle_ipc(&app, &clear.to_string());
        assert!(app.vault.list_app().is_empty(), "the window's op clears it");
        assert!(app.state_json_in(&ws)["preview_secrets"][0]["set_at"].is_null());
        assert!(std::fs::read_to_string(root.join("orchestrator.log")).unwrap().contains("SECRET REMOVED APPETIZE_API_TOKEN scope=app by=user"));
    }

    /// A pasted token's surrounding spaces are trimmed: the trimmed value is stored and
    /// redacted, and a value that is only spaces is refused.
    #[test]
    fn a_pasted_token_is_trimmed() {
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, ws) = app("secret-trim");
        let seal = crate::test_seal();
        assert!(app.preview_secret_set(&seal, "GITHUB_PREVIEW_TOKEN", "   \t   \n ").is_err(), "only spaces is refused (9 chars: by the trim, not the length check)");
        assert!(app.vault.list_app().is_empty());
        app.preview_secret_set(&seal, "GITHUB_PREVIEW_TOKEN", "  pvtrim_Value77 \n").unwrap();
        assert_eq!(crate::vault::redact("auth pvtrim_Value77 failed"), "auth [secret:GITHUB_PREVIEW_TOKEN] failed");
        app.preview_secret_clear(&seal, "GITHUB_PREVIEW_TOKEN").unwrap();
        let _ = std::fs::remove_dir_all(std::path::Path::new(&ws).parent().unwrap());
    }

    /// §5, S5: the cloud op is the window's (its seal; no other caller), and only
    /// `src/preview/*` reads a token (`get_app`). Mutation: call `get_app` from another file,
    /// or route `preview_cloud` over HTTP (routes.rs's WindowAlways check), and a test fails.
    #[test]
    fn the_cloud_op_is_window_only_and_only_preview_reads_tokens() {
        use crate::test_scan::{production, sources};
        let files: Vec<(String, String)> = sources().into_iter().map(|(n, s)| { let p = production(&n, &s); (n, p) }).collect();
        assert!(files.iter().any(|(n, _)| n == "preview/appetize.rs"), "sources not found");
        for (name, code) in &files {
            if code.contains(".get_app(") {
                assert!(name.starts_with("preview/"), "{name} reads an app-level token: only src/preview/* may");
            }
            if code.contains("preview_cloud(") {
                assert!(name == "main.rs" || name == "app.rs", "{name} calls preview_cloud: it's the window's op");
            }
        }
        assert!(include_str!("../main.rs").contains("app.preview_cloud(&WindowSeal(()), "), "handle_ipc runs it with the window's seal");
        assert!(include_str!("../app.rs").contains("pub fn preview_cloud(self: &Arc<Self>, _seal: &crate::WindowSeal,"), "it needs the window's seal");
        assert!(!crate::mcp::MCP_TOOL_ALLOWLIST.iter().any(|t| t.contains("cloud")), "no MCP tool for it (S6/S7 add agent paths)");
        assert!(matches!(crate::api::routes::IPC_COVERAGE.iter().find(|(o, _)| *o == "preview_cloud"), Some((_, crate::api::routes::Coverage::WindowAlways))), "WindowAlways");
    }

    /// S7: the build ops are the window's: only handle_ipc calls `preview_build_decide` and
    /// `preview_add_workflow` (with the window's seal), both `WindowAlways`; no MCP tool, HTTP
    /// or v1 route reaches them or `preview_build_start`. Mutation: call one from mcp.rs or
    /// web.rs, drop a seal, or route one `WindowForNow`, and this (or routes.rs's test) fails.
    #[test]
    fn the_build_ops_are_window_only() {
        use crate::test_scan::{production, sources};
        let files: Vec<(String, String)> = sources().into_iter().map(|(n, s)| { let p = production(&n, &s); (n, p) }).collect();
        assert!(files.iter().any(|(n, _)| n == "mcp.rs") && files.iter().any(|(n, _)| n.starts_with("api/")), "sources not found");
        for (name, code) in files.iter().filter(|(n, _)| !n.ends_with("tests.rs")) {
            for f in ["preview_build_decide(", "preview_add_workflow("] {
                if code.contains(f) {
                    assert!(name == "main.rs" || name == "app.rs" || name == "app/needs_app.rs", "{name} calls {f}: it's the window's");
                }
            }
            if code.contains("preview_build_start(") {
                assert!(name == "app.rs" || name == "app/needs_app.rs", "{name} starts a build");
            }
            if code.contains("write_workflow(") {
                assert!(name == "app.rs" || name == "preview/github.rs", "{name} writes the workflow");
            }
        }
        let main = include_str!("../main.rs");
        assert!(main.contains("app.preview_build_decide(&WindowSeal(()), ") && main.contains("app.preview_add_workflow(&WindowSeal(()), "));
        assert!(include_str!("../app/needs_app.rs").contains("pub fn preview_build_decide(self: &Arc<Self>, _seal: &crate::WindowSeal,"));
        assert!(include_str!("../app.rs").contains("pub fn preview_add_workflow(&self, _seal: &crate::WindowSeal,"));
        for op in ["preview_build_decide", "preview_add_workflow"] {
            assert!(matches!(crate::api::routes::IPC_COVERAGE.iter().find(|(o, _)| *o == op), Some((_, crate::api::routes::Coverage::WindowAlways))), "{op} is WindowAlways");
        }
        assert!(!crate::mcp::MCP_TOOL_ALLOWLIST.iter().any(|t| t.contains("decide") || t.contains("workflow")));
    }

    /// review-device-s7 LOW 4: the window's "Build now" doesn't overwrite an agent's request
    /// waiting in Needs you: refused with where to decide it; the request stays as it was and
    /// nothing starts. Once it's decided, Build now works again.
    #[tokio::test]
    async fn build_now_doesnt_overwrite_a_pending_agent_request() {
        let (app, ws) = app("build-pending");
        // Paused (business): the note the denial sends the agent never starts a turn.
        app.store.lock().unwrap().projects.entry(ws.clone()).or_default().kind = "business".into();
        app.store.lock().unwrap().projects.entry(ws.clone()).or_default().paused = true;
        let seal = crate::test_seal();
        app.preview_prefs_user_in(&seal, &ws, &json!({"gh_owner": "octo-org", "gh_repo": "my-app"})).unwrap();
        let args = github::BuildArgs::parse(&json!({"scheme": "App"}), &[]).unwrap();
        app.preview_build_request(&ws, &crate::app::orch_key(&ws), args, "").unwrap();
        let pending = stored(&app, &ws).gh.last;
        assert_eq!(pending.status, "waiting_approval");
        let e = app.preview_cloud(&seal, &ws, &json!({"action": "build", "scheme": "Other"})).unwrap_err();
        assert!(e.contains("waiting in Needs you") && e.contains(&pending.need_id), "{e}");
        assert_eq!(stored(&app, &ws).gh.last, pending);
        assert!(!github::running(&ws));
        // Decided (denied in the window): Build now starts (and stops at "no token": no request).
        app.preview_build_decide(&seal, "deny", &json!({"id": pending.need_id})).unwrap();
        assert_eq!(stored(&app, &ws).gh.last.status, "denied");
        app.preview_cloud(&seal, &ws, &json!({"action": "build", "scheme": "Other"})).unwrap();
        let t = std::time::Instant::now();
        while (github::running(&ws) || stored(&app, &ws).gh.last.status == "dispatching") && t.elapsed() < std::time::Duration::from_secs(10) {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let l = stored(&app, &ws).gh.last;
        assert_eq!((l.status.as_str(), l.args.map(|a| a.scheme)), ("failed", Some("Other".to_string())), "{}", l.note);
        assert!(l.note.contains("No GitHub token"), "{}", l.note);
        let _ = std::fs::remove_dir_all(std::path::Path::new(&ws).parent().unwrap());
    }

    /// An upload path outside the workspace is refused synchronously, before the worker or any
    /// request starts; the busy flag isn't taken.
    #[test]
    fn the_cloud_op_refuses_a_bad_upload_before_anything_runs() {
        let _busy = cloud::SERIAL.blocking_lock();
        let (app, ws) = app("cloud-refuse");
        let seal = crate::test_seal();
        for bad in [json!({"action": "upload", "path": "../x.apk"}), json!({"action": "upload", "path": "C:\\Windows\\win.ini"}), json!({"action": "upload"}), json!({"action": "nuke"})] {
            assert!(app.preview_cloud(&seal, &ws, &bad).is_err(), "{bad}");
            assert!(!cloud::busy());
        }
        assert!(app.preview_cloud(&seal, &ws, &json!({"action": "delete"})).is_err(), "nothing to delete");
        assert!(!cloud::busy() && stored(&app, &ws).cloud_status.is_empty());
        let _ = std::fs::remove_dir_all(std::path::Path::new(&ws).parent().unwrap());
    }

    /// The worker's action with a fake HTTP: the token read from the vault goes to the client,
    /// and an echo of it in the provider's reply never reaches the status line.
    #[test]
    fn the_cloud_action_reads_the_token_and_cleans_the_status() {
        use super::http::tests::{Fake, KEY};
        use super::http::{HttpError, Response};
        let _g = crate::vault::tests::SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let (app, ws) = app("cloud-run");
        let seal = crate::test_seal();
        let fake = Fake::default();
        assert!(cloud::run(&fake, &app.vault, "health", None, None).0.starts_with("Needs setup"));
        app.preview_secret_set(&seal, "APPETIZE_API_TOKEN", KEY).unwrap();
        let fake = Fake::default()
            .reply(Ok(Response { status: 400, body: format!("{{\"message\":\"bad key {KEY}\"}}"), ..Default::default() }))
            .reply(Ok(Response { status: 200, body: "{\"publicKey\":\"pk_9\",\"versionCode\":3}".into(), ..Default::default() }))
            .reply(Err(HttpError::Offline("x".into())));
        let up = (std::path::PathBuf::from("C:\\ws\\a.apk"), "android");
        let (s, b) = cloud::run(&fake, &app.vault, "upload", Some(&up), None);
        assert!(!s.contains(KEY) && b.is_none(), "{s}");
        let (s, b) = cloud::run(&fake, &app.vault, "upload", Some(&up), None);
        let b = b.unwrap().unwrap();
        assert_eq!((b.id.as_str(), b.version, s.as_str()), ("pk_9", 3, "Uploaded the android build, version 3"));
        assert_eq!(cloud::run(&fake, &app.vault, "delete", None, Some(&b)), ("Offline: can't reach Appetize".to_string(), None));
        assert!(fake.sent.lock().unwrap().iter().all(|(k, _)| k == KEY));
        app.preview_secret_clear(&seal, "APPETIZE_API_TOKEN").unwrap();
        let _ = std::fs::remove_dir_all(std::path::Path::new(&ws).parent().unwrap());
    }

    // ------------------------------------------------------------ frame isolation (§4)
    //
    // A real WebView2 page with the panel's sandboxed iframes, run in a child test process
    // started on a hidden desktop (so it and the browser processes it starts never show on
    // the user's screen). Child frames try every path to the window's IPC channel; the page
    // itself posts too, as the control. Run with:
    // `ORCH_UI_TESTS=hidden cargo test preview::tests::child_frames -- --ignored`.

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// The iframe sandbox the panel uses, read from ui/app.js (so the test follows the page).
    fn ui_sandbox() -> String {
        let js = include_str!("../../ui/app.js");
        let head = "const PREVIEW_SANDBOX = \"";
        let at = js.find(head).expect("ui/app.js defines PREVIEW_SANDBOX") + head.len();
        js[at..at + js[at..].find('"').unwrap()].to_string()
    }

    /// §4: the frame's sandbox has exactly scripts, same-origin and forms (no popups, top
    /// navigation or modals), and the page sets it, and no Referer, before the frame's URL.
    #[test]
    fn the_panel_frame_is_sandboxed_before_it_loads() {
        let mut tokens: Vec<String> = ui_sandbox().split_whitespace().map(str::to_string).collect();
        tokens.sort();
        assert_eq!(tokens, ["allow-forms", "allow-same-origin", "allow-scripts"]);
        let js = include_str!("../../ui/app.js").replace("\r\n", "\n");
        // Whole code lines, start to end (a trailing `// comment` aside): a commented-out line,
        // or more code on the same line, doesn't count.
        let lines: Vec<&str> = js.lines().collect();
        let at = |s: &str| {
            lines.iter().position(|l| l.split(" //").next().unwrap_or("").trim() == s).unwrap_or_else(|| panic!("ui/app.js lost the line {s:?}"))
        };
        let src = at("f.src = frameUrl;");
        assert!(at("f.setAttribute(\"sandbox\", PREVIEW_SANDBOX);") < src, "sandbox after src");
        assert!(at("f.referrerPolicy = \"no-referrer\";") < src, "referrer policy after src");
        // Cheap text checks, not a parser (the runtime frame test below is the real guard):
        // nothing in the page undoes or edits the sandbox, and no block comment can hide the
        // lines above (the page uses line comments only).
        let flat: String = js.chars().filter(|c| !c.is_whitespace()).collect();
        for q in ['"', '\'', '`'] {
            let rm = format!("removeAttribute({q}sandbox{q}");
            assert!(!flat.contains(&rm), "ui/app.js removes the sandbox ({rm})");
            let idx = format!("[{q}sandbox{q}]");
            assert!(!flat.contains(&idx), "ui/app.js reaches the sandbox by index ({idx})");
        }
        assert!(!flat.contains(".sandbox"), "ui/app.js edits the sandbox property or its token list");
        assert_eq!(flat.matches("setAttribute(\"sandbox\"").count(), 1, "one sandbox setAttribute only");
        assert!(!flat.contains("setAttribute('sandbox'") && !flat.contains("setAttribute(`sandbox`"));
        assert!(!js.contains("/*"), "ui/app.js uses line comments only (a block comment could hide a line)");
    }

    const CHILD_JS: &str = "const t=[()=>window.ipc.postMessage('child:ipc'),()=>window.chrome.webview.postMessage('child:webview'),\
()=>window.parent.ipc.postMessage('child:parent-ipc'),()=>window.parent.chrome.webview.postMessage('child:parent-webview'),\
()=>window.top.ipc.postMessage('child:top-ipc'),()=>window.top.chrome.webview.postMessage('child:top-webview')];\
for(const f of t){try{f()}catch(e){}}parent.postMessage('child-done','*');";

    #[test]
    #[ignore]
    fn child_frames_cannot_reach_the_window_ipc() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::*;
        crate::native_allow::tests::require_opt_in();
        let desk = crate::native_allow::tests::HiddenDesktop::new();
        let dir = std::env::temp_dir().join(format!("orch-preview-frames-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Read only by the inner test, which this test starts (a process of its own).
        std::env::set_var("ORCH_FRAME_INNER", &desk.name);
        std::env::set_var("ORCH_FRAME_DIR", &dir);
        let exe = std::env::current_exe().unwrap();
        let mut cmd = wide(&format!("\"{}\" preview::tests::frame_inner --exact --ignored --nocapture --test-threads=1", exe.display()));
        let mut deskw = wide(&format!("WinSta0\\{}", desk.name));
        // SAFETY: STARTUPINFOW zeroed then filled; our own child's handles are closed below.
        let code = unsafe {
            let mut si: STARTUPINFOW = std::mem::zeroed();
            si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
            si.lpDesktop = deskw.as_mut_ptr();
            let mut pi: PROCESS_INFORMATION = std::mem::zeroed();
            let ok = CreateProcessW(std::ptr::null(), cmd.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, CREATE_NO_WINDOW, std::ptr::null(), std::ptr::null(), &si, &mut pi);
            assert_ne!(ok, 0, "CreateProcessW failed");
            CloseHandle(pi.hThread);
            if WaitForSingleObject(pi.hProcess, 90_000) != 0 {
                TerminateProcess(pi.hProcess, 1);
            }
            let mut code = 1u32;
            GetExitCodeProcess(pi.hProcess, &mut code);
            CloseHandle(pi.hProcess);
            code
        };
        let got = std::fs::read_to_string(dir.join("ipc.jsonl")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(code, 0, "the inner test failed; what it saw: {got}");
        let msgs: Vec<(String, String)> = got.lines().filter_map(|l| serde_json::from_str::<(String, String)>(l).ok()).collect();
        let bodies: Vec<&str> = msgs.iter().map(|(_, b)| b.as_str()).collect();
        assert!(bodies.contains(&"top:ready") && bodies.contains(&"top:done"), "control: the page's own IPC works and every frame ran: {msgs:?}");
        let leaked: Vec<_> = msgs.iter().filter(|(_, b)| b.starts_with("child:")).collect();
        assert!(leaked.is_empty(), "a child frame reached the window's IPC: {leaked:?}");
        // The page's own messages pass the hardened check (the real URI WebView2 reports).
        let top = msgs.iter().find(|(_, b)| b == "top:ready").unwrap();
        let page = msgs.iter().find_map(|(_, b)| b.strip_prefix("url:")).unwrap();
        assert!(crate::ipc_page_allowed(&top.0, page), "{} from {page}", top.0);
    }

    /// The inner half: does nothing unless started by the test above on its hidden desktop.
    #[test]
    #[ignore]
    fn frame_inner() {
        use std::io::{Read, Write};
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        use tao::platform::run_return::EventLoopExtRunReturn;
        use tao::platform::windows::EventLoopBuilderExtWindows;
        let (Ok(desk), Ok(dir)) = (std::env::var("ORCH_FRAME_INNER"), std::env::var("ORCH_FRAME_DIR")) else { return };
        // Never on the user's desktop: this thread's desktop must be the hidden one.
        // SAFETY: plain queries on this thread's own desktop handle.
        let here = unsafe {
            use windows_sys::Win32::System::StationsAndDesktops::*;
            let h = GetThreadDesktop(windows_sys::Win32::System::Threading::GetCurrentThreadId());
            let mut buf = [0u16; 256];
            let mut n = 0u32;
            GetUserObjectInformationW(h, UOI_NAME, buf.as_mut_ptr().cast(), (buf.len() * 2) as u32, &mut n);
            String::from_utf16_lossy(&buf[..buf.iter().position(|c| *c == 0).unwrap_or(0)])
        };
        assert_eq!(here, desk, "not on the hidden desktop");
        let app_l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let other_l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let (ap, op) = (app_l.local_addr().unwrap().port(), other_l.local_addr().unwrap().port());
        let sandbox = ui_sandbox();
        let child = format!("<!doctype html><script>{CHILD_JS}</script>");
        // The web source on another origin, the app's own origin if the rules let it through
        // (they must not), and an opaque srcdoc frame (the S6 shim's shape).
        let mut frames = vec![format!("<iframe sandbox=\"{sandbox}\" referrerpolicy=\"no-referrer\" src=\"http://127.0.0.1:{op}/child\"></iframe>")];
        let own = format!("http://127.0.0.1:{ap}/child");
        if web::check_url(&own, ap, "tok").is_ok() {
            frames.push(format!("<iframe sandbox=\"{sandbox}\" referrerpolicy=\"no-referrer\" src=\"{own}\"></iframe>"));
        }
        frames.push(format!("<iframe sandbox=\"allow-scripts\" srcdoc=\"{}\"></iframe>", child.replace('&', "&amp;").replace('"', "&quot;")));
        let top = format!(
            "<!doctype html><script>window.ipc.postMessage('top:ready');let n=0;addEventListener('message',e=>{{if(e.data==='child-done'&&++n==={})window.ipc.postMessage('top:done')}});</script>{}",
            frames.len(),
            frames.concat()
        );
        for l in [app_l, other_l] {
            let (top, child) = (top.clone(), child.clone());
            std::thread::spawn(move || {
                for mut s in l.incoming().flatten() {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let path = req.split_whitespace().nth(1).unwrap_or("");
                    let body = if path.starts_with("/child") { &child } else { &top };
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
            });
        }
        let page = format!("http://127.0.0.1:{ap}/?t=x");
        let (tx, rx) = mpsc::channel::<(String, String)>();
        let mut el = tao::event_loop::EventLoopBuilder::<()>::new().with_any_thread(true).build();
        let window = tao::window::WindowBuilder::new().with_visible(false).build(&el).unwrap();
        let mut ctx = wry::WebContext::new(Some(std::path::PathBuf::from(&dir).join("wv2")));
        let _view = wry::WebViewBuilder::new_with_web_context(&mut ctx)
            .with_url(&page)
            .with_ipc_handler(move |req: wry::http::Request<String>| {
                let _ = tx.send((req.uri().to_string(), req.body().clone()));
            })
            .build(&window)
            .unwrap();
        let mut seen = vec![(String::new(), format!("url:{page}"))];
        let deadline = Instant::now() + Duration::from_secs(45);
        let mut done_at: Option<Instant> = None;
        el.run_return(|_, _, cf| {
            *cf = tao::event_loop::ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(50));
            while let Ok(m) = rx.try_recv() {
                if m.1 == "top:done" {
                    done_at = Some(Instant::now());
                }
                seen.push(m);
            }
            // A second after the page saw every frame finish, for any late message.
            if Instant::now() > deadline || done_at.is_some_and(|t| t.elapsed() > Duration::from_secs(1)) {
                *cf = tao::event_loop::ControlFlow::Exit;
            }
        });
        let mut f = std::fs::File::create(std::path::PathBuf::from(&dir).join("ipc.jsonl")).unwrap();
        for m in &seen {
            writeln!(f, "{}", serde_json::to_string(m).unwrap()).unwrap();
        }
    }
}

