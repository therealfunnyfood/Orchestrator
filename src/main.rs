//! Orchestrator: a desktop app where an orchestrator agent runs parallel
//! Claude Code threads, each viewable and chattable, at a permission level you choose.
//!
//!   orchestrator.exe                     native window (closing it keeps running in the tray)
//!   orchestrator.exe --serve [--port N]  server only; prints the URL (for a browser)
//!   orchestrator.exe --uninstall         remove it (what Windows' Installed apps runs)
//!   orchestrator.exe --policy-hook <s> <c> a shared session's PreToolUse hook (no window)

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod app;
mod brain;
mod brain_dedupe;
mod brain_tidy;
mod budget;
mod business;
mod capacity;
mod claude_projects;
mod config;
mod digest;
mod durable;
mod events;
mod exposure;
mod imagegen;
mod inbox;
mod lines;
mod local_ai;
mod local_eval;
mod local_gpu;
mod local_setup;
mod local_supervisor;
mod mcp;
mod mcp_tools;
#[cfg(test)]
mod mcp_tools_tests;
mod native_allow;
mod pipeline;
mod pipeline_decide;
mod pipeline_preview;
mod pipeline_templates;
mod preview;
mod native_qr;
mod plan_exec;
mod policy;
mod needs;
mod migrate;
mod notify;
mod phone;
mod queue;
// V1 removes this cfg(test): nothing outside tests uses a carrier until its dialer and the
// endpoint wiring land (P2 deviation, docs/plan-shared-workspaces-v2.md §0).
#[cfg(test)]
mod remote;
mod reviews;
#[cfg(test)]
mod reviews_tests;
mod roles;
mod runner;
mod schedule;
mod scrub;
mod setup;
mod share;
mod store;
mod tasks;
#[cfg(test)]
mod test_scan;
mod uninstall;
mod updates;
mod vault;
mod web;
mod workspaces;

use rand::Rng;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, OnceLock};

/// Requests from the server side (and the tray) to the window event loop.
enum UiEvent {
    /// Flash the taskbar when something finishes or needs an answer.
    Attention,
    /// Open (or focus) a conversation in its own window.
    PopOut { key: String, title: String },
    /// Open (or focus) a pane (Queue or Needs you) in its own window.
    PopPane(String),
    /// Bring the main window back (tray click, or a second launch of the app).
    Show,
    /// Close everything (e.g. so the installer can update the app).
    Quit,
    Tray(tray_icon::TrayIconEvent),
    Menu(tray_icon::menu::MenuEvent),
    /// Queue items waiting for approval (all workspaces): shown on the tray icon.
    Badge(usize),
    /// Ctrl+Alt+I: save the clipboard to the business inbox.
    Hotkey(global_hotkey::GlobalHotKeyEvent),
    /// A reply for the main window's pairing view only (`window.orchPairing(...)`), never on
    /// the hub: the pairing challenge goes only this way (design §1.3, B3).
    Pairing(serde_json::Value),
    /// The Mac preview's frame key, for the main window's page only (`window.orchPreviewMac`),
    /// never on the hub, a route or an MCP tool (device preview S8).
    PreviewMac(serde_json::Value),
}

/// Hand a pairing reply to the main window's page directly.
fn pairing_reply(v: serde_json::Value) {
    if let Some(p) = PROXY.get() {
        let _ = p.lock().unwrap().send_event(UiEvent::Pairing(v));
    }
}

/// Hand the Mac preview's stream (its frame key) to the main window's page directly.
fn preview_mac_reply(v: serde_json::Value) {
    if let Some(p) = PROXY.get() {
        let _ = p.lock().unwrap().send_event(UiEvent::PreviewMac(v));
    }
}

/// The reply to a pairing confirm. `keep`: the page keeps the pairing view (only after an
/// Allow dialog closed without the fingerprint, which Continue retries).
fn confirm_reply(r: Result<serde_json::Value, String>, keep: bool) -> serde_json::Value {
    match r {
        Ok(v) => serde_json::json!({"step": "done", "client": v}),
        Err(e) if keep => serde_json::json!({"step": "error", "error": e, "keep": true}),
        Err(e) => serde_json::json!({"step": "error", "error": e}),
    }
}

/// The reply to an Edit access save, to the same view as pairing's, marked with the client's
/// id (`edit`). `keep`: the Allow dialog closed without the fingerprint; the edit stays open.
fn grants_reply(id: &str, r: Result<serde_json::Value, String>, keep: bool) {
    let mut v = confirm_reply(r, keep);
    v["edit"] = serde_json::json!(id);
    pairing_reply(v);
}

static PROXY: OnceLock<Mutex<tao::event_loop::EventLoopProxy<UiEvent>>> = OnceLock::new();

pub fn set_badge(n: usize) {
    if let Some(p) = PROXY.get() {
        let _ = p.lock().unwrap().send_event(UiEvent::Badge(n));
    }
}

/// IPC ops that act as the user, spend, or can't be undone (see handle_ipc). mcp.rs tests
/// check web.rs never does these.
const USER_OPS: [&str; 29] = ["send", "edit", "answer", "thread_create", "permission", "settings_user",
    "mix", "configure", "orch_reset", "thread_delete", "queue_msg", "update_install", "resolve",
    "brief_note_user", "lessons_user", "import", "workspace_close", "local_test", "brain_pin", "brain_commit", "brain_open", "brain_list", "brain_note", "brain_tidy_apply", "brain_tidy_diff", "brief_view",
    "brain_tidy_undo", "memory_card", "lessons_compress"];

