//! The local AI setup thread, app side (docs/local-ai-design.md §7, §8 item 4).
//!
//! "Set up for me" (window only) spawns the setup thread on Claude with the playbook as its
//! brief, and records which thread that is. Only that thread may call `local_ai_request`.
//! Downloads and GPU runs put an approval card on Needs you showing exactly what will run;
//! only the window's Approve (handle_ipc op "local_ai_req", which holds a `WindowSeal`) mints
//! the `Approved` the helpers require. Closing the card any other way counts as Deny.

use super::App;
use crate::local_setup::{self as ls, Action, Approved, BenchRun, CacheRun, DownloadRequest, ServerToml};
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

struct Pending {
    /// The app's data dir: need ids are only unique within one app.
    owner: std::path::PathBuf,
    action: Action,
    need_id: String,
    tx: oneshot::Sender<Option<Approved>>,
}

/// Waiting requests by request id (unique). Process-wide; a request lives only while its
/// agent call waits. Looked up by need id only within the same app.
static PENDING: LazyLock<Mutex<HashMap<String, Pending>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

fn list(v: &Value, k: &str) -> Vec<String> {
    v.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default()
}

impl App {
    /// "Set up for me" (Settings → Local model, "Pick best for me"; handle_ipc op "local_setup_start" only): spawn the
    /// setup thread on the Claude plan backend with the playbook as its brief.
    pub fn local_setup_start(self: &Arc<Self>, _seal: &crate::WindowSeal) -> Result<String, String> {
        let ws = self.workspace();
        if self.store.lock().unwrap().get(ls::SETUP_THREAD).is_some() {
            return Err(format!("the thread {} already exists: open it, or delete it to start over", ls::SETUP_THREAD));
        }
        self.setup_thread_create(&ws)?;
        // The brief is the app's text, not the user's words: it comes from "orchestrator" like any spawn.
        self.send_to_thread(ls::SETUP_THREAD, &ls::setup_brief(&self.paths.data_dir), "orchestrator", vec![], false)?;
        Ok(format!("started {}", ls::SETUP_THREAD))
    }

    /// Create the setup thread and record its identity (no turn yet).
    /// It runs in manual mode (every tool use the deny rules allow asks the user) and its
    /// identity goes in the app's store, not a file the thread could edit.
    fn setup_thread_create(&self, ws: &str) -> Result<(), String> {
        let row = self.create_thread(ws, ls::SETUP_THREAD, None, Some("plan"), None, None)?;
        self.set_thread_permission(ls::SETUP_THREAD, "manual")?;
        let mut st = self.store.lock().unwrap();
        st.local_setup_thread = row.created_at.to_bits();
        st.save();
        Ok(())
    }

    /// A thread turn's (built-in tools, --disallowedTools) from its role's (`roles::turn_tools`).
    /// The setup thread fails closed: its tools are exactly `local_setup::SETUP_TOOLS`, whatever
    /// the role or a hand-off allows, and `local_setup::SETUP_DENY` joins the role's deny list
    /// (deduplicated). Any other session keeps the role's lists unchanged.
    pub(super) fn setup_turn_tools(&self, name: &str, (tools, mut deny): (Option<String>, Vec<String>)) -> (Option<String>, Vec<String>) {
        if !self.is_setup_thread(name) {
            return (tools, deny);
        }
        for d in ls::SETUP_DENY {
            if !deny.iter().any(|x| x == d) {
                deny.push(d.to_string());
            }
        }
        (Some(ls::SETUP_TOOLS.to_string()), deny)
    }

    /// The supervisor's gate (`local_supervisor::Gate`), run before every start and restart:
    /// `toml_bytes` is the one read of server.toml and `cfg` its parse (see
    /// `local_setup::check_before_launch`). The pins it returns are held while the server runs.
    pub fn local_server_check(&self, toml_bytes: &[u8], cfg: &crate::local_supervisor::ServerConfig) -> Result<ls::Pinned, String> {
        let (verified, sha) = {
            let st = self.store.lock().unwrap();
            (st.local_verified.clone(), st.local_server_toml_sha.clone())
        };
        ls::check_before_launch(&self.paths.data_dir, &verified, &sha, toml_bytes, &cfg.exe, &cfg.args, cfg.lock_dir.as_deref())
    }

    /// The caller is the thread "Set up for me" started (same name and creation time, not
    /// local), not some other thread that took the name.
    pub(crate) fn is_setup_thread(&self, key: &str) -> bool {
        let st = self.store.lock().unwrap();
        // As bits: serde_json's float parsing isn't round-trip exact.
        let at = st.local_setup_thread;
        if at == 0 {
            return false;
        }
        key == ls::SETUP_THREAD && st.get(key).is_some_and(|t| t.created_at.to_bits() == at && t.backend != "local")
    }

    /// The setup thread's `local_ai_request` tool. Read-only and local-file actions run at
    /// once; downloads and GPU runs wait for the user's Approve in the window.
    pub async fn local_ai_request(self: &Arc<Self>, key: &str, args: &Value) -> Result<String, String> {
        self.local_ai_request_with(key, args, WAIT).await
    }

