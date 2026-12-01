//! Supervisor tests. The fake server, fake app and sleeper are this test binary re-run with
//! a filter for `fake_role` (no window, BELOW_NORMAL, every one capped at 60 s). Nothing here
//! starts a real llama-server, touches the GPU, or uses the user's or another app's files.

use super::*;
use crate::local_gpu::{pid_alive, GpuUse, TenantStatus};
use std::io::{Read, Write};
use std::sync::atomic::AtomicBool;

/// The role rides on the command line as an extra libtest filter (it matches no test), so
/// nothing in the shell's env can turn a normal test run into a fake.
const ROLE: &str = "orch-fake-role=";
const FAKE_CAP: Duration = Duration::from_secs(60);

fn self_args(role: &str) -> Vec<String> {
    ["--exact", "local_supervisor::tests::fake_role", "--nocapture", "--test-threads=1"].map(String::from).into_iter().chain([format!("{ROLE}{role}")]).collect()
}

fn fake_cfg(lock_dir: Option<PathBuf>, games: Vec<String>) -> ServerConfig {
    fake_cfg_as("server", lock_dir, games)
}

/// `role`: "server", "server-nokey" (ignores the key), "server-loading" (never healthy),
/// "server-flaky=<dir>" (exits on its first launch, leaving a marker in <dir>).
fn fake_cfg_as(role: &str, lock_dir: Option<PathBuf>, games: Vec<String>) -> ServerConfig {
    ServerConfig { exe: std::env::current_exe().unwrap(), args: self_args(role), idle_unload_s: 600, games, lock_dir, health_path: "/health".into() }
}

fn fast() -> Timings {
    Timings {
        game_poll: Duration::ZERO,
        idle_unload: Duration::from_secs(600),
        heartbeat: Duration::ZERO,
        ttl: Duration::from_secs(120),
        yield_timeout: Duration::from_secs(5),
        health_timeout: Duration::from_secs(20),
        poll: Duration::from_millis(20),
    }
}

#[derive(Clone, Default)]
struct FakeProbe(Arc<Mutex<Vec<GpuUse>>>);
impl GpuProbe for FakeProbe {
    fn sample(&mut self) -> Vec<GpuUse> {
        self.0.lock().unwrap().clone()
    }
    fn processes(&mut self) -> Vec<(u32, String)> {
        Vec::new()
    }
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orch-ls5-{tag}-{}-{}", std::process::id(), new_key()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn hidden(cmd: &mut Command) -> &mut Command {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW | windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS)
}

/// The entry point of every fake process; a no-op in a normal test run.
#[test]
fn fake_role() {
    let role = std::env::args().find_map(|a| a.strip_prefix(ROLE).map(String::from));
    match role.as_deref() {
        Some("sleeper") => std::thread::sleep(FAKE_CAP),
        Some("app") => fake_app(),
        Some(server) if server.starts_with("server") => fake_server(server),
        _ => {}
    }
}