async fn user_op(seal: &WindowSeal, app: &Arc<app::App>, msg: &serde_json::Value) -> Result<serde_json::Value, String> {
    use serde_json::{json, Value};
    let s = |k: &str| msg.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    match s("op").as_str() {
        "send" => {
            let (target, text) = (s("thread"), s("text").trim().to_string());
            if text.is_empty() {
                return Err("empty message".into());
            }
            let attach: Vec<String> = msg.get("attachments").and_then(Value::as_array)
                .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()).unwrap_or_default();
            // Default: straight into a running turn. "queue": true waits for it to finish.
            let now = !msg.get("queue").and_then(Value::as_bool).unwrap_or(false);
            let delivery = if target.starts_with(app::ORCHESTRATOR) {
                app.submit_orchestrator(&target, &text, attach, now)
            } else {
                app.send_to_thread(&target, &text, "you", attach, now)?
            };
            Ok(json!({"delivery": delivery, "queued": delivery == "queued"}))
        }
        "edit" => {
            let ts = msg.get("ts").and_then(Value::as_f64).ok_or("ts is required")?;
            let text = s("text").trim().to_string();
            if text.is_empty() {
                return Err("empty message".into());
            }
            app.edit_message(&s("thread"), ts, &text)?;
            Ok(json!({}))
        }
        "answer" => {
            app.answer(&s("id"), msg.get("answers").cloned().unwrap_or(json!([])))?;
            Ok(json!({}))
        }
        "thread_create" => {
            let name = s("name").trim().to_string();
            let opt = |k: &str| msg.get(k).and_then(Value::as_str).filter(|v| !v.is_empty()).map(str::to_string);
            let row = app.create_thread(&app.workspace(), &name, opt("cwd").as_deref(), opt("backend").as_deref(), opt("model").as_deref(), opt("effort").as_deref())?;
            if let Some(task) = opt("task").map(|t| t.trim().to_string()).filter(|t| !t.is_empty()) {
                app.send_to_thread(&name, &task, "you", vec![], false)?;
            }
            Ok(serde_json::to_value(row).unwrap_or(Value::Null))
        }
        "permission" => {
            let level = s("level");
            let thread = s("thread");
            if msg.get("default").and_then(Value::as_bool) == Some(true) {
                app.update_settings(&json!({"permission_default": level}))?;
            }
            if !thread.is_empty() && !thread.starts_with(app::ORCHESTRATOR) {
                app.set_thread_permission(&thread, &level)?;
            } else {
                app.set_project_permission(&level)?;
            }
            Ok(json!({"permission": app.project_permission()}))
        }
        // Settings that are gates or secrets (app::USER_ONLY_SETTINGS); the rest go over HTTP.
        "settings_user" => {
            let mut patch = msg.get("patch").cloned().unwrap_or(json!({}));
            // The API key and the local server key go to the vault, the rest to settings.json.
            app.update_app_keys(seal, &mut patch)?;
            app.update_settings(&patch)?;
            Ok(app.settings_json())
        }
        // This project's plan/API mix (0 = all plan, 10 = all API). default: also new projects'.
        "mix" => {
            let v = msg.get("value").and_then(Value::as_u64).ok_or("value 0-10 is required")?.min(10);
            if msg.get("default").and_then(Value::as_bool) == Some(true) {
                app.update_settings(&json!({"api_mix": v}))?;
            }
            app.set_mix(v as u8);
            Ok(json!({"mix": app.mix()}))
        }
        // Model, effort and backend (plan / API) of a thread or the orchestrator.
        "configure" => {
            let key = s("key");
            let opt = |k: &str| msg.get(k).and_then(Value::as_str).map(str::to_string);
            let (b, m, e) = (opt("backend"), opt("model"), opt("effort"));
            if key.starts_with(app::ORCHESTRATOR) {
                app.configure_orchestrator(b.as_deref(), m.as_deref(), e.as_deref())?;
            } else {
                app.configure_thread(&key, b.as_deref(), m.as_deref(), e.as_deref())?;
            }
            Ok(json!({}))
        }
        "resolve" => {
            let resolved = msg.get("resolved").and_then(Value::as_bool).unwrap_or(true);
            app.set_resolved(&s("name"), resolved, &s("note"), "you")?;
            Ok(json!({}))
        }
        "orch_reset" => {
            app.reset_orchestrator();
            Ok(app.orch_json())
        }
        "thread_delete" => {
            app.delete_thread(&s("name"))?;
            Ok(json!({}))
        }
        // Queued messages: remove one, run one now, or clear them all.
        "queue_msg" => {
            let (key, id) = (s("thread"), s("id"));
            let ok = match s("action").as_str() {
                "remove" => app.remove_queued(&key, &id),
                "now" => app.send_now(&key, &id),
                "clear" => { app.clear_queue(&key); true }
                other => return Err(format!("unknown action {other}")),
            };
            Ok(json!({"ok": ok}))
        }
        // The Brief tab's view of the notes, read when the tab renders (not on every poll).
        "brief_view" => Ok(app.brief_view_json()),
        // The project brief, rules and tuning, and the lessons not in the Brain yet, as the
        // user edits them on the Brief page (agents have their own tools, save_project_notes,
        // save_tuning_notes and save_lessons).
        "brief_note_user" => {
            app.save_whole_user(&app.workspace(), &s("field"), &s("text"))?;
            Ok(json!({"ok": true}))
        }
        "lessons_user" => {
            let ws = app.workspace();
            let f = |k: &str| msg.get(k).and_then(Value::as_str);
            app.lessons_user(app::Lessons {
                general: f("lessons"), dev: f("dev_lessons"), business: f("business_lessons"),
                project: f("project_lessons").map(|l| (ws.as_str(), l)),
            })?;
            Ok(json!({"ok": true}))
        }
        // Import a Claude Code project (starts a setup turn) and close a workspace.
        "import" => {
            let (a, path) = (app.clone(), s("path"));
            let ws = tokio::task::spawn_blocking(move || a.import_project(&path)).await.map_err(|e| e.to_string())??;
            Ok(json!({"workspace": ws}))
        }
        // Settings, Local, "Test": a read-only health probe of the configured loopback server.
        "local_test" => {
            let url = app.settings().local_url;
            match local_ai::probe_server(&url).await {
                Ok(line) => Ok(json!({"ok": true, "detail": line})),
                Err(e) => Ok(json!({"ok": false, "detail": e})),
            }
        }
        // The Brain tab's three actions (pin, commit to git, open in Obsidian): the user's clicks only.
        // Reads too: notes can be orchestrator-only, and agents hold the HTTP token.
        "brain_list" => app.brain_list_json(seal, &s("scope")),
        "brain_note" => app.brain_note_json(seal, &s("scope"), &s("rel")),
        "brain_pin" => {
            app.brain_pin_user(seal, &s("scope"), &s("rel"), msg.get("pinned").and_then(Value::as_bool).unwrap_or(false))?;
            Ok(json!({"ok": true}))
        }
        "brain_commit" => {
            app.brain_set_commit(seal, msg.get("on").and_then(Value::as_bool).unwrap_or(false))?;
            Ok(json!({"ok": true}))
        }
        "brain_open" => {
            let rel = msg.get("rel").and_then(Value::as_str);
            app.brain_open_obsidian(seal, &s("scope"), rel)?;
            Ok(json!({"ok": true}))
        }
        // The tidy card's diff (redacted note text), read-only; never in the needs list.
        "brain_tidy_diff" => app.brain_tidy_diff_json(seal, &s("id")),
        // Apply the ticked items of a Brain tidy card (the user's click only; ticked = item hashes).
        "brain_tidy_apply" => {
            let ticked: Vec<String> = msg.get("ticked").and_then(Value::as_array).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            app.brain_tidy_apply(seal, &s("id"), &ticked)?;
            Ok(json!({"ok": true}))
        }
        // Undo an applied Compress lessons card (the user's click only).
        "brain_tidy_undo" => Ok(json!({"done": app.brain_tidy_undo(seal, &s("id"))?})),
        // Brain tab, "Compress lessons": one cheap thread proposes one card (the user's click only).
        "lessons_compress" => app.lessons_compress(seal, &s("scope"), &s("ws")),
        // The Claude Code memory card's answer: import, keep or later (the user's click only).
        "memory_card" => Ok(json!({"done": app.memory_card(seal, &s("id"), &s("choice"))?})),
        "workspace_close" => Ok(json!({"workspace": app.close_workspace(&s("path"))?})),
        // Download the newer release, verify it, start its installer and quit so it can update.
        "update_install" => {
            let update = app.update.lock().unwrap().clone().ok_or("no update available")?;
            tokio::task::spawn_blocking(move || updates::download_and_launch(&update)).await.map_err(|e| e.to_string())??;
            // Threads waiting out a usage limit continue after the update's restart.
            app.save_resumes_for_update();
            // Give the reply time to reach the page, then quit (stopping threads cleanly).
            tokio::spawn(async {
                tokio::time::sleep(std::time::Duration::from_millis(800)).await;
                quit_app();
            });
            Ok(json!({}))
        }
        other => Err(format!("unknown op {other}")),
    }
}

/// The window's entry points: the IPC handler and the tray's kill switch. `WindowSeal` has a
/// private field, so only this module can build `api::By::Window` (Rust's privacy, not a
/// convention): nothing else in the crate can claim to be the window.
mod window_entry {
    use super::*;

    /// Proof that a call came from the window (built only in this module).
    #[derive(Clone, Debug)]
    pub struct WindowSeal(());

    /// For tests elsewhere in the crate: a window proof.
    #[cfg(test)]
    pub fn test_seal() -> WindowSeal {
        WindowSeal(())
    }

    /// The tray menu's every-workspace kill switch (the user's click).
    pub(super) fn tray_kill_switch(app: &Arc<app::App>, on: bool) {
        app.set_outbound_paused_all(&api::By::Window(WindowSeal(())), on);
    }

    /// The webview's IPC callback. It runs on the window's thread inside a WebView2 COM call,
    /// which a panic can't unwind through: Rust would abort the whole app (0xc0000409). So a
    /// panic in one op is caught here and shown as a toast instead.
    pub(super) fn ipc_entry(app: &Arc<app::App>, body: &str) {
        if let Err(e) = no_unwind(|| handle_ipc(app, body)) {
            eprintln!("ipc op panicked: {e}");
            app.hub.broadcast(serde_json::json!({"kind": "toast", "text": format!("that action failed (internal error: {e})")}));
        }
    }

