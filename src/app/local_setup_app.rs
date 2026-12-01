//! The local AI setup thread, app side (docs/local-ai-design.md §7, §8 item 4).
//!
//! "Set up for me" (window only) spawns the setup thread on Claude with the playbook as its
//! brief. The thread asks for each download and GPU run with the `local_ai_request` tool: the
//! app puts an approval card on Needs you and waits. Only the window's Approve (handle_ipc op
//! "local_ai_req", which holds a `WindowSeal`) mints the `Approved` the helpers require; the
//! agent, HTTP and the shared token can't.

use super::App;
use crate::local_setup::{self as ls, Action, Approved, DownloadRequest, ServerToml};
use crate::needs::Need;
use crate::store::now;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;
use tokio::sync::oneshot;

/// How long a request waits for the user.
const WAIT: Duration = Duration::from_secs(30 * 60);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(4 * 3600);
const GPU_TIMEOUT: Duration = Duration::from_secs(30 * 60);

struct Pending {
    action: Action,
    need_id: String,
    tx: oneshot::Sender<Option<Approved>>,
}

/// Waiting requests by id. Process-wide: ids are unique, and a request lives only while its
/// agent call waits.
static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

impl App {
    /// "Set up for me" (Settings → Local; handle_ipc op "local_setup_start" only): spawn the
    /// setup thread on the Claude plan backend with the playbook as its brief.
    pub fn local_setup_start(self: &Arc<Self>, _seal: &crate::WindowSeal) -> Result<String, String> {
        let ws = self.workspace();
        if self.store.lock().unwrap().get(ls::SETUP_THREAD).is_some() {
            return Err(format!("the thread {} already exists: open it, or delete it to start over", ls::SETUP_THREAD));
        }
        self.create_thread(&ws, ls::SETUP_THREAD, None, Some("plan"), None, None)?;
        // The brief is the app's text, not the user's words: it comes from "orchestrator" like any spawn.
        self.send_to_thread(ls::SETUP_THREAD, &ls::setup_brief(&self.paths.data_dir), "orchestrator", vec![], false)?;
        Ok(format!("started {}", ls::SETUP_THREAD))
    }

    /// The setup thread's `local_ai_request` tool. Read-only and local-file actions run at
    /// once; downloads and GPU runs wait for the user's Approve in the window.
    pub async fn local_ai_request(self: &Arc<Self>, key: &str, args: &Value) -> Result<String, String> {
        self.local_ai_request_with(key, args, WAIT).await
    }