/// A llama-server stand-in: like the real one, /health and /v1/models answer without the
/// key, and /props needs the launch key. It starts a grandchild (to prove the job takes the whole tree), and logs both
/// pids and any inherited variable that should have been filtered out.
fn fake_server(role: &str) {
    if let Some(dir) = role.strip_prefix("server-flaky=") {
        let marker = Path::new(dir).join("first-launch");
        if !marker.exists() {
            std::fs::write(&marker, "x").unwrap();
            std::process::exit(3);
        }
    }
    let port: u16 = std::env::var("LLAMA_ARG_PORT").unwrap().parse().unwrap();
    assert_eq!(std::env::var("LLAMA_ARG_HOST").as_deref(), Ok("127.0.0.1"));
    let key = std::env::var("LLAMA_ARG_API_KEY").unwrap();
    let mut gc = Command::new(std::env::current_exe().unwrap());
    gc.args(self_args("sleeper")).stdout(Stdio::null()).stderr(Stdio::null());
    let gc = hidden(&mut gc).spawn().unwrap();
    // stdout is the supervisor's local-ai/server.log.
    println!("pids {} {}", std::process::id(), gc.id());
    for (k, _) in std::env::vars() {
        let up = k.to_ascii_uppercase();
        if up.starts_with("CARGO") || up.starts_with("RUST") || ["USERNAME", "COMPUTERNAME", "USERDOMAIN"].contains(&up.as_str()) {
            println!("env-leak {k}");
        }
    }
    let l = std::net::TcpListener::bind(("127.0.0.1", port)).unwrap();
    l.set_nonblocking(true).unwrap();
    let end = std::time::Instant::now() + FAKE_CAP;
    while std::time::Instant::now() < end {
        let Ok((mut s, _)) = l.accept() else {
            std::thread::sleep(Duration::from_millis(10));
            continue;
        };
        s.set_nonblocking(false).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let mut buf = [0u8; 2048];
        let n = s.read(&mut buf).unwrap_or(0);
        let req = String::from_utf8_lossy(&buf[..n]);
        let keyed = req.contains(&format!("Authorization: Bearer {key}\r\n")) || role == "server-nokey";
        let ok = if req.starts_with("GET /health ") {
            role != "server-loading"
        } else {
            req.starts_with("GET /v1/models ") || (req.starts_with("GET /props ") && keyed)
        };
        let _ = s.write_all(if ok { b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok" } else { b"HTTP/1.1 401 No\r\nContent-Length: 0\r\n\r\n" });
    }
}

/// The app side of the kill test: take the lease, start the server, report, then wait to be killed.
fn fake_app() {
    let home = PathBuf::from(std::env::var("ORCH_FAKE_HOME").unwrap());
    let lock = PathBuf::from(std::env::var("ORCH_FAKE_LOCK").unwrap());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let sup = Supervisor::new(&home, fake_cfg(Some(lock), vec![]), fast(), Box::new(FakeProbe::default()), None);
        let (ep, _busy) = sup.begin().await.expect("fake app starts the server");
        std::fs::write(home.join("ready"), format!("{} {}", sup.server_pid().unwrap(), ep.url)).unwrap();
        tokio::time::sleep(FAKE_CAP).await;
    });
}

/// A tenant like another GPU app, speaking the file protocol: it applies our mode requests
/// and frees its VRAM in force_off.
struct FakeTenant {
    dir: PathBuf,
    stop: Arc<AtomicBool>,
    frees: bool,
}