    /// Run `f`, turning a panic into `Err(message)`.
    pub(super) fn no_unwind(f: impl FnOnce()) -> Result<(), String> {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).map_err(|p| {
            p.downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "panic".into())
        })
    }

    /// A window-only pipeline op on a blocking thread (outputs are hashed); its result goes
    /// back as the page's ipc_reply (or a toast when it sent no `req`).
    fn pipeline_ipc(app: Arc<app::App>, msg: serde_json::Value, f: fn(&Arc<app::App>, &serde_json::Value) -> Result<serde_json::Value, String>) {
        let req = msg.get("req").cloned().unwrap_or(serde_json::Value::Null);
        rt().spawn_blocking(move || {
            let r = f(&app, &msg);
            app.hub.broadcast(match r {
                Ok(v) => serde_json::json!({"kind": "ipc_reply", "req": req, "ok": true, "result": v}),
                Err(e) if req.is_null() => serde_json::json!({"kind": "toast", "text": e}),
                Err(e) => serde_json::json!({"kind": "ipc_reply", "req": req, "ok": false, "error": e}),
            });
        });
    }

    /// Messages the desktop window's page sends to the app over the webview's private IPC
    /// channel. Only the user's clicks get here: agents can reach the app's HTTP API (they can
    /// read its token), but not this channel. So approval decisions come only this way.
    pub(super) fn handle_ipc(app: &Arc<app::App>, body: &str) {
        // The window's thread has no tokio runtime of its own: enter the app's, so an op that
        // reaches `tokio::spawn` (starting a turn does) can't panic with "no reactor running".
        let _rt = rt().enter();
        let Ok(msg) = serde_json::from_str::<serde_json::Value>(body) else { return };
        let s = |k: &str| msg.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let app = app.clone();
        // The user's own words and gates (send, edit, answer, new thread with a task, permission
        // levels, the effort cap and the API key): never over HTTP, where an agent could act as
        // the user. The page awaits the reply ({"kind": "ipc_reply", "req": ...}).
        if USER_OPS.contains(&s("op").as_str()) {
            rt().spawn(async move {
                let r = user_op(&WindowSeal(()), &app, &msg).await;
                let req = msg.get("req").cloned().unwrap_or(serde_json::Value::Null);
                if req.is_null() {
                    if let Err(e) = r {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                } else {
                    app.hub.broadcast(match r {
                        Ok(v) => serde_json::json!({"kind": "ipc_reply", "req": req, "ok": true, "result": v}),
                        Err(e) => serde_json::json!({"kind": "ipc_reply", "req": req, "ok": false, "error": e}),
                    });
                }
            });
            return;
        }
        // Tests only (not an op): spawn on the calling thread, for the runtime guard above.
        #[cfg(test)]
        if s("op") == "test_spawn_inline" {
            tokio::spawn(async {});
            return;
        }
        match s("op").as_str() {
            // Shared workspaces: every share_* op goes to share::ops::dispatch, which refuses any
            // name not in share::ops::SHARE_OPS (fail closed). api::routes' main_ops() reads the
            // names from that table, since this one arm hides them from its source scan.
            op if op.starts_with("share_") => pipeline_ipc(app, msg, share::ops::dispatch),
            "queue_decide" => {
                let (id, action, reason) = (s("id"), s("action"), s("reason"));
                let payload = msg.get("payload").and_then(|v| v.as_str()).map(str::to_string);
                let force = msg.get("force").and_then(|v| v.as_bool()).unwrap_or(false);
                let seen = s("hash");
                rt().spawn(async move {
                    if let Err(e) = app.queue_decide(&id, &action, &reason, payload.as_deref(), force, &api::By::Window(WindowSeal(())), Some(&seen)) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "copy" => {
                let text = s("text");
                std::thread::spawn(move || {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(text);
                    }
                });
            }
            "phone_enroll_begin" => {
                let bundle = s("bundle");
                rt().spawn(async move {
                    if let Err(e) = app.phone_enroll_begin(&bundle) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "phone_enroll_confirm" => {
                let (device, fp) = (s("device"), s("fingerprint"));
                rt().spawn(async move {
                    match app.phone_enroll_confirm(&device, &fp) {
                        Ok(()) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": "phone enrolled"})),
                        Err(e) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e})),
                    }
                });
            }
            // v1 client pairing (design §1.3): window only, always. Replies go straight to
            // the pairing view, never on the hub.
            "client_enroll_begin" => {
                let (name, kind, replaces) = (s("name"), s("kind"), s("replaces"));
                // QR pairing (§1.3.1): the challenge goes only to the native QR window; the
                // view gets `{offer: "qr", expires}`.
                let qr = msg.get("qr").and_then(|v| v.as_bool()).unwrap_or(false);
                // Blocking: a QR start waits (up to 5 s) for its window and one start runs at a
                // time, so it holds a blocking thread, never a tokio worker.
                rt().spawn_blocking(move || {
                    let replaces = Some(replaces.as_str()).filter(|r| !r.is_empty());
                    pairing_reply(if qr {
                        match app.client_enroll_begin_qr(&name, &kind, replaces) {
                            Ok(expires) => serde_json::json!({"step": "qr", "offer": "qr", "expires": expires}),
                            Err(e) => serde_json::json!({"step": "error", "error": e}),
                        }
                    } else {
                        match app.client_enroll_begin(&name, &kind, replaces) {
                            Ok(line) => serde_json::json!({"step": "challenge", "line": line}),
                            Err(e) => serde_json::json!({"step": "error", "error": e}),
                        }
                    });
                });
            }
            "client_enroll_bundle" => {
                let bundle = s("bundle");
                rt().spawn(async move {
                    pairing_reply(match app.client_enroll_bundle(&bundle) {
                        Ok(v) => serde_json::json!({"step": "fingerprint", "pending": v}),
                        Err(e) => serde_json::json!({"step": "error", "error": e}),
                    });
                });
            }
            "client_enroll_confirm" => {
                let fp = s("fingerprint");
                let grants: std::collections::BTreeMap<String, Vec<String>> = msg.get("grants").cloned().and_then(|g| serde_json::from_value(g).ok()).unwrap_or_default();
                // client_enroll_ask decides whether Allow needs the native dialog (decide,
                // settings, spend, or any QR pairing); any error, such as an expired pairing,
                // resets the view.
                match app.client_enroll_ask(&fp, &grants) {
                    Ok(Some(ask)) => {
                        // The native Allow dialog, on its own thread with its own message
                        // loop; only the phone's fingerprint, typed with hardware keys, enrols
                        // (§1.3). Only a dialog closed without the fingerprint keeps the view
                        // (Continue retries it).
                        std::thread::spawn(move || {
                            let (r, keep) = match native_allow::ask(&ask, |_| {}) {
                                Some(allow) => (app.client_enroll_confirm(&fp, &grants, Some(allow)), false),
                                None => (Err("The fingerprint from your phone wasn't typed in the Allow dialog, so nothing was paired. Press Continue to try again.".into()), true),
                            };
                            pairing_reply(confirm_reply(r, keep));
                        });
                    }
                    Ok(None) => {
                        rt().spawn(async move { pairing_reply(confirm_reply(app.client_enroll_confirm(&fp, &grants, None), false)) });
                    }
                    Err(e) => pairing_reply(confirm_reply(Err(e), false)),
                }
            }
            "client_enroll_cancel" => {
                rt().spawn(async move { app.client_enroll_cancel() });
            }
            "client_revoke" => {
                let id = s("id");
                rt().spawn(async move {
                    if let Err(e) = app.client_revoke(&id, &api::By::Window(WindowSeal(()))) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "client_set_chat_intent_only" => {
                let id = s("id");
                // Anything but an explicit `false` keeps it on (fail closed).
                let on = msg.get("on").and_then(|v| v.as_bool()) != Some(false);
                rt().spawn(async move {
                    if let Err(e) = app.client_set_chat_intent_only(&WindowSeal(()), &id, on) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // Edit access (design §1.3): window only, always. Adding decide, settings or spend
            // takes the same native Allow dialog as pairing; replies go to the clients view.
            "client_set_grants" => {
                let id = s("id");
                let grants: std::collections::BTreeMap<String, Vec<String>> = msg.get("grants").cloned().and_then(|g| serde_json::from_value(g).ok()).unwrap_or_default();
                match app.client_grants_ask(&WindowSeal(()), &id, &grants) {
                    Ok(Some(ask)) => {
                        // Only the phone's fingerprint, typed with hardware keys in the native
                        // dialog, adds these powers (as at pairing).
                        std::thread::spawn(move || match native_allow::ask(&ask, |_| {}) {
                            Some(allow) => grants_reply(&id, app.client_set_grants(&WindowSeal(()), &id, &grants, Some(allow)), false),
                            None => grants_reply(&id, Err("The fingerprint from your phone wasn't typed in the Allow dialog, so nothing changed. Press Save to try again.".into()), true),
                        });
                    }
                    Ok(None) => {
                        rt().spawn(async move { grants_reply(&id, app.client_set_grants(&WindowSeal(()), &id, &grants, None), false) });
                    }
                    Err(e) => grants_reply(&id, Err(e), false),
                }
            }
            "client_clear_suspect" => {
                let id = s("id");
                rt().spawn(async move {
                    app.client_clear_suspect(&id);
                    app.touch();
                });
            }
            "phone_enroll_cancel" => {
                rt().spawn(async move { app.phone_enroll_cancel() });
            }
            "phone_revoke" => {
                let device = s("device");
                rt().spawn(async move {
                    if let Err(e) = app.phone_revoke(&device) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // 0.7.3: {kind: "settings"|"spend", scope: "ws"|"app", on}.
            "set_phone_settings" => {
                let on = msg.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
                let (kind, scope, ws) = (s("kind"), s("scope"), s("ws"));
                rt().spawn(async move {
                    if let Err(e) = app.set_phone_switch_window(&api::By::Window(WindowSeal(())), &kind, &scope, &ws, on) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // `ws`: a v1 workspace id (All permissions), or none for the window's workspace.
            "set_phone_decide" => {
                let on = msg.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
                let ws = s("ws");
                rt().spawn(async move {
                    if let Err(e) = app.window_ws(&ws).and_then(|w| app.set_phone_decide(&api::By::Window(WindowSeal(())), &w, on)) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "line" => {
                let op = s("action");
                let v = msg.get("line").cloned().unwrap_or(serde_json::Value::Null);
                rt().spawn(async move {
                    if let Err(e) = app.line_user(&op, &v) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "set_phone_feed" => {
                let on = msg.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
                rt().spawn(async move {
                    if let Err(e) = app.set_phone_feed(&api::By::Window(WindowSeal(())), &app.workspace(), on) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "queue_done" => {
                let id = s("id");
                rt().spawn(async move {
                    if let Err(e) = app.queue_user_done(&id, &api::By::Window(WindowSeal(()))) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "set_notify" => {
                let events: Vec<String> = msg.get("events").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                let phone = s("phone");
                rt().spawn(async move {
                    match app.set_notify(events, &phone) {
                        Ok(()) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": "notification settings saved"})),
                        Err(e) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e})),
                    }
                });
            }
            "notify_test" => {
                rt().spawn(async move {
                    let ws = app.workspace();
                    // The test always goes out at once (even in busy mode or with digests on).
                    app.notify_at(&ws, "test", crate::digest::Level::Critical, "Test notification", "If you see this, notifications work.");
                });
            }
            "busy_set" => {
                let on = msg.get("on").and_then(|v| v.as_bool()).unwrap_or(false);
                let minutes = msg.get("minutes").and_then(|v| v.as_f64()).unwrap_or(0.0).clamp(0.0, 24.0 * 60.0);
                rt().spawn(async move {
                    let text = app.set_busy(on, minutes, "user");
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": text}));
                });
            }
            "set_digests" => {
                let times: Vec<String> = msg.get("times").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
                rt().spawn(async move {
                    match app.set_digests(times) {
                        Ok(()) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": "digest times saved"})),
                        Err(e) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e})),
                    }
                });
            }
            "digest_now" => {
                rt().spawn(async move {
                    let n = app.digest_now();
                    let text = if n == 0 { "nothing was held".to_string() } else { format!("sent a digest of {n}") };
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": text}));
                });
            }
            "inbox_clipboard" => {
                rt().spawn(async move {
                    if let Err(e) = app.inbox_from_clipboard() {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "set_lesson_scope" => {
                if let Err(e) = app.set_lesson_scope(&s("scope")) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                }
            }
            // Device preview (S1): the panel's view state, and the user's own choices (which
            // non-loopback URL may load, the agent opt-ins), which take the window's seal.
            "preview_set" => {
                if let Err(e) = app.preview_set_in(&app.workspace(), &msg) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                }
            }
            "preview_prefs_user" => {
                if let Err(e) = app.preview_prefs_user_in(&WindowSeal(()), &app.workspace(), &msg) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                }
            }
            // Device preview tokens (S4, design §5): app-level vault secrets, window only. The
            // toast never carries the value (and the hub redacts it anyway).
            "preview_secret_set" => {
                let name = s("name");
                let text = match app.preview_secret_set(&WindowSeal(()), &name, &s("value")) {
                    Ok(()) => format!("{name} saved"),
                    Err(e) => e,
                };
                app.hub.broadcast(serde_json::json!({"kind": "toast", "text": text}));
            }
            // Device preview, cloud (S5): health, upload, delete with the app-level token. Window
            // only (`WindowAlways`): it spends the user's Appetize account.
            "preview_cloud" => {
                if let Err(e) = app.preview_cloud(&WindowSeal(()), &app.workspace(), &msg) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": crate::vault::redact(&e)}));
                }
            }
            // Device preview, build (S7): "Add workflow" shows the diff, then writes the file
            // only as shown; Approve / Deny on an agent's build request. Window only.
            "preview_add_workflow" => {
                let text = match app.preview_add_workflow(&WindowSeal(()), &app.workspace(), &msg) {
                    Ok(t) => t,
                    Err(e) => e,
                };
                if !text.is_empty() {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": crate::vault::redact(&text)}));
                }
            }
            "preview_build_decide" => {
                if let Err(e) = app.preview_build_decide(&WindowSeal(()), &s("action"), &msg) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": crate::vault::redact(&e)}));
                }
            }
            // Device preview, own Mac (S8): check, install, start/stop the stream. Window only
            // (`WindowAlways`): it runs ssh/scp to the user's Mac. A start's frame key goes
            // only to the main window's page.
            "preview_mac" => {
                let ws = app.workspace();
                match app.preview_mac(&WindowSeal(()), &ws, &msg) {
                    Ok(Some(key)) => preview_mac_reply(serde_json::json!({"key": key, "ws": crate::app::orch_key(&ws), "path": ws})),
                    Ok(None) if s("action") == "stop" => preview_mac_reply(serde_json::json!({"key": null, "path": ws})),
                    Ok(None) => {}
                    Err(e) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e})),
                }
            }
            "preview_secret_clear" => {
                if let Err(e) = app.preview_secret_clear(&WindowSeal(()), &s("name")) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                }
            }
            "set_workspace_kind" => {
                let kind = s("kind");
                rt().spawn(async move {
                    if let Err(e) = app.set_workspace_kind(&kind) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "vault_set" => {
                let (name, value, scope) = (s("name"), s("value"), s("scope"));
                rt().spawn(async move {
                    match app.vault_set(&name, &value, &scope) {
                        Ok(()) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": format!("secret {name} saved")})),
                        Err(e) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e})),
                    }
                });
            }
            "vault_remove" => {
                let name = s("name");
                rt().spawn(async move { app.vault_remove(&name) });
            }
            "schedule" => {
                let enabled = msg.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                let (op, id, time, days, message, thread) = (s("action"), s("id"), s("time"), s("days"), s("message"), s("thread"));
                rt().spawn(async move {
                    if let Err(e) = app.schedule_user(&op, &id, &time, &days, &message, &thread, enabled) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "set_capacity" => {
                let pct = |k: &str, d: f64| msg.get(k).and_then(|v| v.as_f64()).map_or(d, |v| v / 100.0);
                let gates = crate::capacity::Gates { five_hour: pct("five_hour", 0.70), week: pct("week", 0.60), week_stop: pct("week_stop", 0.80), share: pct("share", 0.50) };
                let fallback = msg.get("fallback").and_then(|v| v.as_bool()).unwrap_or(false);
                let cap = msg.get("cap").and_then(|v| v.as_f64()).unwrap_or(0.0);
                rt().spawn(async move {
                    match app.set_capacity_settings(gates, fallback, cap) {
                        Ok(()) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": "usage gates saved"})),
                        Err(e) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e})),
                    }
                });
            }
            "set_budget" => {
                let n = |k: &str| msg.get(k).and_then(|v| v.as_f64()).unwrap_or(0.0);
                let (day, week) = (n("day"), n("week"));
                rt().spawn(async move {
                    if let Err(e) = app.set_budget(day, week) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "set_outbound_paused" => {
                let paused = msg.get("paused").and_then(|v| v.as_bool()).unwrap_or(true);
                rt().spawn(async move {
                    if let Err(e) = app.set_outbound_paused(&api::By::Window(WindowSeal(())), &app.workspace(), paused) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            "set_workspace_paused" => {
                let paused = msg.get("paused").and_then(|v| v.as_bool()).unwrap_or(true);
                rt().spawn(async move {
                    if let Err(e) = app.set_workspace_paused(&api::By::Window(WindowSeal(())), &app.workspace(), paused) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // Needs you buttons: done, snooze, unsnooze, dismiss, pin, answer, step, stuck.
            "need" => {
                let (action, id, ws) = (s("action"), s("id"), s("ws"));
                rt().spawn(async move {
                    if let Err(e) = app.need_user(&api::By::Window(WindowSeal(())), &action, &id, Some(&ws), &msg) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // Cross-workspace messages: allow once / always, deny, and the standing rules.
            // Only the user's clicks reach this: never add an HTTP route for these.
            "xws" => {
                let action = s("action");
                rt().spawn(async move {
                    if let Err(e) = app.xws_user(&action, &msg) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // The Command chat's draft brief: Send (the user's edited text) or Discard. Only the
            // user's clicks reach this: never add an HTTP route or MCP tool for it.
            "cmd_draft" => {
                let action = s("action");
                rt().spawn(async move {
                    if let Err(e) = app.cmd_draft_user(&action, &msg) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // Content pipelines: Approve / Redo on a stage (P13), a pick among its choices
            // (P16) and the user's own gate for a stage (P18). Window only: the seal is the
            // proof, and the fingerprint is what the board showed.
            "pipeline_decide" => pipeline_ipc(app, msg, |app, msg| app.pipeline_decide(&WindowSeal(()), msg)),
            "pipeline_pick" => pipeline_ipc(app, msg, |app, msg| app.pipeline_pick(&WindowSeal(()), msg)),
            "pipeline_gate" => pipeline_ipc(app, msg, |app, msg| app.pipeline_set_gate(&WindowSeal(()), msg)),
            // Archive / Unarchive finished items (P30): window only, never an HTTP route or MCP tool.
            "pipeline_archive" => pipeline_ipc(app, msg, |app, msg| app.pipeline_archive(&WindowSeal(()), msg)),
            // Wave 4 (window only, never an HTTP route or MCP tool): open a stage's output folder
            // in Explorer (P28), export an item's report (P29), start from a template (P4).
            "pipeline_open_folder" => pipeline_ipc(app, msg, |app, msg| app.pipeline_open_folder(&WindowSeal(()), msg)),
            "pipeline_report" => pipeline_ipc(app, msg, |app, msg| app.pipeline_report(&WindowSeal(()), msg)),
            "pipeline_template" => pipeline_ipc(app, msg, |app, msg| app.pipeline_template(&WindowSeal(()), msg)),
            // An agent's setting change request: Approve or Deny. Every change asks; there is no
            // standing rule. Only the user's clicks reach this: never add an HTTP route for it.
            "setting_req" => {
                let action = s("action");
                rt().spawn(async move {
                    if let Err(e) = app.setreq_user(&action, &msg) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // Local AI setup: "Set up for me", and Approve / Deny on a download or GPU-run card.
            // Window only: the only place an `Approved` can be minted (docs/local-ai-design.md §8.4).
            // Off the window's thread, like the ops above: starting the setup thread's turn spawns tasks.
            "local_setup_start" => {
                rt().spawn(async move {
                    let r = app.local_setup_start(&WindowSeal(())).unwrap_or_else(|e| e);
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": r}));
                });
            }
            "local_ai_req" => {
                let action = s("action");
                rt().spawn(async move {
                    if let Err(e) = app.local_ai_user(&WindowSeal(()), &action, &msg) {
                        app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                    }
                });
            }
            // Cancel a pending timed revert (Settings > Temporary). Window only.
            "setting_revert_cancel" => {
                if let Err(e) = app.setreq_revert_cancel(&s("id")) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                }
            }
            // "⧉ Pop out" on the Queue and Needs you panes: the new window loads the same page in
            // single-pane mode and talks to the app through this same handler.
            "pop_out_pane" => {
                if let Err(e) = pop_out_pane(&s("pane")) {
                    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
                }
            }
            "queue_approve_low_risk" => {
                let shown: Vec<(String, String)> = msg.get("items").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| {
                    Some((x.get("id")?.as_str()?.to_string(), x.get("hash")?.as_str()?.to_string()))
                }).collect()).unwrap_or_default();
                rt().spawn(async move {
                    match app.queue_approve_low_risk(&api::By::Window(WindowSeal(())), &shown) {
                        Ok(n) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": format!("approved {n} low-risk item(s)")})),
                        Err(e) => app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e})),
                    }
                });
            }
            _ => {}
        }
    }
}

pub use window_entry::WindowSeal;
#[cfg(test)]
pub use window_entry::test_seal;
use window_entry::{ipc_entry, tray_kill_switch};
#[cfg(test)]
pub(crate) use window_entry::{handle_ipc, no_unwind};

/// The tray icon, with a red dot when something waits for approval.
fn tray_icon_with_dot(dot: bool) -> Option<tray_icon::Icon> {
    let mut px = include_bytes!("../assets/icon64.rgba").to_vec();
    if dot {
        let (cx, cy, r) = (50.0f32, 14.0f32, 13.0f32);
        for y in 0..64 {
            for x in 0..64 {
                let d = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
                if d <= r {
                    let i = (y * 64 + x) * 4;
                    let edge = d > r - 2.0;
                    px[i..i + 4].copy_from_slice(if edge { &[255, 255, 255, 255] } else { &[220, 38, 38, 255] });
                }
            }
        }
    }
    tray_icon::Icon::from_rgba(px, 64, 64).ok()
}

pub fn attention() {
    if let Some(p) = PROXY.get() {
        let _ = p.lock().unwrap().send_event(UiEvent::Attention);
    }
}

/// Returns false when there's no native window (--serve mode); the page then
/// opens a browser window itself.
pub fn pop_out(key: &str, title: &str) -> bool {
    match PROXY.get() {
        Some(p) => p.lock().unwrap().send_event(UiEvent::PopOut { key: key.into(), title: title.into() }).is_ok(),
        None => false,
    }
}

/// May a message on the window's IPC channel be acted on? Only from the app's own page: the
/// reported URI has the window URL's scheme, host and port, and its path is exactly `/`
/// (any query, such as `?t=…&pane=…`, or fragment). `/static/…`, `/api/…`, `about:srcdoc`,
/// another port or host are dropped (docs/device-preview-design.md §4, D5).
pub(crate) fn ipc_page_allowed(uri: &str, window_url: &str) -> bool {
    let origin: String = window_url.splitn(4, '/').take(3).collect::<Vec<_>>().join("/");
    if !origin.starts_with("http://") {
        return false;
    }
    let Some(rest) = uri.strip_prefix(origin.as_str()) else { return false };
    // After the origin: the path up to a query or fragment, which must be "/" (or empty).
    let path = rest.split(['?', '#']).next().unwrap_or("");
    matches!(path, "" | "/")
}

/// The panes that can be popped out into their own window: (pane, window title).
pub const PANES: [(&str, &str); 3] = [("queue", "Queue"), ("needs", "Needs you"), ("preview", "Device preview")];

/// Open (or focus) a pane's own window. Only from the window's IPC channel.
pub fn pop_out_pane(pane: &str) -> Result<(), String> {
    if !PANES.iter().any(|(p, _)| *p == pane) {
        return Err(format!("no pane {pane}"));
    }
    match PROXY.get() {
        Some(p) => p.lock().unwrap().send_event(UiEvent::PopPane(pane.into())).map_err(|_| "the window is closing".to_string()),
        None => Err("pop-out windows need the desktop app".into()),
    }
}

/// Where each pane window was last (physical x, y, width, height), kept across runs.
fn pane_geometry_file(app: &app::App) -> std::path::PathBuf {
    app.paths.data_dir.join("pane-windows.json")
}

fn load_pane_geometry(app: &app::App) -> HashMap<String, (i32, i32, u32, u32)> {
    std::fs::read_to_string(pane_geometry_file(app)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// A pop-out or pane window that couldn't open: say so in the main window and the log.
fn window_failed(app: &app::App, e: &str) {
    eprintln!("{e}");
    app.hub.broadcast(serde_json::json!({"kind": "toast", "text": e}));
}

fn save_pane_geometry(app: &app::App, g: &HashMap<String, (i32, i32, u32, u32)>) {
    if let Ok(t) = serde_json::to_string(g) {
        let _ = std::fs::write(pane_geometry_file(app), t);
    }
}

/// Quit the app (window mode), or the process (--serve). Used before updating.
pub fn quit_app() {
    match PROXY.get() {
        Some(p) => {
            let _ = p.lock().unwrap().send_event(UiEvent::Quit);
        }
        None => std::process::exit(0),
    }
}

pub fn show_main() -> bool {
    match PROXY.get() {
        Some(p) => p.lock().unwrap().send_event(UiEvent::Show).is_ok(),
        None => false,
    }
}

/// If the app is already running, ask it to show its window and return true.
fn wake_existing(paths: &config::Paths) -> bool {
    use std::io::{Read, Write};
    let Ok(text) = std::fs::read_to_string(paths.data_dir.join("instance.json")) else { return false };
    let Ok(info) = serde_json::from_str::<serde_json::Value>(&text) else { return false };
    let (Some(port), Some(token)) = (info["port"].as_u64(), info["token"].as_str()) else { return false };
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port as u16));
    let Ok(mut s) = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(800)) else { return false };
    let _ = s.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let req = format!(
        "POST /api/show HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Orch-Token: {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut buf = [0u8; 64];
    let n = s.read(&mut buf).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 200")
}

fn token() -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut rng = rand::rng();
    (0..40).map(|_| CHARS[rng.random_range(0..CHARS.len())] as char).collect()
}

async fn start(desktop: bool, port: u16) -> (Arc<app::App>, String) {
    let paths = config::Paths::resolve();
    if paths.is_test_home() {
        notify::use_fake(paths.data_dir.join("notifications-fake.log"));
        config::log_line(&paths.data_dir, "test instance (ORCH_HOME isn't the default data dir): the fake notifier is on; toasts and pushes go to notifications-fake.log, never out");
    }
    // Data stranded in a packaged app's redirected AppData (see migrate.rs).
    let rescued = migrate::rescue_packaged_data(&paths);
    let app = app::App::new(paths, token());
    app.restore_resumes_after_update();
    if let Some(note) = rescued {
        let key = app.orch_key();
        app.hub.emit(&key, serde_json::json!({"kind": "notice", "text": note}));
    }
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await.expect("bind 127.0.0.1");
    let port = listener.local_addr().unwrap().port();
    app.port.store(port, Ordering::Relaxed);
    let router = web::router(app.clone(), desktop);
    tokio::spawn(async move {
        axum::serve(listener, router).await.ok();
    });
    // Deadline watchdog for paid orders' capacity reservations (every 30 minutes).
    let a = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30 * 60)).await;
            a.capacity_watchdog();
        }
    });
    // Scheduled routines of business workspaces (checked every 30 s).
    let a = app.clone();
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
            a.schedule_tick();
            a.business_tick();
            a.needs_tick();
            a.brain_tidy_tick();
            // Content pipeline stages waiting for review (outputs are hashed: a blocking thread).
            let b = a.clone();
            let _ = tokio::task::spawn_blocking(move || b.pipeline_scan_all()).await;
            a.setting_revert_tick();
            a.digest_tick();
        }
    });
    // The CLI's --help flag checks: at startup, off the async threads, and again whenever the
    // CLI file changes (checked every minute; an unchanged file costs one stat).
    let a = app.clone();
    tokio::spawn(async move {
        loop {
            let settings = a.settings();
            let _ = tokio::task::spawn_blocking(move || runner::precheck_cli(&settings.claude_exe())).await;
            tokio::time::sleep(std::time::Duration::from_secs(60)).await;
        }
    });
    // Update check: at startup, then twice a day.
    let a = app.clone();
    tokio::spawn(async move {
        loop {
            if a.settings().check_updates {
                if let Ok(found) = tokio::task::spawn_blocking(updates::check).await {
                    *a.update.lock().unwrap() = found;
                    a.touch();
                }
            }
            tokio::time::sleep(std::time::Duration::from_secs(12 * 3600)).await;
        }
    });
    let url = page_url(port, &app.token);
    (app, url)
}

/// The app page every window loads (pop-outs add `&view=`, pane windows `&pane=`).
fn page_url(port: u16, token: &str) -> String {
    format!("http://127.0.0.1:{port}/?t={token}")
}

/// One runtime for the whole process; 'static so the window's event loop can use it.
fn rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("tokio runtime"))
}

fn shutdown(app: &app::App) {
    app.pairing_shutdown();
    app.stop_all();
    // Give stopped turns a moment to kill their process trees and save.
    rt().block_on(tokio::time::sleep(std::time::Duration::from_millis(600)));
    rt().block_on(app.shutdown_local());
}

fn main() {
    #[cfg(debug_assertions)]
    if let Some(e) = config::debug_home_problem(std::env::var_os("ORCH_HOME").as_deref(), std::env::var_os("APPDATA").as_deref(), std::env::var_os("LOCALAPPDATA").as_deref()) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    // A shared session's PreToolUse hook (policy::hook): no window, no app, exits at once.
    // OS strings: a non-Unicode argument must not panic outside the hook's watchdog.
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(policy::hook::HOOK_ARG)) {
        std::process::exit(policy::hook::run(&std::env::args_os().collect::<Vec<_>>()));
    }
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--uninstall") {
        uninstall::run(&args);
        return;
    }

    if args.iter().any(|a| a == "--serve") {
        let port = args
            .iter()
            .position(|a| a == "--port")
            .and_then(|i| args.get(i + 1))
            .and_then(|p| p.parse().ok())
            .unwrap_or(0);
        let (_app, url) = rt().block_on(start(false, port));
        println!("Orchestrator running at {url}");
        rt().block_on(async { tokio::signal::ctrl_c().await.ok() });
        return;
    }

    let paths = config::Paths::resolve();
    if wake_existing(&paths) {
        return; // already running (maybe in the tray): its window is shown instead
    }
    let (app, url) = rt().block_on(start(true, 0));
    // instance.json: by rename only, never in place (a reader could see half a file), on its
    // own thread so startup doesn't wait (0.7.2b "instance.json").
    let a = app.clone();
    std::thread::spawn(move || {
        let instance = a.paths.data_dir.join("instance.json");
        let text = serde_json::json!({"port": a.port.load(Ordering::Relaxed), "token": a.token}).to_string();
        let busy = || {
            config::log_line(&a.paths.data_dir, "instance.json is held open by another program: the old file is kept whole; retrying every 30 s");
            a.need_add(needs::Need {
                workspace: a.workspace(), kind: "heads_up".into(), title: "instance.json is held open by another program".into(),
                tldr: "Programs on this PC that read instance.json may see the last run's port and token until it lets go.".into(),
                why: "A reader opened the file without allowing it to be replaced. The app keeps the old file whole and tries again every 30 seconds.".into(),
                priority: "today".into(), source: "app".into(), ..Default::default()
            });
            a.touch();
        };
        match INSTANCE_FILE.write_until_landed(&instance, &text, config::ATOMIC_BUDGET, std::time::Duration::from_secs(30), busy) {
            Ok(_) => {}
            Err(e) => config::log_line(&a.paths.data_dir, &format!("instance.json couldn't be written: {e}")),
        }
    });
    // orchestrator.exe --import <folder>: open on that Claude Code project and set it up.
    if let Some(path) = args.iter().position(|a| a == "--import").and_then(|i| args.get(i + 1)) {
        let a = app.clone();
        let path = path.clone();
        rt().spawn(async move {
            let _ = tokio::task::spawn_blocking(move || a.import_project(&path)).await;
        });
    }
    // --minimized: started at sign-in; stay in the tray until the user opens the window.
    run_windows(app, url, args.iter().any(|a| a == "--minimized"));
}

/// instance.json: its writer thread and quit share this, so quit's delete is the last word.
static INSTANCE_FILE: config::Landing = config::Landing::new();

fn run_windows(app: Arc<app::App>, url: String, minimized: bool) {
    use tao::dpi::LogicalSize;
    use tao::event::{Event, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopWindowTarget};
    use tao::window::{Icon, Window, WindowBuilder, WindowId};

    let event_loop = EventLoopBuilder::<UiEvent>::with_user_event().build();
    let _ = PROXY.set(Mutex::new(event_loop.create_proxy()));
    let proxy = Mutex::new(event_loop.create_proxy());
    tray_icon::TrayIconEvent::set_event_handler(Some(move |e| {
        let _ = proxy.lock().unwrap().send_event(UiEvent::Tray(e));
    }));
    let proxy = Mutex::new(event_loop.create_proxy());
    tray_icon::menu::MenuEvent::set_event_handler(Some(move |e| {
        let _ = proxy.lock().unwrap().send_event(UiEvent::Menu(e));
    }));
    // Ctrl+Alt+I anywhere: save the clipboard to the business inbox. If another program
    // already owns the shortcut, the app runs without it.
    let hotkeys = global_hotkey::GlobalHotKeyManager::new().ok();
    if let Some(m) = &hotkeys {
        use global_hotkey::hotkey::{Code, HotKey, Modifiers};
        let _ = m.register(HotKey::new(Some(Modifiers::CONTROL | Modifiers::ALT), Code::KeyI));
    }
    let proxy = Mutex::new(event_loop.create_proxy());
    global_hotkey::GlobalHotKeyEvent::set_event_handler(Some(move |e| {
        let _ = proxy.lock().unwrap().send_event(UiEvent::Hotkey(e));
    }));

    let light = app.settings().theme == "light";
    let bg = if light { (255, 255, 255, 255) } else { (24, 24, 24, 255) };
    let icon = || Icon::from_rgba(include_bytes!("../assets/icon64.rgba").to_vec(), 64, 64).ok();
    let theme = Some(if light { tao::window::Theme::Light } else { tao::window::Theme::Dark });
    let mut context = wry::WebContext::new(Some(app.paths.data_dir.join("webview")));

    let ipc_app = app.clone();
    // `at`: a saved position and size (physical pixels), used only if it's on a screen.
    let make = move |target: &EventLoopWindowTarget<UiEvent>, context: &mut wry::WebContext, title: &str, url: &str, w: f64, h: f64,
                     at: Option<(i32, i32, u32, u32)>|
     -> Result<(Window, wry::WebView), String> {
        let mut builder = WindowBuilder::new()
            .with_title(title)
            .with_inner_size(LogicalSize::new(w, h))
            .with_min_inner_size(LogicalSize::new(520.0, 400.0))
            .with_window_icon(icon())
            .with_theme(theme);
        if let Some((x, y, gw, gh)) = at {
            let on_screen = target.available_monitors().any(|m| {
                let (p, s) = (m.position(), m.size());
                x + 40 >= p.x && y + 10 >= p.y && x + 40 < p.x + s.width as i32 && y + 10 < p.y + s.height as i32
            });
            if on_screen && gw >= 300 && gh >= 200 {
                builder = builder.with_position(tao::dpi::PhysicalPosition::new(x, y)).with_inner_size(tao::dpi::PhysicalSize::new(gw, gh));
            }
        }
        let window = builder.build(target).map_err(|e| format!("could not open the window: {e}"))?;
        let ipc_app = ipc_app.clone();
        // Only the app's own page may use the window's channel (ipc_page_allowed).
        let page = url.to_string();
        let webview = wry::WebViewBuilder::new_with_web_context(context)
            .with_url(url)
            .with_ipc_handler(move |req: wry::http::Request<String>| {
                if ipc_page_allowed(&req.uri().to_string(), &page) {
                    ipc_entry(&ipc_app, req.body());
                }
            })
            .with_background_color(bg)
            .with_devtools(cfg!(debug_assertions))
            .build(&window)
            .map_err(|e| format!("could not open the page (is the WebView2 runtime installed?): {e}"))?;
        Ok((window, webview))
    };

    let (main_window, main_view) = make(&event_loop, &mut context, "Orchestrator", &url, 1400.0, 900.0, None).expect("the main window");
    let main_id = main_window.id();
    if minimized {
        main_window.set_visible(false);
    }

    // Tray icon: the app keeps running when the window is closed.
    use tray_icon::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
    let menu = Menu::new();
    let open_item = MenuItem::with_id("open", "Open Orchestrator", true, None);
    // Kill switch for every business workspace: approved items aren't handed out while on.
    let pause_item = CheckMenuItem::with_id("pause_outbound", "Pause outbound (all business workspaces)", true, app.outbound_paused_all(), None);
    let quit_item = MenuItem::with_id("quit", "Quit Orchestrator", true, None);
    let _ = menu.append_items(&[&open_item, &pause_item, &PredefinedMenuItem::separator(), &quit_item]);
    let tray_icon_img = tray_icon::Icon::from_rgba(include_bytes!("../assets/icon64.rgba").to_vec(), 64, 64).ok();
    let mut tray_builder = tray_icon::TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("Orchestrator — click to open, right-click to quit");
    if let Some(i) = tray_icon_img {
        tray_builder = tray_builder.with_icon(i);
    }
    let tray = tray_builder.build().ok();
    let instance_file = app.paths.data_dir.join("instance.json");
    // Pop-out windows, and which conversation each one shows.
    let mut popouts: HashMap<WindowId, (Window, wry::WebView, String)> = HashMap::new();
    // Pane windows (Queue, Needs you), and which pane each one shows.
    let mut panes: HashMap<WindowId, (Window, wry::WebView, String)> = HashMap::new();
    let mut pane_geometry = load_pane_geometry(&app);
    let geometry_of = |w: &Window| -> Option<(i32, i32, u32, u32)> {
        let p = w.outer_position().ok()?;
        let s = w.inner_size();
        (!w.is_minimized()).then_some((p.x, p.y, s.width, s.height))
    };

    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        let _keep_alive = (&main_view, &tray);
        let show = |w: &Window| {
            w.set_visible(true);
            w.set_minimized(false);
            w.set_focus();
        };
        let mut quit = false;
        match event {
            Event::UserEvent(UiEvent::Show) => show(&main_window),
            Event::UserEvent(UiEvent::Pairing(v)) => {
                let _ = main_view.evaluate_script(&format!("window.orchPairing && window.orchPairing({v})"));
            }
            Event::UserEvent(UiEvent::PreviewMac(v)) => {
                let _ = main_view.evaluate_script(&format!("window.orchPreviewMac && window.orchPreviewMac({v})"));
            }
            Event::UserEvent(UiEvent::Quit) => quit = true,
            Event::UserEvent(UiEvent::Tray(tray_icon::TrayIconEvent::Click {
                button: tray_icon::MouseButton::Left,
                button_state: tray_icon::MouseButtonState::Up,
                ..
            })) => show(&main_window),
            Event::UserEvent(UiEvent::Tray(_)) => {}
            Event::UserEvent(UiEvent::Hotkey(e)) => {
                let _ = &hotkeys;
                if e.state == global_hotkey::HotKeyState::Pressed {
                    let a = app.clone();
                    rt().spawn(async move {
                        if let Err(err) = a.inbox_from_clipboard() {
                            a.hub.broadcast(serde_json::json!({"kind": "toast", "text": err}));
                        }
                    });
                }
            }
            Event::UserEvent(UiEvent::Badge(n)) => {
                if let Some(t) = &tray {
                    let _ = t.set_icon(tray_icon_with_dot(n > 0));
                    let tip = if n > 0 { format!("Orchestrator — {n} waiting for your approval") } else { "Orchestrator — click to open, right-click to quit".into() };
                    let _ = t.set_tooltip(Some(tip));
                }
            }
            Event::UserEvent(UiEvent::Menu(e)) => {
                if e.id == "open" {
                    show(&main_window);
                } else if e.id == "pause_outbound" {
                    let on = pause_item.is_checked();
                    let a = app.clone();
                    rt().spawn(async move { tray_kill_switch(&a, on) });
                } else if e.id == "quit" {
                    quit = true;
                }
            }
            Event::UserEvent(UiEvent::Attention) => {
                let any_focused = main_window.is_focused() || popouts.values().any(|(w, _, _)| w.is_focused());
                if !any_focused {
                    main_window.request_user_attention(Some(tao::window::UserAttentionType::Informational));
                }
            }
            Event::UserEvent(UiEvent::PopOut { key, title }) => {
                if let Some((w, _, _)) = popouts.values().find(|(_, _, k)| *k == key) {
                    w.set_minimized(false);
                    w.set_focus();
                } else {
                    let pop_url = format!("{url}&view={key}");
                    // A pop-out that can't open is skipped, never a crash of the whole app.
                    match make(target, &mut context, &format!("{title} — Orchestrator"), &pop_url, 920.0, 860.0, None) {
                        Ok((w, v)) => {
                            popouts.insert(w.id(), (w, v, key));
                        }
                        Err(e) => window_failed(&app, &e),
                    }
                }
            }
            Event::UserEvent(UiEvent::PopPane(pane)) => {
                if let Some((w, _, _)) = panes.values().find(|(_, _, p)| *p == pane) {
                    show(w);
                } else {
                    let title = PANES.iter().find(|(p, _)| *p == pane).map(|(_, t)| *t).unwrap_or("Pane");
                    let pane_url = format!("{url}&pane={pane}");
                    let at = pane_geometry.get(&pane).copied();
                    match make(target, &mut context, &format!("{title} — Orchestrator"), &pane_url, 760.0, 860.0, at) {
                        Ok((w, v)) => {
                            panes.insert(w.id(), (w, v, pane));
                        }
                        Err(e) => window_failed(&app, &e),
                    }
                }
            }
            Event::WindowEvent { window_id, event: WindowEvent::CloseRequested, .. } => {
                if window_id == main_id {
                    // Keep working in the background; quit from the tray menu. Pane windows
                    // belong to the main window, so they close with it.
                    main_window.set_visible(false);
                    for (w, _, pane) in panes.values() {
                        if let Some(g) = geometry_of(w) {
                            pane_geometry.insert(pane.clone(), g);
                        }
                    }
                    if !panes.is_empty() {
                        save_pane_geometry(&app, &pane_geometry);
                    }
                    panes.clear();
                } else if let Some((w, _, pane)) = panes.remove(&window_id) {
                    if let Some(g) = geometry_of(&w) {
                        pane_geometry.insert(pane, g);
                        save_pane_geometry(&app, &pane_geometry);
                    }
                } else {
                    popouts.remove(&window_id);
                }
            }
            _ => {}
        }
        if quit {
            for (w, _, pane) in panes.values() {
                if let Some(g) = geometry_of(w) {
                    pane_geometry.insert(pane.clone(), g);
                }
            }
            if !panes.is_empty() {
                save_pane_geometry(&app, &pane_geometry);
            }
            panes.clear();
            popouts.clear();
            // Through the writer's lock: a rename still in flight can't land after this.
            INSTANCE_FILE.remove(&instance_file);
            shutdown(&app);
            *control_flow = ControlFlow::Exit;
        }
    });
}

#[cfg(test)]
mod user_ops_tests {
    /// `brief_view` reads lesson text: a sealed window op (USER_OPS), never an open one.
    #[test]
    fn brief_view_is_a_user_op() {
        assert!(super::USER_OPS.contains(&"brief_view"));
    }

    /// Brain v2 S5 wiring, through the window's own op path: the memory card's answer reaches
    /// `memory_card` and lands in settings, Undo reaches `brain_tidy_undo`, and the Settings
    /// switch round-trips through `settings_user` into settings.json and back.
    #[tokio::test]
    async fn s5_window_ops_reach_their_methods_and_the_switch_round_trips() {
        use serde_json::json;
        assert!(super::USER_OPS.contains(&"brain_tidy_undo") && super::USER_OPS.contains(&"memory_card"), "sealed window ops");
        let (app, ws, _) = crate::app::v1_test_app();
        let seal = crate::test_seal();
        let id = app.need_add(crate::needs::Need { workspace: ws.clone(), kind: "claude_memory".into(), title: "memory".into(), ..Default::default() });
        let r = super::user_op(&seal, &app, &json!({"op": "memory_card", "id": id, "choice": "keep"})).await.unwrap();
        assert!(r["done"].as_str().unwrap().contains("keeps its own memory"));
        assert_eq!(app.settings().claude_memory.get(&ws).map(String::as_str), Some("keep"));
        let e = super::user_op(&seal, &app, &json!({"op": "brain_tidy_undo", "id": "n-none"})).await.unwrap_err();
        assert!(e.contains("no Compress lessons card"), "{e}");
        for on in [true, false] {
            let r = super::user_op(&seal, &app, &json!({"op": "settings_user", "patch": {"keep_claude_memory": on}})).await.unwrap();
            assert_eq!(r["keep_claude_memory"], json!(on), "settings_json shows it");
            assert_eq!(app.settings().keep_claude_memory, on);
            let paths = crate::config::Paths { config_dir: app.paths.config_dir.clone(), data_dir: app.paths.data_dir.clone() };
            assert_eq!(crate::config::Settings::load(&paths).keep_claude_memory, on, "saved to settings.json");
        }
    }
}

#[cfg(test)]
mod ipc_page_tests {
    use super::{ipc_page_allowed, page_url};

    /// The windows the app opens: the main window, a pop-out conversation and every pane
    /// window, as their URLs are built in `run_window`, and the URI WebView2 reports for them.
    #[test]
    fn the_apps_own_windows_pass() {
        let url = page_url(7420, "tok123");
        assert_eq!(url, "http://127.0.0.1:7420/?t=tok123");
        let mut windows = vec![url.clone(), format!("{url}&view=t-1")];
        windows.extend(super::PANES.iter().map(|(p, _)| format!("{url}&pane={p}")));
        for w in &windows {
            assert!(ipc_page_allowed(w, w), "{w}");
            for u in ["http://127.0.0.1:7420/", "http://127.0.0.1:7420", "http://127.0.0.1:7420/?t=x&pane=queue", "http://127.0.0.1:7420/#s", "http://127.0.0.1:7420?t=x"] {
                assert!(ipc_page_allowed(u, w), "{u} from {w}");
            }
        }
    }

    /// Anything but the page itself is dropped: other paths under the origin, opaque frames,
    /// another port or host, and look-alike origins.
    #[test]
    fn other_pages_and_frames_are_dropped() {
        let w = page_url(7420, "tok123");
        for u in [
            "http://127.0.0.1:7420/static/preview-shim.html", "http://127.0.0.1:7420/static/app.js", "http://127.0.0.1:7420/api/x",
            "http://127.0.0.1:7420/file?path=x", "http://127.0.0.1:7420//", "http://127.0.0.1:7420/%2F", "http://127.0.0.1:7420/static/../",
            "about:srcdoc", "about:blank", "data:text/html,x", "", "/", "http://127.0.0.1:7421/", "http://127.0.0.1:74201/",
            "http://127.0.0.1:7420.evil/", "http://127.0.0.1:7420@evil/", "http://127.0.0.1:7420\\", "http://localhost:7420/",
            "https://127.0.0.1:7420/", "http://127.0.0.10:7420/",
        ] {
            assert!(!ipc_page_allowed(u, &w), "{u:?} must be dropped");
        }
        assert!(!ipc_page_allowed("http://127.0.0.1:7420/", "about:blank"), "no app page, nothing passes");
    }
}
