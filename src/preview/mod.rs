//! Device preview (docs/device-preview-design.md): the per-workspace state and its two write
//! ops. S1 builds the phone-frame (web) source only.
//!
//! - `preview_set` (ordinary view state: source, URL, device, orientation, zoom) is a window
//!   op like the other UI ops; agents get their own path in S2 (`preview_open`).
//! - `preview_prefs_user` (the user's own choices: which non-loopback URL may load, and the
//!   "agents may start sessions / builds" opt-ins) is `WindowAlways`: it takes a
//!   `WindowSeal`, has no HTTP route, no MCP tool and no phone intent (§7).

pub mod headless;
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
        Some(s @ ("" | "web")) => Some(s.to_string()),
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
    if let Some(v) = source { st.source = v; }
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
    if let Some(v) = approved { st.web_url_approved = v; }
    if let Some(v) = sessions { st.agents_start_sessions = v; }
    if let Some(v) = builds { st.agents_start_builds = v; }
    Ok(())
}

/// The MCP tool an agent opens the preview with (S2, §3). Which workspace comes from the
/// caller's key in mcp.rs, never from an argument.
pub const OPEN_TOOL: &str = "preview_open";

/// `preview_open`'s listing. Only the web source exists so far; the cloud arguments (`build`,
/// `deep_link`) come with their source.
pub fn open_tool() -> Value {
    let devices: Vec<&str> = web::PRESETS.iter().map(|p| p.id).collect();
    json!({
        "name": OPEN_TOOL,
        "description": "Show a web page in this workspace's Device preview panel (a phone-sized frame; Chromium/WebView2, not real iOS). The user's tab gets a badge; it isn't switched to or focused. A loopback URL (localhost, 127.0.0.1) shows at once; any other host waits for the user's \"Load\" click. The app's own address is refused. Returns what the panel shows now.",
        "inputSchema": {"type": "object", "properties": {
            "url": {"type": "string", "description": "http(s) URL to show; \"\" clears it"},
            "source": {"type": "string", "enum": ["web"], "description": "web: the phone frame (the only source so far)"},
            "device": {"type": "string", "enum": devices},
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
    let mut msg = json!({"source": "web"});
    for (k, v) in obj {
        match k.as_str() {
            "url" => msg["web_url"] = v.clone(),
            "source" | "device" | "orientation" => msg[k.as_str()] = v.clone(),
            _ => return Err(format!("unknown field {k}")),
        }
    }
    Ok(msg)
}

/// What `preview_open` tells the agent: the honest state of the panel (`view_json`).
pub fn open_result(view: &Value) -> String {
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
    })
}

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
            json!({"source": "cloud"}), json!({"custom_w": 10}), json!({"web_url": 5}), json!({"zoom": 100, "web_url": "file:///x"}),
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
            json!({"url": "file:///C:/x"}), json!({"url": "javascript:alert(1)"}), json!({"source": "cloud"}),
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
        let at = js.find("\nfunction previewTokens() {").expect("ui/app.js defines previewTokens");
        let body = &js[at..at + js[at..].find("\n}\n").expect("previewTokens ends")];
        assert!(js.contains("previewTokens());"), "the preview pane shows the cards");
        let pane = &js[js.find("\nfunction renderPreview() {").expect("renderPreview")..];
        let guard = pane.find("if ([...pane.querySelectorAll(\".preview-tokens input\")].some((i) => i.value)) return;").expect("a typed token isn't lost to a re-render");
        assert!(guard < pane.find("pane.dataset.sig = sig;").unwrap(), "the guard runs before the rebuild");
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
        let prefs = json!({"web_url_approved": "https://example.com/app", "agents_start_sessions": true, "agents_start_builds": true});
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
        // The ordinary view op still can't set them back.
        crate::handle_ipc(&app, &json!({"op": "preview_set", "agents_start_sessions": false, "web_url": "http://localhost:5173/"}).to_string());
        let st = stored(&app, &ws);
        assert!(st.agents_start_sessions, "preview_set doesn't touch window-only fields");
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
        let mut rx = app.hub.tx.subscribe();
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
        let src = at("f.src = v.frame;");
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