    pub async fn local_ai_request_with(self: &Arc<Self>, key: &str, args: &Value, wait: Duration) -> Result<String, String> {
        if key != ls::SETUP_THREAD {
            return Err(format!("local_ai_request is for the {} thread only", ls::SETUP_THREAD));
        }
        let data = self.paths.data_dir.clone();
        let why = s(args, "why");
        let (action, title, details) = match s(args, "action").as_str() {
            "detect_hardware" => {
                let hw = tokio::task::spawn_blocking(ls::detect_hardware).await.map_err(|e| e.to_string())??;
                let tier = ls::tier(&hw);
                return Ok(json!({"hardware": hw, "tier": tier}).to_string());
            }
            "server_toml" => {
                let list = |k: &str| args.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
                let cfg = ServerToml {
                    exe: s(args, "exe"),
                    args: list("args"),
                    idle_unload_s: args.get("idle_unload_s").and_then(Value::as_u64).unwrap_or(600),
                    games: list("games"),
                    lock_dir: Some(s(args, "lock_dir")).filter(|l| !l.is_empty()),
                    health_path: Some(s(args, "health_path")).filter(|h| !h.is_empty()).unwrap_or_else(|| "/health".into()),
                };
                let p = ls::write_server_toml(&data, &cfg)?;
                return Ok(format!("wrote {}", p.display()));
            }
            "download" => {
                let req = DownloadRequest {
                    url: s(args, "url"),
                    sha256: s(args, "sha256").to_ascii_lowercase(),
                    size: args.get("size").and_then(Value::as_u64).unwrap_or(0),
                    dest: s(args, "dest"),
                    name: s(args, "name"),
                    licence: s(args, "licence"),
                };
                req.validate(&data)?;
                let title = format!("Download {}?", if req.name.is_empty() { &req.dest } else { &req.name });
                let details = format!("{} ({:.2} GB, licence {})\nfrom {}\nto local-ai/{}\nSHA-256 {}",
                    req.name, req.size as f64 / (1u64 << 30) as f64, if req.licence.is_empty() { "not given" } else { &req.licence }, req.url, req.dest, req.sha256);
                (Action::Download(req), title, details)
            }
            a @ ("benchmark" | "cache_check") => {
                let minutes = args.get("minutes").and_then(Value::as_u64).unwrap_or(5);
                let what = format!("{a} on the GPU (about {minutes} min, the GPU is busy meanwhile)");
                (Action::Gpu { what: what.clone() }, format!("Run a GPU {a}?"), what)
            }
            other => return Err(format!("unknown action {other:?}: detect_hardware, server_toml, download, benchmark, cache_check")),
        };
        if why.is_empty() {
            return Err("why is required: one line the user reads before approving".into());
        }
        let ws = self.ws_of(key);
        let id = format!("la{}-{:04x}", (now() * 1000.0) as u64, rand::random::<u16>());
        let need_id = self.need_add(Need {
            workspace: ws.clone(),
            kind: "local_ai".into(),
            title,
            tldr: format!("{} asks: {}", ls::SETUP_THREAD, details.lines().next().unwrap_or("")),
            details,
            why,
            recommend: "approve".into(),
            minutes: 1,
            priority: "today".into(),
            source: key.into(),
            ref_id: id.clone(),
            ..Default::default()
        });
        let (tx, rx) = oneshot::channel();
        PENDING.lock().unwrap().insert(id.clone(), Pending { action, need_id: need_id.clone(), tx });
        self.hub.emit(key, json!({"kind": "local_ai_request", "id": id, "need_id": need_id}));
        self.needs_changed(&ws);
        self.touch();

        // A stopped turn drops this future: the request goes with it.
        struct Cleanup(Arc<App>, String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let p = PENDING.lock().unwrap().remove(&self.1);
                if let Some(p) = p {
                    self.0.close_need(&p.need_id, "dismissed", "app", "the agent stopped waiting");
                }
            }
        }
        let _cleanup = Cleanup(self.clone(), id.clone());
        let approved = match tokio::time::timeout(wait, rx).await {
            Ok(Ok(Some(a))) => a,
            Ok(Ok(None)) => return Err("the user denied this; nothing was downloaded or run. Don't ask again the same way".into()),
            Ok(Err(_)) => return Err("the request was cancelled; nothing was downloaded or run".into()),
            Err(_) => return Err("the user didn't answer in time; nothing was downloaded or run".into()),
        };
        let result = match approved.action() {
            Action::Download(_) => {
                let a = approved;
                tokio::task::spawn_blocking(move || ls::download(&a, &data, DOWNLOAD_TIMEOUT)).await.map_err(|e| e.to_string())?
                    .map(|p| format!("downloaded and SHA-256 verified: {}", p.display()))
            }
            Action::Gpu { what } if what.starts_with("benchmark") => {
                let (exe, gguf) = (s(args, "exe"), s(args, "gguf"));
                let extra: Vec<String> = args.get("extra").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
                let a = approved;
                tokio::task::spawn_blocking(move || ls::benchmark(&a, &data, &exe, &gguf, &extra, GPU_TIMEOUT)).await.map_err(|e| e.to_string())?
                    .map(|b| json!(b).to_string())
            }
            Action::Gpu { .. } => {
                let port = args.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).ok_or("port is required")?;
                let prompt = s(args, "prompt");
                if prompt.len() < 1000 {
                    return Err("prompt must be a long prompt (about 20k tokens)".into());
                }
                ls::cache_check(&approved, port, &s(args, "key"), &s(args, "model"), &prompt, GPU_TIMEOUT).await.map(|c| json!(c).to_string())
            }
        };
        self.touch();
        result
    }

    /// The window's Approve / Deny on a local AI card (handle_ipc op "local_ai_req" only, never HTTP).
    pub fn local_ai_user(&self, seal: &crate::WindowSeal, action: &str, v: &Value) -> Result<(), String> {
        let id = s(v, "id");
        let p = {
            let mut m = PENDING.lock().unwrap();
            let rid = m.iter().find(|(k, p)| **k == id || p.need_id == id).map(|(k, _)| k.clone()).ok_or("that request is no longer waiting")?;
            m.remove(&rid).ok_or("that request is no longer waiting")?
        };
        let (decision, status, note) = match action {
            "approve" => (Some(Approved::by_window(seal, p.action)), "done", "approved"),
            "deny" => (None, "dismissed", "denied"),
            other => {
                // Put it back: an unknown action decides nothing.
                PENDING.lock().unwrap().insert(id, p);
                return Err(format!("unknown local_ai_req action {other}"));
            }
        };
        self.close_need(&p.need_id, status, "user", note);
        p.tx.send(decision).map_err(|_| "the agent stopped waiting".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_setup::tests::{file_server, hex, scratch};
    use std::sync::atomic::Ordering;

    fn app(tag: &str) -> Arc<App> {
        let root = scratch(tag);
        let ws = root.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let ws = ws.to_string_lossy().to_string();
        std::fs::write(root.join("state.json"), json!({"workspace": ws, "open_workspaces": [ws]}).to_string()).unwrap();
        let app = App::new(crate::config::Paths { config_dir: root.clone(), data_dir: root.clone() }, "t".repeat(40));
        let cli = std::env::temp_dir().join("orch-no-such-cli").join("claude.exe");
        app.update_settings(&json!({"cli_path": cli.to_string_lossy()})).unwrap();
        app
    }

    fn waiting_for(app: &App, need_src: &str) -> Option<String> {
        app.store.lock().unwrap().needs.iter().find(|n| n.source == need_src && n.kind == "local_ai" && n.status == "open").map(|n| n.ref_id.clone())
    }

    async fn wait_card(app: &App) -> String {
        for _ in 0..200 {
            if let Some(id) = waiting_for(app, ls::SETUP_THREAD) {
                return id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no approval card");
    }

    /// Nothing is fetched until the window approves; a deny fetches nothing; an approve
    /// downloads and verifies.
    #[tokio::test]
    async fn downloads_wait_for_the_windows_approve() {
        let app = app("gate");
        let body = b"setup gate fixture bytes".to_vec();
        let (port, hits) = file_server(body.clone());
        let args = |dest: &str| json!({"action": "download", "url": format!("http://127.0.0.1:{port}/m.gguf"), "sha256": hex(&body), "size": body.len(), "dest": dest, "why": "the model"});
        // Not the setup thread: refused outright.
        assert!(app.local_ai_request_with("other", &args("models/x.gguf"), Duration::from_secs(5)).await.is_err());

        // Deny.
        let a = app.clone();
        let d = args("models/d.gguf");
        let t = tokio::spawn(async move { a.local_ai_request_with(ls::SETUP_THREAD, &d, Duration::from_secs(20)).await });
        let id = wait_card(&app).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 0, "fetched before the user answered");
        app.local_ai_user(&crate::test_seal(), "deny", &json!({"id": id})).unwrap();
        assert!(t.await.unwrap().unwrap_err().contains("denied"));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // No answer: times out, nothing fetched.
        assert!(app.local_ai_request_with(ls::SETUP_THREAD, &args("models/t.gguf"), Duration::from_millis(200)).await.unwrap_err().contains("in time"));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Approve.
        let a = app.clone();
        let ok = args("models/a.gguf");
        let t = tokio::spawn(async move { a.local_ai_request_with(ls::SETUP_THREAD, &ok, Duration::from_secs(20)).await });
        let id = wait_card(&app).await;
        assert!(app.local_ai_user(&crate::test_seal(), "maybe", &json!({"id": id})).is_err());
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        app.local_ai_user(&crate::test_seal(), "approve", &json!({"id": id})).unwrap();
        let r = t.await.unwrap().unwrap();
        assert!(r.contains("SHA-256 verified"), "{r}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read(ls::local_dir(&app.paths.data_dir).join("models/a.gguf")).unwrap(), body);
    }

    #[tokio::test]
    async fn server_toml_and_bad_requests_need_no_card() {
        let app = app("toml");
        let r = app.local_ai_request_with(ls::SETUP_THREAD, &json!({"action": "server_toml", "exe": "bin/b1/llama-server.exe", "args": ["-m", "x.gguf"], "games": ["g.exe"]}), Duration::from_secs(1)).await.unwrap();
        assert!(r.contains("server.toml"));
        assert!(app.local_ai_request_with(ls::SETUP_THREAD, &json!({"action": "server_toml", "exe": "../x.exe"}), Duration::from_secs(1)).await.is_err());
        let bad = json!({"action": "download", "url": "https://evil.example/m", "sha256": "a".repeat(64), "size": 1, "dest": "models/m", "why": "x"});
        assert!(app.local_ai_request_with(ls::SETUP_THREAD, &bad, Duration::from_secs(1)).await.is_err());
        assert!(waiting_for(&app, ls::SETUP_THREAD).is_none());
    }

    #[tokio::test]
    async fn set_up_for_me_spawns_the_setup_thread_on_claude() {
        let app = app("start");
        app.local_setup_start(&crate::test_seal()).unwrap();
        let t = app.store.lock().unwrap().get(ls::SETUP_THREAD).unwrap().clone();
        assert_ne!(t.backend, "local");
        assert!(app.local_setup_start(&crate::test_seal()).is_err(), "only one setup thread");
    }
}