    pub async fn local_ai_request_with(self: &Arc<Self>, key: &str, args: &Value, wait: Duration) -> Result<String, String> {
        if !self.is_setup_thread(key) {
            return Err(format!("local_ai_request is for the {} thread started by \"Set up for me\" only", ls::SETUP_THREAD));
        }
        let data = self.paths.data_dir.clone();
        let action = match s(args, "action").as_str() {
            "detect_hardware" => {
                let hw = tokio::task::spawn_blocking(ls::detect_hardware).await.map_err(|e| e.to_string())??;
                let tier = ls::tier(&hw);
                return Ok(json!({"hardware": hw, "tier": tier}).to_string());
            }
            "server_toml" => {
                let cfg = ServerToml {
                    exe: s(args, "exe"),
                    args: list(args, "args"),
                    idle_unload_s: args.get("idle_unload_s").and_then(Value::as_u64).unwrap_or(600),
                    games: list(args, "games"),
                    lock_dir: Some(s(args, "lock_dir")).filter(|l| !l.is_empty()),
                    health_path: Some(s(args, "health_path")).filter(|h| !h.is_empty()).unwrap_or_else(|| "/health".into()),
                };
                cfg.render(&data, &self.local_verified())?;
                Action::ServerToml(cfg)
            }
            "download" => {
                let req = DownloadRequest {
                    url: s(args, "url"),
                    sha256: s(args, "sha256").to_ascii_lowercase(),
                    size: args.get("size").and_then(Value::as_u64).unwrap_or(0),
                    dest: s(args, "dest"),
                    name: s(args, "name"),
                    licence: s(args, "licence"),
                    extract: args.get("extract").and_then(Value::as_bool).unwrap_or(false),
                };
                req.validate(&data)?;
                Action::Download(req)
            }
            "benchmark" => Action::Bench(BenchRun::new(&data, &self.local_verified(), &s(args, "exe"), &s(args, "gguf"), &list(args, "extra"))?),
            "cache_check" => {
                let port = args.get("port").and_then(Value::as_u64).and_then(|p| u16::try_from(p).ok()).ok_or("port is required")?;
                let prompt = s(args, "prompt");
                if prompt.len() < 1000 {
                    return Err("prompt must be a long prompt (about 20k tokens)".into());
                }
                Action::CacheCheck(CacheRun { port, key: s(args, "key"), model: s(args, "model"), prompt })
            }
            other => return Err(format!("unknown action {other:?}: detect_hardware, server_toml, download, benchmark, cache_check")),
        };
        let why = ls::clean(&s(args, "why"), 200);
        if why.is_empty() {
            return Err("why is required: one line the user reads before approving".into());
        }
        let title = match &action {
            Action::Download(r) => format!("Download local-ai/{}?", r.dest.replace('\\', "/")),
            Action::Bench(_) => "Run a GPU benchmark?".into(),
            Action::CacheCheck(_) => "Run a GPU cache check?".into(),
            Action::ServerToml(_) => "Write the local server's config (server.toml)?".into(),
        };
        let details = action.describe(&data, &self.local_verified());
        let ws = self.ws_of(key);
        let id = format!("la{}-{:04x}", (now() * 1000.0) as u64, rand::random::<u16>());
        let need_id = self.need_add(Need {
            workspace: ws.clone(),
            kind: "local_ai".into(),
            tldr: format!("{} asks: {title}", ls::SETUP_THREAD),
            title,
            details,
            why,
            minutes: 1,
            priority: "today".into(),
            source: key.into(),
            ref_id: id.clone(),
            ..Default::default()
        });
        let (tx, rx) = oneshot::channel();
        PENDING.lock().unwrap().insert(id.clone(), Pending { owner: data.clone(), action, need_id: need_id.clone(), tx });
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
        // Closing the card any other way (dismiss, "done", phone) is a Deny.
        let closed = async {
            loop {
                tokio::time::sleep(Duration::from_millis(300)).await;
                if self.need_get(&need_id).is_none_or(|n| n.status != "open") {
                    return;
                }
            }
        };
        let approved = tokio::select! {
            biased;
            r = tokio::time::timeout(wait, rx) => match r {
                Ok(Ok(Some(a))) => a,
                Ok(Ok(None)) => return Err("the user denied this; nothing was downloaded or run. Don't ask again the same way".into()),
                Ok(Err(_)) => return Err("the request was cancelled; nothing was downloaded or run".into()),
                Err(_) => return Err("the user didn't answer in time; nothing was downloaded or run".into()),
            },
            _ = closed => return Err("the user closed the card without approving; nothing was downloaded or run".into()),
        };
        let verified = self.local_verified();
        let result = match approved.action() {
            Action::Download(_) => match tokio::task::spawn_blocking(move || ls::download(&approved, &data, DOWNLOAD_TIMEOUT)).await.map_err(|e| e.to_string())? {
                Ok((p, rec)) => {
                    let mut st = self.store.lock().unwrap();
                    st.local_verified.extend(rec);
                    st.save();
                    Ok(format!("downloaded and SHA-256 verified: {}", p.display()))
                }
                Err(e) => Err(e),
            },
            Action::Bench(_) => tokio::task::spawn_blocking(move || ls::benchmark(&approved, &data, &verified)).await.map_err(|e| e.to_string())?.map(|b| json!(b).to_string()),
            Action::CacheCheck(_) => ls::cache_check(&approved).await.map(|c| json!(c).to_string()),
            Action::ServerToml(_) => ls::write_server_toml(&approved, &data, &verified).map(|(p, sha)| {
                let mut st = self.store.lock().unwrap();
                st.local_server_toml_sha = sha;
                st.save();
                format!("wrote {}. {}", p.display(), ls::RESTART_TO_USE)
            }),
        };
        self.touch();
        result
    }

    /// The app's record of the local AI files it downloaded and hash-checked (for the
    /// supervisor: `local_setup::verified_hash(&app.local_verified(), exe)`).
    pub fn local_verified(&self) -> ls::Verified {
        self.store.lock().unwrap().local_verified.clone()
    }