impl FakeTenant {
    fn start(lock_dir: &Path, mode: &str, frees: bool) -> FakeTenant {
        let dir = lock_dir.join("tenants");
        std::fs::create_dir_all(&dir).unwrap();
        let t = FakeTenant { dir, stop: Arc::new(AtomicBool::new(false)), frees };
        t.publish(mode);
        let (dir, stop) = (t.dir.clone(), t.stop.clone());
        let me = FakeTenant { dir: dir.clone(), stop: stop.clone(), frees };
        std::thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                if let Ok(text) = std::fs::read_to_string(dir.join("fake.request.json")) {
                    let req: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
                    if let Some(m) = req["mode"].as_str() {
                        if me.mode() != m {
                            me.publish(m);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        t
    }
    fn publish(&self, mode: &str) {
        let vram_mb = if mode == "force_off" && self.frees { 0 } else { 9000 };
        let st = TenantStatus { pid: std::process::id(), mode: mode.into(), vram_mb, pids: vec![] };
        crate::config::write_atomic(&self.dir.join("fake.json"), &serde_json::to_string(&st).unwrap(), Duration::from_secs(2)).unwrap();
    }
    fn mode(&self) -> String {
        let text = std::fs::read_to_string(self.dir.join("fake.json")).unwrap();
        serde_json::from_str::<TenantStatus>(&text).unwrap().mode
    }
    fn wait_mode(&self, want: &str) -> String {
        let end = std::time::Instant::now() + Duration::from_secs(5);
        while self.mode() != want && std::time::Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        self.mode()
    }
}

impl Drop for FakeTenant {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

fn wait_dead(pid: u32) -> bool {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while pid_alive(pid) && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    !pid_alive(pid)
}

/// The fake server's child, from the "pids <server> <child>" line it logs.
fn grandchild(home: &Path) -> u32 {
    let end = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let log = std::fs::read_to_string(home.join("local-ai").join("server.log")).unwrap_or_default();
        if let Some(pid) = log.split_once("pids ").and_then(|(_, r)| r.split_whitespace().nth(1)?.parse().ok()) {
            return pid;
        }
        assert!(std::time::Instant::now() < end, "no pids line in server.log: {log}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn dead_pid() -> u32 {
    let mut c = Command::new(std::env::current_exe().unwrap());
    c.args(["--exact", "no_such_test"]).stdout(Stdio::null()).stderr(Stdio::null());
    let mut c = hidden(&mut c).spawn().unwrap();
    let pid = c.id();
    c.wait().unwrap();
    pid
}

#[test]
fn server_toml_parses_flat_keys_and_refuses_owned_flags() {
    let text = "# written by setup\nexe = 'C:\\llama\\llama-server.exe'\nargs = [\"-m\", \"m.gguf\", \"-np\", \"2\"]  # tuned\nidle_unload_s = 900\ngames = [\"game.exe\"]\nlock_dir = \"D:\\\\locks\"\nfuture_key = 1\n";
    let c = parse_server_toml(text).unwrap();
    assert_eq!(c.exe, PathBuf::from(r"C:\llama\llama-server.exe"));
    assert_eq!(c.args, ["-m", "m.gguf", "-np", "2"]);
    assert_eq!((c.idle_unload_s, c.games.as_slice(), c.lock_dir.as_deref()), (900, &["game.exe".to_string()][..], Some(Path::new(r"D:\locks"))));
    assert_eq!(c.health_path, "/health");
    for bad in ["--host", "--port=9", "--api-key", "--api-key-file"] {
        let e = parse_server_toml(&format!("exe = \"x\"\nargs = [\"{bad}\", \"v\"]")).unwrap_err();
        assert!(e.contains("may not set"), "{bad}: {e}");
    }
    assert!(parse_server_toml("args = []").unwrap_err().contains("no `exe`"));
    assert!(parse_server_toml("exe = 5").is_err());
    assert!(parse_server_toml("exe = \"x\" trailing").is_err());
}

/// Start, health with the per-launch key, reuse while running, idle unload, restart.
#[tokio::test]
async fn starts_hidden_in_a_job_and_unloads_when_idle() {
    let home = tmp("life");
    let mut t = fast();
    t.idle_unload = Duration::from_millis(300);
    let sup = Supervisor::new(&home, fake_cfg(None, vec![]), t, Box::new(FakeProbe::default()), None);
    let (ep, busy) = sup.begin().await.unwrap();
    assert!(ep.url.starts_with("http://127.0.0.1:"));
    let port: u16 = ep.url.rsplit(':').next().unwrap().parse().unwrap();
    assert_eq!(crate::runner::http_status("127.0.0.1", port, "/props", &ep.key).await.unwrap(), 200);
    assert_eq!(crate::runner::http_status("127.0.0.1", port, "/props", "wrong").await.unwrap(), 401);
    assert_eq!(crate::runner::http_status("127.0.0.1", port, "/v1/models", "").await.unwrap(), 200, "public, as on llama-server");
    let log = std::fs::read_to_string(home.join("local-ai").join("server.log")).unwrap();
    assert!(log.contains("pids ") && !log.contains("env-leak"), "the server gets only the allowlisted env: {log}");
    let pid = sup.server_pid().unwrap();
    // SAFETY: read-only query on a handle we open and close.
    let prio = unsafe {
        use windows_sys::Win32::System::Threading::*;
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        let p = GetPriorityClass(h);
        windows_sys::Win32::Foundation::CloseHandle(h);
        p
    };
    assert_eq!(prio, windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS);
    assert!(sup.gpu().lease().is_some(), "the lease is held while loaded");

    let (ep2, busy2) = sup.begin().await.unwrap();
    assert_eq!(ep2, ep, "a second turn reuses the running server");
    drop(busy);
    tokio::time::sleep(Duration::from_millis(400)).await;
    sup.tick().await;
    assert_eq!(sup.server_pid(), Some(pid), "never unloads under a running turn");
    drop(busy2);
    sup.tick().await;
    assert_eq!(sup.server_pid(), Some(pid), "the idle clock restarts when the last turn ends");
    tokio::time::sleep(Duration::from_millis(400)).await;
    sup.tick().await;
    assert_eq!(sup.server_pid(), None);
    assert!(wait_dead(pid), "idle unload ends the server");
    assert!(wait_dead(grandchild(&home)), "and what it started");
    assert!(sup.gpu().lease().is_none(), "the lease is released");
    assert_eq!(sup.status().await, "stopped");

    let (ep3, _b) = sup.begin().await.unwrap();
    assert_ne!(ep3.key, ep.key, "a fresh key per launch");
    sup.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}

/// A game pauses local turns, unloads the server and restores the tenant; when it ends,
/// turns run again.
#[tokio::test]
async fn game_unloads_restores_tenant_and_pauses_turns() {
    let (home, lock) = (tmp("game"), tmp("game-lock"));
    let tenant = FakeTenant::start(&lock, "auto", true);
    let probe = FakeProbe::default();
    let sup = Supervisor::new(&home, fake_cfg(Some(lock.clone()), vec![]), fast(), Box::new(probe.clone()), None);
    let (_ep, busy) = sup.begin().await.unwrap();
    assert_eq!(tenant.mode(), "force_off", "the tenant was asked to yield");
    assert!(lock.join("pc-gpu.lock").exists());
    let pid = sup.server_pid().unwrap();
    // Our own server's heavy use is not a game.
    probe.0.lock().unwrap().push(GpuUse { pid, exe: "x.exe".into(), vram: 12 << 30, gpu_pct: 90.0 });
    probe.0.lock().unwrap().push(GpuUse { pid: grandchild(&home), exe: "helper.exe".into(), vram: 3 << 30, gpu_pct: 20.0 });
    sup.tick().await;
    assert_eq!(sup.server_pid(), Some(pid));

    probe.0.lock().unwrap().push(GpuUse { pid: 4242, exe: "game.exe".into(), vram: 3 << 30, gpu_pct: 0.0 });
    sup.tick().await;
    assert_eq!(sup.server_pid(), None, "a game unloads the server");
    assert!(wait_dead(pid));
    assert_eq!(tenant.wait_mode("auto"), "auto", "and restores the tenant's prior mode");
    assert!(!lock.join("pc-gpu.lock").exists() && sup.gpu().lease().is_none());
    assert_eq!(sup.status().await, "paused: game (game.exe)");
    assert_eq!(sup.begin().await.err().as_deref(), Some(PAUSED_GAME), "turns are held");
    drop(busy);

    probe.0.lock().unwrap().clear(); // the game and our dead server are gone
    sup.tick().await;
    assert_eq!(sup.status().await, "stopped");
    let _ok = sup.begin().await.unwrap();
    assert_eq!(tenant.mode(), "force_off");
    sup.shutdown().await;
    assert_eq!(tenant.wait_mode("auto"), "auto", "app exit restores too");
    let _ = (std::fs::remove_dir_all(&home), std::fs::remove_dir_all(&lock));
}

/// A held turn waits out the game, is told once, then runs.
#[tokio::test]
async fn held_turn_waits_for_the_game_to_end() {
    let home = tmp("held");
    let probe = FakeProbe::default();
    probe.0.lock().unwrap().push(GpuUse { pid: 4242, exe: "game.exe".into(), vram: 0, gpu_pct: 50.0 });
    let sup = Supervisor::new(&home, fake_cfg(None, vec![]), fast(), Box::new(probe.clone()), None);
    let told = Arc::new(Mutex::new(Vec::<String>::new()));
    let t2 = told.clone();
    let p2 = probe.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        p2.0.lock().unwrap().clear();
    });
    let (ep, _b) = sup.begin_held(move |s| t2.lock().unwrap().push(s.into())).await.unwrap();
    assert!(ep.url.starts_with("http://127.0.0.1:"));
    assert_eq!(*told.lock().unwrap(), ["paused: game (game.exe)"], "told once");
    sup.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}

/// A server that exits during its first start (say, the picked port was taken) is retried.
#[tokio::test]
async fn server_that_exits_on_first_start_is_retried() {
    let home = tmp("flaky");
    let cfg = fake_cfg_as(&format!("server-flaky={}", home.display()), None, vec![]);
    let sup = Supervisor::new(&home, cfg, fast(), Box::new(FakeProbe::default()), None);
    let (ep, _b) = sup.begin().await.expect("the second launch starts");
    assert!(home.join("first-launch").exists(), "the first launch did exit");
    assert!(ep.url.starts_with("http://127.0.0.1:"));
    sup.shutdown().await;
    let _ = std::fs::remove_dir_all(&home);
}

/// The server environment is an allowlist: Windows and GPU runtime variables only.
#[test]
fn server_env_keeps_only_the_allowlist() {
    let parent = ["ANTHROPIC_API_KEY", "GITHUB_TOKEN", "LLAMA_ARG_HOST", "LLAMA_ARG_API_KEY_FILE", "Path", "SystemRoot", "TEMP", "GGML_VK_VISIBLE_DEVICES", "HIP_VISIBLE_DEVICES", "USERNAME"]
        .map(|k| (std::ffi::OsString::from(k), std::ffi::OsString::from("v")));
    let kept: Vec<String> = server_env(parent.into_iter()).into_iter().map(|(k, _)| k.into_string().unwrap()).collect();
    assert_eq!(kept, ["Path", "SystemRoot", "TEMP", "GGML_VK_VISIBLE_DEVICES", "HIP_VISIBLE_DEVICES"]);
}

/// A server that answers a keyed route without the key isn't used, and nothing stays held.
#[tokio::test]
async fn server_ignoring_the_key_is_refused() {
    let (home, lock) = (tmp("nokey"), tmp("nokey-lock"));
    let tenant = FakeTenant::start(&lock, "auto", true);
    let sup = Supervisor::new(&home, fake_cfg_as("server-nokey", Some(lock.clone()), vec![]), fast(), Box::new(FakeProbe::default()), None);
    let e = sup.begin().await.err().unwrap();
    assert!(e.contains("without the per-launch key"), "{e}");
    assert!(wait_dead(grandchild(&home)), "the refused server's tree is gone");
    assert_eq!(tenant.wait_mode("auto"), "auto");
    assert!(sup.gpu().lease().is_none() && !lock.join("pc-gpu.lock").exists());
    let _ = (std::fs::remove_dir_all(&home), std::fs::remove_dir_all(&lock));
}

/// Stopping a turn while the server loads: the lease was heartbeated during the load, and
/// dropping `begin` kills the server and gives the tenant its mode back.
#[tokio::test]
async fn cancel_while_loading_heartbeats_then_releases() {
    let (home, lock) = (tmp("cancel"), tmp("cancel-lock"));
    let tenant = FakeTenant::start(&lock, "auto", true);
    let sup = Supervisor::new(&home, fake_cfg_as("server-loading", Some(lock.clone()), vec![]), fast(), Box::new(FakeProbe::default()), None);
    let s2 = sup.clone();
    let task = tokio::spawn(async move { s2.begin().await.map(|_| ()) });
    let gc = tokio::task::spawn_blocking({
        let home = home.clone();
        move || grandchild(&home)
    })
    .await
    .unwrap();
    assert_eq!(tenant.mode(), "force_off");
    let path = home.join("local-ai").join("gpu-lease.json");
    let mut lease: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    lease["heartbeat_at"] = 5.into();
    crate::config::write_atomic(&path, &lease.to_string(), Duration::from_secs(2)).unwrap();
    let end = Instant::now() + Duration::from_secs(5);
    while sup.gpu().lease().is_none_or(|l| l.heartbeat_at <= 5) && Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(sup.gpu().lease().unwrap().heartbeat_at > 5, "heartbeat while the model loads");

    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(tenant.wait_mode("auto"), "auto", "the dropped start restored the tenant");
    assert!(sup.gpu().lease().is_none() && !lock.join("pc-gpu.lock").exists(), "and released the lease and lock");
    assert!(wait_dead(gc), "and the job took the loading server down");
    let _ = (std::fs::remove_dir_all(&home), std::fs::remove_dir_all(&lock));
}

/// A tenant that never frees its VRAM: the turn fails "GPU busy" and nothing is left held.
#[tokio::test]
async fn tenant_that_wont_yield_fails_the_turn_and_restores() {
    let (home, lock) = (tmp("busy"), tmp("busy-lock"));
    let tenant = FakeTenant::start(&lock, "force_on", false);
    let mut t = fast();
    t.yield_timeout = Duration::from_millis(300);
    let sup = Supervisor::new(&home, fake_cfg(Some(lock.clone()), vec![]), t, Box::new(FakeProbe::default()), None);
    let e = sup.begin().await.err().unwrap();
    assert!(e.starts_with("GPU busy: fake didn't free"), "{e}");
    assert_eq!(tenant.wait_mode("force_on"), "force_on");
    assert!(!lock.join("pc-gpu.lock").exists() && sup.gpu().lease().is_none() && sup.server_pid().is_none());
    let _ = (std::fs::remove_dir_all(&home), std::fs::remove_dir_all(&lock));
}

/// The pc-gpu lock: a live holder means busy; a dead holder's lock is cleared.
#[tokio::test]
async fn lock_held_by_live_process_is_busy_dead_one_is_taken() {
    let (home, lock) = (tmp("lock"), tmp("lock-dir"));
    let sup = Supervisor::new(&home, fake_cfg(Some(lock.clone()), vec![]), fast(), Box::new(FakeProbe::default()), None);
    let mut sleeper = Command::new(std::env::current_exe().unwrap());
    sleeper.args(self_args("sleeper")).stdout(Stdio::null()).stderr(Stdio::null());
    let mut sleeper = hidden(&mut sleeper).spawn().unwrap();
    std::fs::write(lock.join("pc-gpu.lock"), format!("{{\"holder\":\"bench\",\"pid\":{},\"at\":1}}", sleeper.id())).unwrap();
    let e = sup.begin().await.err().unwrap();
    assert!(e.contains("held by bench"), "{e}");
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    std::fs::write(lock.join("pc-gpu.lock"), format!("{{\"holder\":\"bench\",\"pid\":{},\"at\":1}}", dead_pid())).unwrap();
    let _ok = sup.begin().await.unwrap();
    let held = std::fs::read_to_string(lock.join("pc-gpu.lock")).unwrap();
    assert!(held.contains(&format!("\"pid\":{}", std::process::id())), "{held}");
    sup.shutdown().await;
    let _ = (std::fs::remove_dir_all(&home), std::fs::remove_dir_all(&lock));
}

/// Heartbeat moves heartbeat_at; a fresh lease of a live other process survives startup cleanup,
/// an old-heartbeat one doesn't.
#[tokio::test]
async fn heartbeat_and_stale_rules() {
    let (home, lock) = (tmp("hb"), tmp("hb-lock"));
    let tenant = FakeTenant::start(&lock, "auto", true);
    let sup = Supervisor::new(&home, fake_cfg(Some(lock.clone()), vec![]), fast(), Box::new(FakeProbe::default()), None);
    let _b = sup.begin().await.unwrap();
    let path = home.join("local-ai").join("gpu-lease.json");
    let mut lease: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    lease["heartbeat_at"] = 5.into();
    std::fs::write(&path, lease.to_string()).unwrap();
    sup.tick().await;
    assert!(sup.gpu().lease().unwrap().heartbeat_at > 5, "tick heartbeats the lease");
    sup.shutdown().await;
    drop(_b);

    // A live other holder with a fresh heartbeat is left alone.
    let mut sleeper = Command::new(std::env::current_exe().unwrap());
    sleeper.args(self_args("sleeper")).stdout(Stdio::null()).stderr(Stdio::null());
    let mut sleeper = hidden(&mut sleeper).spawn().unwrap();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let fresh = serde_json::json!({"holder":"orchestrator","pid":sleeper.id(),"prior_modes":{"fake":"force_on"},"acquired_at":now,"heartbeat_at":now,"ttl_s":120});
    std::fs::write(&path, fresh.to_string()).unwrap();
    let again = Supervisor::new(&home, fake_cfg(Some(lock.clone()), vec![]), fast(), Box::new(FakeProbe::default()), None);
    assert!(again.gpu().lease().is_some(), "a live, fresh lease isn't stale");
    // The same holder, heartbeat past ttl: released, mode restored.
    let old = serde_json::json!({"holder":"orchestrator","pid":sleeper.id(),"prior_modes":{"fake":"force_on"},"acquired_at":1,"heartbeat_at":now - 121,"ttl_s":120});
    std::fs::write(&path, old.to_string()).unwrap();
    let again = Supervisor::new(&home, fake_cfg(Some(lock.clone()), vec![]), fast(), Box::new(FakeProbe::default()), None);
    assert!(again.gpu().lease().is_none());
    assert_eq!(tenant.wait_mode("force_on"), "force_on");
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    let _ = (std::fs::remove_dir_all(&home), std::fs::remove_dir_all(&lock));
}

/// Kill the app mid-lease: the Job Object takes the server and its child down with it, and
/// the next start releases the stale lease and restores the tenant's prior mode.
#[test]
fn app_killed_mid_lease_server_dies_and_next_start_restores_tenant() {
    let (home, lock) = (tmp("kill"), tmp("kill-lock"));
    let tenant = FakeTenant::start(&lock, "auto", true);
    let mut app = Command::new(std::env::current_exe().unwrap());
    app.args(self_args("app"))
        .env("ORCH_FAKE_HOME", &home)
        .env("ORCH_FAKE_LOCK", &lock)
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut app = hidden(&mut app).spawn().unwrap();
    let end = std::time::Instant::now() + Duration::from_secs(30);
    while !home.join("ready").exists() && std::time::Instant::now() < end {
        std::thread::sleep(Duration::from_millis(20));
    }
    let ready = std::fs::read_to_string(home.join("ready")).expect("the fake app got the server up");
    let server: u32 = ready.split(' ').next().unwrap().parse().unwrap();
    let grandchild = grandchild(&home);
    assert_eq!(tenant.mode(), "force_off");
    assert!(pid_alive(server) && pid_alive(grandchild));

    app.kill().unwrap();
    app.wait().unwrap();
    assert!(wait_dead(server), "the job closes with the app and kills the server");
    assert!(wait_dead(grandchild), "and the server's own child");
    assert_eq!(tenant.mode(), "force_off", "nobody restored it yet");
    assert!(home.join("local-ai").join("gpu-lease.json").exists());

    let sup = Supervisor::new(&home, fake_cfg(Some(lock.clone()), vec![]), fast(), Box::new(FakeProbe::default()), None);
    assert_eq!(tenant.wait_mode("auto"), "auto", "startup cleanup restores the prior mode");
    assert!(sup.gpu().lease().is_none(), "and deletes the stale lease");
    assert!(!lock.join("pc-gpu.lock").exists(), "and frees the dead app's lock");
    let _ = (std::fs::remove_dir_all(&home), std::fs::remove_dir_all(&lock));
}