    /// The window's Approve / Deny on a local AI card (handle_ipc op "local_ai_req" only, never HTTP).
    pub fn local_ai_user(&self, seal: &crate::WindowSeal, action: &str, v: &Value) -> Result<(), String> {
        if !matches!(action, "approve" | "deny") {
            return Err(format!("unknown local_ai_req action {action}"));
        }
        let id = s(v, "id");
        let p = {
            let mut m = PENDING.lock().unwrap();
            let rid = m.iter().find(|(k, p)| **k == id || (p.need_id == id && p.owner == self.paths.data_dir)).map(|(k, _)| k.clone()).ok_or("that request is no longer waiting")?;
            m.remove(&rid).ok_or("that request is no longer waiting")?
        };
        let (decision, status) = if action == "approve" { (Some(Approved::by_window(seal, p.action)), "done") } else { (None, "dismissed") };
        // Decide first, then close the card: the waiting call checks the decision before the card.
        let sent = p.tx.send(decision).map_err(|_| "the agent stopped waiting".to_string());
        self.close_need(&p.need_id, status, "user", if action == "approve" { "approved" } else { "denied" });
        sent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local_setup::tests::{fake_runtime, file_server, hex, scratch};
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

    /// An app with the setup thread created and recorded as "Set up for me" does (without
    /// its first turn, which would end at once on the missing CLI and close its cards).
    fn setup_app(tag: &str) -> Arc<App> {
        let app = app(tag);
        app.setup_thread_create(&app.workspace()).unwrap();
        app
    }

    /// "Set up for me" arrives on the window's thread, which has no tokio runtime. Starting the
    /// setup thread's turn spawns tasks; done there directly it panicked inside the WebView2
    /// callback and aborted the whole app (0xc0000409). It must start the turn and not panic.
    #[test]
    fn set_up_for_me_from_the_window_thread_starts_the_turn_without_panicking() {
        let app = app("ipc-start");
        let a = app.clone();
        let r = std::thread::spawn(move || crate::handle_ipc(&a, r#"{"op":"local_setup_start"}"#)).join();
        assert!(r.is_ok(), "the IPC op panicked on a thread without a runtime");
        let started = (0..500).any(|_| {
            let p = app.store.lock().unwrap().get(ls::SETUP_THREAD).map(|t| t.last_prompt.clone()).unwrap_or_default();
            p.contains("local AI setup thread") || { std::thread::sleep(Duration::from_millis(10)); false }
        });
        assert!(started, "the setup thread never got its brief");
    }

    /// Any window op runs inside the app's runtime, even one that spawns on the window's
    /// own thread (which has no runtime).
    #[test]
    fn a_window_op_that_spawns_inline_runs_in_the_app_runtime() {
        let app = app("ipc-inline");
        let r = std::thread::spawn(move || crate::handle_ipc(&app, r#"{"op":"test_spawn_inline"}"#)).join();
        assert!(r.is_ok(), "an inline spawn panicked: the op ran outside the app's runtime");
    }

    /// A panic in any window op is caught at the WebView boundary, never unwound into it.
    #[test]
    fn a_panicking_window_op_is_caught() {
        assert_eq!(crate::no_unwind(|| panic!("boom")), Err("boom".to_string()));
        assert_eq!(crate::no_unwind(|| ()), Ok(()));
    }

    /// A fake runtime downloaded the real way and recorded in the app's store.
    fn fake_rt(app: &App, name: &str) -> String {
        let mut v = ls::Verified::new();
        let rel = fake_runtime(&app.paths.data_dir, name, &mut v);
        app.store.lock().unwrap().local_verified.extend(v);
        rel
    }

    fn card(app: &App) -> Option<Need> {
        app.store.lock().unwrap().needs.iter().find(|n| n.kind == "local_ai" && n.status == "open").cloned()
    }

    async fn wait_card(app: &App) -> Need {
        for _ in 0..200 {
            if let Some(n) = card(app) {
                return n;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no approval card");
    }

    /// Nothing is fetched until the window approves; a deny, a timeout or closing the card
    /// fetches nothing; an approve downloads and verifies.
    #[tokio::test]
    async fn downloads_wait_for_the_windows_approve() {
        let app = setup_app("gate");
        let body = b"setup gate fixture bytes".to_vec();
        let (port, hits) = file_server(body.clone());
        let args = |dest: &str| json!({"action": "download", "url": format!("http://127.0.0.1:{port}/dl/m.gguf"), "sha256": hex(&body), "size": body.len(), "dest": dest, "why": "the model", "name": "x\nfrom https://fake"});

        // Deny.
        let (a, d) = (app.clone(), args("models/d.gguf"));
        let t = tokio::spawn(async move { a.local_ai_request_with(ls::SETUP_THREAD, &d, Duration::from_secs(20)).await });
        let n = wait_card(&app).await;
        assert!(!n.details.contains("x\nfrom"), "agent text is one line: {}", n.details);
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 0, "fetched before the user answered");
        app.local_ai_user(&crate::test_seal(), "deny", &json!({"id": n.id})).unwrap();
        assert!(t.await.unwrap().unwrap_err().contains("denied"));

        // Closing the card some other way: denied promptly, not after the wait.
        let (a, d) = (app.clone(), args("models/c.gguf"));
        let t = tokio::spawn(async move { a.local_ai_request_with(ls::SETUP_THREAD, &d, Duration::from_secs(60)).await });
        let n = wait_card(&app).await;
        app.close_need(&n.id, "dismissed", "user", "");
        let r = tokio::time::timeout(Duration::from_secs(5), t).await.expect("closing the card must deny promptly").unwrap();
        assert!(r.unwrap_err().contains("closed the card"));

        // No answer: times out.
        assert!(app.local_ai_request_with(ls::SETUP_THREAD, &args("models/t.gguf"), Duration::from_millis(200)).await.unwrap_err().contains("in time"));
        assert_eq!(hits.load(Ordering::SeqCst), 0);

        // Approve.
        let (a, ok) = (app.clone(), args("models/a.gguf"));
        let t = tokio::spawn(async move { a.local_ai_request_with(ls::SETUP_THREAD, &ok, Duration::from_secs(20)).await });
        let n = wait_card(&app).await;
        assert!(app.local_ai_user(&crate::test_seal(), "maybe", &json!({"id": n.id})).is_err());
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        app.local_ai_user(&crate::test_seal(), "approve", &json!({"id": n.id})).unwrap();
        let r = t.await.unwrap().unwrap();
        assert!(r.contains("SHA-256 verified"), "{r}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(std::fs::read(ls::local_dir(&app.paths.data_dir).join("models/a.gguf")).unwrap(), body);
    }

    /// The benchmark card names the exact exe, model and args, and the run is that one.
    #[tokio::test]
    async fn the_gpu_card_shows_exactly_what_runs() {
        let app = setup_app("gpu");
        let data = app.paths.data_dir.clone();
        let exe = fake_rt(&app, "llama-bench.cmd");
        std::fs::create_dir_all(ls::local_dir(&data).join("models")).unwrap();
        std::fs::write(ls::local_dir(&data).join("models/m.gguf"), b"x").unwrap();
        let args = json!({"action": "benchmark", "exe": exe, "gguf": "models/m.gguf", "extra": ["-ngl", "99"], "minutes": 1, "why": "speed"});
        let a = app.clone();
        let t = tokio::spawn(async move { a.local_ai_request_with(ls::SETUP_THREAD, &args, Duration::from_secs(20)).await });
        tokio::time::sleep(Duration::from_millis(100)).await;
        if t.is_finished() {
            panic!("ended before a card: {:?}", t.await.unwrap());
        }
        let n = wait_card(&app).await;
        let run = BenchRun::new(&data, &app.local_verified(), &exe, "models/m.gguf", &["-ngl".into(), "99".into()]).unwrap();
        assert_eq!(n.details, Action::Bench(run.clone()).describe(&data, &app.local_verified()));
        for part in [run.exe.to_string_lossy().as_ref(), run.gguf.to_string_lossy().as_ref(), &run.args.join(" "), "at most 20 min"] {
            assert!(n.details.contains(part), "card lacks {part}: {}", n.details);
        }
        app.local_ai_user(&crate::test_seal(), "approve", &json!({"id": n.id})).unwrap();
        assert!(t.await.unwrap().unwrap().contains("420.5"));
        // An unverified exe never gets a card.
        let bad = json!({"action": "benchmark", "exe": "bin/x/llama-bench.exe", "gguf": "models/m.gguf", "why": "x"});
        assert!(app.local_ai_request_with(ls::SETUP_THREAD, &bad, Duration::from_secs(1)).await.is_err());
        assert!(card(&app).is_none());
    }

    /// Only the thread "Set up for me" started may ask: another session, or another thread
    /// that took the name, is refused at once, with no card.
    #[tokio::test]
    async fn only_the_recorded_setup_thread_may_ask() {
        let args = json!({"action": "download", "url": "https://huggingface.co/x/m.gguf", "sha256": "a".repeat(64), "size": 1, "dest": "models/m.gguf", "why": "x"});
        let fast = Duration::from_secs(30);
        // Named local-setup, but not started by the button.
        let app = app("idgate");
        app.create_thread(&app.workspace(), ls::SETUP_THREAD, None, Some("plan"), None, None).unwrap();
        let t0 = std::time::Instant::now();
        let e = app.local_ai_request_with(ls::SETUP_THREAD, &args, fast).await.unwrap_err();
        assert!(e.contains("only") && t0.elapsed() < Duration::from_secs(2), "{e}");
        assert!(card(&app).is_none());
        // The real one: another session is still refused.
        let app = setup_app("idgate2");
        let e = app.local_ai_request_with("other", &args, fast).await.unwrap_err();
        assert!(e.contains("only"), "{e}");
        assert!(card(&app).is_none());
        // The recorded thread is deleted and someone else takes the name: refused.
        app.delete_thread(ls::SETUP_THREAD).unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        app.create_thread(&app.workspace(), ls::SETUP_THREAD, None, Some("plan"), None, None).unwrap();
        let e = app.local_ai_request_with(ls::SETUP_THREAD, &args, fast).await.unwrap_err();
        assert!(e.contains("only"), "{e}");
        assert!(card(&app).is_none());
    }

    #[tokio::test]
    async fn server_toml_waits_for_approval_and_bad_requests_get_no_card() {
        let app = setup_app("toml");
        let exe = fake_rt(&app, "llama-server.cmd");
        let toml = ls::local_dir(&app.paths.data_dir).join("server.toml");
        // server.toml waits for the window's Approve too, and the card shows the file.
        let a = app.clone();
        let t = tokio::spawn(async move {
            a.local_ai_request_with(ls::SETUP_THREAD, &json!({"action": "server_toml", "exe": exe, "args": ["-m", "models/x.gguf"], "games": ["g.exe"], "why": "start it"}), Duration::from_secs(20)).await
        });
        let n = wait_card(&app).await;
        assert!(n.details.contains("llama-server.cmd") && n.details.contains("-m") && n.details.contains("lock_dir"), "{}", n.details);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(!toml.exists(), "written before the user approved");
        app.local_ai_user(&crate::test_seal(), "approve", &json!({"id": n.id})).unwrap();
        assert!(t.await.unwrap().unwrap().contains("server.toml"));
        assert!(toml.exists());
        // The approved file's hash is recorded; an edited file fails the launch check.
        let sha = app.store.lock().unwrap().local_server_toml_sha.clone();
        assert_eq!(sha, ls::sha256_file(&toml).unwrap());
        let bytes = std::fs::read(&toml).unwrap();
        let cfg = crate::local_supervisor::parse_server_toml(std::str::from_utf8(&bytes).unwrap()).unwrap();
        app.local_server_check(&bytes, &cfg).unwrap();
        let edited = [bytes.as_slice(), b"# edited\n"].concat();
        assert!(app.local_server_check(&edited, &cfg).unwrap_err().contains("approved"));
        // Invalid ones never get a card.
        assert!(app.local_ai_request_with(ls::SETUP_THREAD, &json!({"action": "server_toml", "exe": "../x.exe", "why": "x"}), Duration::from_secs(1)).await.is_err());
        let bad = json!({"action": "download", "url": "https://evil.example/m", "sha256": "a".repeat(64), "size": 1, "dest": "models/m", "why": "x"});
        assert!(app.local_ai_request_with(ls::SETUP_THREAD, &bad, Duration::from_secs(1)).await.is_err());
        assert!(card(&app).is_none());
    }

    /// The setup thread runs in manual mode with an exclusive read-only tool list (no shell,
    /// no edit tool at all) plus a deny list, so neither the data dir nor a separate config
    /// dir (settings.json, vault.json) can be edited by it. Other threads get neither. The
    /// turn launch passes both.
    #[test]
    fn the_setup_thread_gets_web_only_tools_and_manual_mode() {
        // A real install: config (%APPDATA%) and data (%LOCALAPPDATA%) are different folders.
        let root = scratch("split");
        let (cfg, data) = (root.join("cfg"), root.join("data"));
        let ws = root.join("ws");
        for d in [&cfg, &data, &ws] {
            std::fs::create_dir_all(d).unwrap();
        }
        let wss = ws.to_string_lossy().to_string();
        std::fs::write(data.join("state.json"), json!({"workspace": wss, "open_workspaces": [wss]}).to_string()).unwrap();
        let app = App::new(crate::config::Paths { config_dir: cfg.clone(), data_dir: data.clone() }, "t".repeat(40));
        app.setup_thread_create(&app.workspace()).unwrap();
        let row = app.store.lock().unwrap().get(ls::SETUP_THREAD).unwrap().clone();
        assert_eq!(row.permission, "manual");
        // No role, a hand-off (read-only) turn, and every role: the tools are exactly the web
        // allowlist, and the deny list is the role's plus the setup rules, each once.
        let mut cases = vec![crate::roles::turn_tools(None, false), crate::roles::turn_tools(None, true)];
        for r in &crate::roles::ROLES {
            cases.push(crate::roles::turn_tools(Some(r), false));
            cases.push(crate::roles::turn_tools(Some(r), true));
        }
        for (role_tools, role_deny) in cases {
            let (tools, deny) = app.setup_turn_tools(ls::SETUP_THREAD, (role_tools.clone(), role_deny.clone()));
            let tools = tools.unwrap();
            let tools: Vec<&str> = tools.split(',').collect();
            assert_eq!(tools, ["WebFetch", "WebSearch"], "role tools {role_tools:?}");
            for banned in ["Read", "Glob", "Grep", "Bash", "PowerShell", "Monitor", "Edit", "Write", "MultiEdit", "NotebookEdit", "Task", "Agent"] {
                assert!(!tools.contains(&banned), "{banned} must not be on the setup thread's tool list");
            }
            for d in role_deny.iter().map(String::as_str).chain(["Bash", "PowerShell", "Monitor", "Edit"]) {
                assert_eq!(deny.iter().filter(|x| *x == d).count(), 1, "{d} once in {deny:?}");
            }
            assert_eq!(deny[..role_deny.len()], role_deny[..], "the role's rules are kept");
            // Nothing depends on where the folders are: no path rule to miss the config dir.
            assert!(deny.iter().all(|r| !r.contains('(')), "{deny:?}");
        }
        // Another thread keeps its role's lists as they are.
        app.create_thread(&app.workspace(), "other", None, Some("plan"), None, None).unwrap();
        let docs = crate::roles::turn_tools(Some(crate::roles::lookup("docs").unwrap()), false);
        assert_eq!(app.setup_turn_tools("other", docs.clone()), docs);
        assert_eq!(app.setup_turn_tools("other", (None, vec![])), (None, vec![]));
        let src = include_str!("../app.rs").replace("\r\n", "\n");
        assert!(src.contains("let (tools, disallowed) = self.setup_turn_tools(name, crate::roles::turn_tools("), "the thread turn launch must pass the setup tool lists");
        assert!(src.contains("\n            tools,\n            disallowed,\n"), "the thread turn launch must use them");
        assert!(src.contains("SessionPolicy::private(self.permission_for(&pre), self.strict_mcp_for(name), None)"), "the thread turn launch passes strict_mcp_for");
        assert!(app.strict_mcp_for(ls::SETUP_THREAD) && !app.strict_mcp_for("other"), "the setup thread loads only the app's MCP server");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// The setup thread's permission cards never offer "Always allow", an "Always" answer
    /// (from a client) acts once and isn't kept, and a stored one (an older state.json, or
    /// one written while the app was closed) is ignored: the manual pin can't be lifted.
    #[tokio::test]
    async fn the_setup_threads_cards_have_no_always_allow() {
        let app = setup_app("always");
        app.store.lock().unwrap().get_mut(ls::SETUP_THREAD).unwrap().always_allow.push("WebFetch".into());
        let (a2, input) = (app.clone(), json!({"url": "https://example.invalid/"}));
        let h = tokio::spawn(async move { a2.approve(ls::SETUP_THREAD, "WebFetch", input).await });
        let mut id = None;
        for _ in 0..1000 {
            id = app.questions.lock().unwrap().iter().find(|(_, q)| q.key == ls::SETUP_THREAD).map(|(id, _)| id.clone());
            if id.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let card = app.hub.history(ls::SETUP_THREAD, 50).into_iter().rev().find(|e| e["kind"] == "question").expect("a question event");
        let labels: Vec<String> = card.pointer("/questions/0/options").and_then(Value::as_array).unwrap()
            .iter().filter_map(|o| o["label"].as_str().map(str::to_string)).collect();
        assert!(!labels.iter().any(|l| l.starts_with("Always")), "{labels:?}");
        app.answer(&id.expect("a card"), json!([{"selected": ["Always allow WebFetch"]}])).unwrap();
        assert_eq!(h.await.unwrap()["behavior"], "allow");
        assert_eq!(app.store.lock().unwrap().get(ls::SETUP_THREAD).unwrap().always_allow, ["WebFetch"], "nothing new kept");
    }

    /// An app with a verified fake llama-server (a .cmd that runs this test binary's fake
    /// server role) and a server.toml written through the approval path, plus a supervisor
    /// for it with a fake GPU probe and a scratch lock dir. Returns (app, supervisor, exe, toml, lock).
    fn approved_server(tag: &str) -> (Arc<App>, Arc<crate::local_supervisor::Supervisor>, std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        use crate::local_supervisor::{self as sup, tests as st};
        let app = app(tag);
        let data = app.paths.data_dir.clone();
        let exe = ls::local_dir(&data).join("bin").join("b1").join("llama-server.cmd");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        let me = std::env::current_exe().unwrap();
        let args: Vec<String> = st::self_args("server").iter().map(|a| format!("\"{a}\"")).collect();
        std::fs::write(&exe, format!("@\"{}\" {}\r\n", me.display(), args.join(" "))).unwrap();
        // A DLL beside it, as an unzipped runtime has.
        std::fs::write(exe.with_file_name("ggml.dll"), b"fake dll bytes").unwrap();
        // As a download would record them (the download path itself is tested in local_setup).
        for f in [exe.clone(), exe.with_file_name("ggml.dll")] {
            app.store.lock().unwrap().local_verified.insert(ls::path_key(&f), ls::sha256_file(&f).unwrap());
        }
        let lock = st::tmp(&format!("{tag}-lock"));
        let cfg = ServerToml {
            exe: "bin/b1/llama-server.cmd".into(),
            args: vec!["-c".into(), "4096".into()],
            idle_unload_s: 600,
            games: vec![],
            lock_dir: Some(lock.to_string_lossy().into_owned()),
            health_path: "/health".into(),
        };
        let (toml, sha) = ls::write_server_toml(&Approved::by_window(&crate::test_seal(), Action::ServerToml(cfg)), &data, &app.local_verified()).unwrap();
        app.store.lock().unwrap().local_server_toml_sha = sha;
        let parsed = sup::load_config(&data).unwrap().unwrap();
        let s = sup::Supervisor::new(&data, parsed, st::fast(), Box::new(st::FakeProbe::default()), None);
        (app, s, exe, toml, lock)
    }

    /// The local server starts only from the server.toml the user approved naming the exe
    /// the app verified: an edited or unapproved file, or a swapped or unverified exe, is
    /// refused with a message the turn shows, and nothing starts. A restart is gated the same.
    #[tokio::test]
    async fn the_local_server_starts_only_from_the_approved_toml_and_the_verified_exe() {
        let (app, sup, exe, toml, lock) = approved_server("srvgate");
        let gate = |b: &[u8], c: &crate::local_supervisor::ServerConfig| app.local_server_check(b, c);
        let refused = |e: Result<(crate::local_supervisor::Endpoint, crate::local_supervisor::Busy), String>, want: &str| {
            let e = e.err().unwrap_or_else(|| panic!("started despite: {want}"));
            assert!(e.starts_with("the local server wasn't started") && e.contains(want), "want {want:?}: {e}");
            assert_eq!(sup.server_pid(), None);
        };
        let (toml_ok, exe_ok) = (std::fs::read(&toml).unwrap(), std::fs::read(&exe).unwrap());
        let sha_ok = app.store.lock().unwrap().local_server_toml_sha.clone();
        let rec = ls::path_key(&exe);
        let hash_ok = app.store.lock().unwrap().local_verified[&rec].clone();

        // An edited server.toml (it still parses the same).
        std::fs::write(&toml, [toml_ok.as_slice(), b"# edited\n"].concat()).unwrap();
        refused(sup.begin(&gate).await, "approved");
        std::fs::write(&toml, &toml_ok).unwrap();
        // Nothing approved.
        app.store.lock().unwrap().local_server_toml_sha.clear();
        refused(sup.begin(&gate).await, "approved");
        app.store.lock().unwrap().local_server_toml_sha = sha_ok.clone();
        // A swapped exe.
        std::fs::write(&exe, b"@echo swapped\r\n").unwrap();
        refused(sup.begin(&gate).await, "changed since");
        std::fs::write(&exe, &exe_ok).unwrap();
        // An exe the app never verified.
        app.store.lock().unwrap().local_verified.remove(&rec);
        refused(sup.begin(&gate).await, "hash-checked");
        app.store.lock().unwrap().local_verified.insert(rec.clone(), hash_ok);
        assert!(!lock.join("pc-gpu.lock").exists() && sup.gpu().lease().is_none(), "a refused start took the GPU lease");

        // The approved file and the verified runtime: it starts. While it runs, the exe and
        // the DLL beside it can't be changed; once it's unloaded they can.
        let dll = exe.with_file_name("ggml.dll");
        let writable = |p: &std::path::Path| std::fs::OpenOptions::new().append(true).open(p).is_ok();
        let (ep, busy) = sup.begin(&gate).await.unwrap();
        assert!(ep.url.starts_with("http://127.0.0.1:"));
        assert!(!writable(&exe) && !writable(&dll), "the runtime must stay pinned while the server runs");
        drop(busy);
        sup.shutdown().await;
        assert!(writable(&exe) && writable(&dll), "unloading releases the pins");
        let (_ep, busy) = sup.begin(&gate).await.unwrap();
        drop(busy);

        // Restarts after a crash are gated too: an edited file, then a swapped exe.
        crate::local_supervisor::tests::kill_pid(sup.server_pid().unwrap());
        std::fs::write(&toml, [toml_ok.as_slice(), b"# edited\n"].concat()).unwrap();
        refused(sup.begin(&gate).await, "approved");
        std::fs::write(&toml, &toml_ok).unwrap();
        let (_ep, busy) = sup.begin(&gate).await.unwrap();
        drop(busy);
        crate::local_supervisor::tests::kill_pid(sup.server_pid().unwrap());
        // The dead server's runtime stays pinned until the supervisor notices it died.
        assert!(std::fs::OpenOptions::new().append(true).open(&exe).is_err());
        sup.tick().await;
        std::fs::write(&exe, b"@echo swapped\r\n").unwrap();
        refused(sup.begin(&gate).await, "changed since");
        std::fs::write(&exe, &exe_ok).unwrap();
        let _ok = sup.begin(&gate).await.unwrap();
        sup.shutdown().await;
        let _ = std::fs::remove_dir_all(&lock);

        // The turn launch passes this check to the supervisor.
        let src = include_str!("../app.rs").replace("\r\n", "\n");
        assert!(
            src.contains("sup.begin_held(on_pause, &|toml: &[u8], cfg: &crate::local_supervisor::ServerConfig| self.local_server_check(toml, cfg))"),
            "local turns must start the server through local_server_check"
        );
    }

    /// The whole runtime folder is checked, not just the exe: a swapped or an added DLL, a
    /// junction for the exe's folder (pointing at an identical copy) or a junction inside it
    /// is refused, and nothing starts.
    #[tokio::test]
    async fn the_runtime_folder_is_checked_whole_and_links_are_refused() {
        use crate::local_setup::tests::junction;
        let (app, sup, exe, _toml, lock) = approved_server("srvdll");
        let gate = |b: &[u8], c: &crate::local_supervisor::ServerConfig| app.local_server_check(b, c);
        let refused = |e: Result<(crate::local_supervisor::Endpoint, crate::local_supervisor::Busy), String>, want: &str| {
            let e = e.err().unwrap_or_else(|| panic!("started despite: {want}"));
            assert!(e.starts_with("the local server wasn't started") && e.contains(want), "want {want:?}: {e}");
            assert_eq!(sup.server_pid(), None);
        };
        let dir = exe.parent().unwrap().to_path_buf();
        let dll = dir.join("ggml.dll");
        let dll_ok = std::fs::read(&dll).unwrap();
        // A swapped DLL.
        std::fs::write(&dll, b"planted code").unwrap();
        refused(sup.begin(&gate).await, "changed since");
        std::fs::write(&dll, &dll_ok).unwrap();
        // An added DLL the app never downloaded.
        let extra = dir.join("version.dll");
        std::fs::write(&extra, b"planted code").unwrap();
        refused(sup.begin(&gate).await, "wasn't downloaded");
        std::fs::remove_file(&extra).unwrap();
        // The exe's folder is a junction to an identical copy inside local-ai/ (the same
        // bytes, so every hash still matches).
        let local = ls::local_dir(&app.paths.data_dir);
        let copy = local.join("copy");
        std::fs::create_dir_all(&copy).unwrap();
        for f in [&exe, &dll] {
            std::fs::copy(f, copy.join(f.file_name().unwrap())).unwrap();
        }
        let moved = local.join("bin").join("b1-real");
        std::fs::rename(&dir, &moved).unwrap();
        junction(&dir, &copy);
        refused(sup.begin(&gate).await, "link or junction");
        std::fs::remove_dir(&dir).unwrap();
        std::fs::rename(&moved, &dir).unwrap();
        // A junction inside the folder.
        junction(&dir.join("sub"), &copy);
        refused(sup.begin(&gate).await, "link or junction");
        std::fs::remove_dir(dir.join("sub")).unwrap();
        // Back as verified: it starts.
        let _ok = sup.begin(&gate).await.unwrap();
        sup.shutdown().await;
        let _ = std::fs::remove_dir_all(&lock);
    }

    /// A DLL planted beside the runtime is never used: planted while the server runs, the
    /// next turn stops the server and refuses; planted during a start (after the check),
    /// the server is killed once it's up and the start refused; while it's there, nothing
    /// starts. The server runs in its runtime folder, not the app's.
    #[tokio::test]
    async fn a_file_planted_beside_the_runtime_stops_the_server() {
        let (app, sup, exe, _toml, lock) = approved_server("srvplant");
        let gate = |b: &[u8], c: &crate::local_supervisor::ServerConfig| app.local_server_check(b, c);
        let dir = exe.parent().unwrap().to_path_buf();
        let planted = dir.join("version.dll");
        let gone = |pid: u32| (0..200).any(|_| !crate::local_gpu::pid_alive(pid) || { std::thread::sleep(Duration::from_millis(20)); false });

        let (_ep, busy) = sup.begin(&gate).await.unwrap();
        drop(busy);
        let log = std::fs::read_to_string(ls::local_dir(&app.paths.data_dir).join("server.log")).unwrap().to_lowercase();
        assert!(log.contains(&format!("cwd {}", dir.display()).to_lowercase()), "the server's working folder: {log}");
        let pid = sup.server_pid().unwrap();
        std::fs::write(&planted, b"planted code").unwrap();
        let e = sup.begin(&gate).await.err().expect("a turn used the server after a DLL was planted");
        assert!(e.contains("was stopped") && e.contains("appeared"), "{e}");
        assert_eq!(sup.server_pid(), None);
        assert!(gone(pid), "the server must be killed");
        let e = sup.begin(&gate).await.err().expect("started with a planted DLL");
        assert!(e.contains("wasn't downloaded"), "{e}");
        std::fs::remove_file(&planted).unwrap();

        // Planted after the launch's check: it's caught once the server is up. Handles on the
        // fake server and its child are opened as soon as it logs their pids, so their exit
        // can be waited on (up to 10 s each, since end_job already waits) once the refused start returns.
        let log_path = ls::local_dir(&app.paths.data_dir).join("server.log");
        std::fs::remove_file(&log_path).unwrap();
        let watcher = std::thread::spawn(move || {
            use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
            let end = std::time::Instant::now() + Duration::from_secs(30);
            loop {
                let log = std::fs::read_to_string(&log_path).unwrap_or_default();
                let pids: Vec<u32> = log.split_once("pids ").map(|(_, r)| r.split_whitespace().take(2).filter_map(|p| p.parse().ok()).collect()).unwrap_or_default();
                if pids.len() == 2 {
                    // SAFETY: opening handles we close after checking them.
                    return pids.iter().map(|&p| unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, p) } as usize).collect::<Vec<usize>>();
                }
                assert!(std::time::Instant::now() < end, "no pids line: {log}");
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let calls = std::sync::atomic::AtomicUsize::new(0);
        let late = |b: &[u8], c: &crate::local_supervisor::ServerConfig| {
            let r = gate(b, c);
            if calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 1 {
                std::fs::write(&planted, b"planted code").unwrap();
            }
            r
        };
        let e = sup.begin(&late).await.err().expect("started with a DLL planted during the start");
        assert!(e.contains("wasn't started") && e.contains("appeared"), "{e}");
        assert_eq!(sup.server_pid(), None);
        // The server and its own child exit when the start is refused (within 10 s, checked per handle).
        let exited: Vec<bool> = watcher
            .join()
            .unwrap()
            .into_iter()
            .map(|h| {
                use windows_sys::Win32::{Foundation::CloseHandle, System::Threading::WaitForSingleObject};
                assert_ne!(h, 0, "couldn't open the fake server's process");
                // SAFETY: a handle the watcher opened; closed here.
                unsafe {
                    // Bounded wait: under load the exit can land a moment after the refusal.
                    let done = WaitForSingleObject(h as _, 10_000) == 0;
                    CloseHandle(h as _);
                    done
                }
            })
            .collect();
        assert_eq!(exited, [true, true], "the killed server and its child must have exited when the start is refused");
        assert!(sup.gpu().lease().is_none());
        std::fs::remove_file(&planted).unwrap();
        let _ok = sup.begin(&gate).await.unwrap();
        sup.shutdown().await;
        let _ = std::fs::remove_dir_all(&lock);
    }

    #[tokio::test]
    async fn set_up_for_me_spawns_the_setup_thread_on_claude() {
        let app = app("start");
        app.local_setup_start(&crate::test_seal()).unwrap();
        assert!(app.is_setup_thread(ls::SETUP_THREAD));
        let t = app.store.lock().unwrap().get(ls::SETUP_THREAD).unwrap().clone();
        assert_ne!(t.backend, "local");
        assert!(app.local_setup_start(&crate::test_seal()).is_err(), "only one setup thread");
    }

    /// An MCP tools/call through `crate::mcp::handle`: (isError, text).
    async fn mcp_call(app: &Arc<App>, key: &str, name: &str, args: Value) -> (bool, String) {
        let msg = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": name, "arguments": args}});
        let r = crate::mcp::handle(app, key, &msg).await.unwrap();
        (r["result"]["isError"].as_bool().unwrap(), r["result"]["content"][0]["text"].as_str().unwrap().to_string())
    }

    /// The setup thread reaches local_ai_request over MCP, and its download still waits for
    /// the window's Approve; it gets no other orchestrator-only tool.
    #[tokio::test]
    async fn mcp_lets_the_setup_thread_call_local_ai_request() {
        let app = setup_app("mcpok");
        let body = b"mcp gate fixture bytes".to_vec();
        let (port, hits) = file_server(body.clone());
        let args = json!({"action": "download", "url": format!("http://127.0.0.1:{port}/dl/m.gguf"), "sha256": hex(&body), "size": body.len(), "dest": "models/m.gguf", "why": "the model", "name": "x"});
        let a = app.clone();
        let t = tokio::spawn(async move { mcp_call(&a, ls::SETUP_THREAD, "local_ai_request", args).await });
        let n = wait_card(&app).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(hits.load(Ordering::SeqCst), 0, "fetched before the user approved");
        app.local_ai_user(&crate::test_seal(), "approve", &json!({"id": n.id})).unwrap();
        let (err, text) = tokio::time::timeout(Duration::from_secs(20), t).await.unwrap().unwrap();
        assert!(!err && text.contains("SHA-256 verified"), "{text}");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // The gate is for that one tool: the setup thread isn't let into orchestrator tools.
        let (err, text) = mcp_call(&app, ls::SETUP_THREAD, "list_threads", json!({})).await;
        assert!(err && text.contains("only available to the orchestrator"), "{text}");
    }

    /// Every other session is refused at the MCP gate, before the handler: an ordinary
    /// thread, the orchestrator, the Command chat and an unknown key. No card, no fetch.
    #[tokio::test]
    async fn mcp_refuses_local_ai_request_from_any_other_session() {
        let app = setup_app("mcpno");
        app.create_thread(&app.workspace(), "worker", None, Some("plan"), None, None).unwrap();
        let ck = app.command_key();
        assert!(app.is_command(&ck), "fixture: the Command chat's key");
        let (port, hits) = file_server(b"never".to_vec());
        let args = json!({"action": "download", "url": format!("http://127.0.0.1:{port}/dl/m.gguf"), "sha256": "a".repeat(64), "size": 5, "dest": "models/m.gguf", "why": "x"});
        for key in ["worker".to_string(), app.orch_key(), ck, "no-such-session".to_string()] {
            let (err, text) = mcp_call(&app, &key, "local_ai_request", args.clone()).await;
            assert!(err && text.contains("local_ai_request is only available to the local-setup thread"), "{key}: {text}");
        }
        // A thread that took the name after the recorded one was deleted (other creation time).
        app.delete_thread(ls::SETUP_THREAD).unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        app.create_thread(&app.workspace(), ls::SETUP_THREAD, None, Some("plan"), None, None).unwrap();
        let (err, text) = mcp_call(&app, ls::SETUP_THREAD, "local_ai_request", args.clone()).await;
        assert!(err && text.contains("local_ai_request is only available to the local-setup thread"), "recreated: {text}");
        assert!(card(&app).is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }
}
