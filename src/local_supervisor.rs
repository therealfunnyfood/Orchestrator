//! The local model server supervisor (docs/local-ai-design.md §7, §8 item 5): the app owns
//! `llama-server`. It starts it on demand, hidden (CREATE_NO_WINDOW), at BELOW_NORMAL priority
//! inside a Job Object that kills the whole tree when the job handle closes (also when the
//! app dies), on 127.0.0.1 with a random port and a per-launch key. It unloads after the idle
//! timeout, pauses for games, and holds the GPU lease while loaded (`local_gpu`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::Instant;

use crate::local_gpu::{detect_game, FileTenants, Gpu, GpuProbe, GpuUse, NoTenants, PdhProbe, Tenants};
use crate::local_setup::Pinned;

/// `<ORCH_HOME>/local-ai/server.toml`, flat keys only (written by the setup thread, slice 4).
#[derive(Clone, Debug, PartialEq)]
pub struct ServerConfig {
    pub exe: PathBuf,
    /// Model and tuning flags. Host, port and key are the supervisor's (passed by env).
    pub args: Vec<String>,
    pub idle_unload_s: u64,
    /// The user's game programs (exe file names).
    pub games: Vec<String>,
    /// Where the pc-gpu lock and tenant files live; none = no other GPU tenants.
    pub lock_dir: Option<PathBuf>,
    pub health_path: String,
}

pub fn config_path(home: &Path) -> PathBuf {
    home.join("local-ai").join("server.toml")
}

/// Flags the supervisor owns; a config that sets them is refused (the server must stay on
/// loopback with the per-launch key).
const OWNED_FLAGS: [&str; 4] = ["--host", "--port", "--api-key", "--api-key-file"];

enum Val {
    Str(String),
    Int(u64),
    List(Vec<String>),
}

fn parse_string(s: &str) -> Option<(String, &str)> {
    if let Some(rest) = s.strip_prefix('\'') {
        let (inner, after) = rest.split_once('\'')?;
        return Some((inner.to_string(), after));
    }
    let mut out = String::new();
    let mut chars = s.strip_prefix('"')?.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some((out, chars.as_str())),
            '\\' => match chars.next()? {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                't' => out.push('\t'),
                _ => return None,
            },
            c => out.push(c),
        }
    }
    None
}

fn parse_value(v: &str) -> Option<Val> {
    let v = v.trim();
    if v.starts_with('"') || v.starts_with('\'') {
        let (s, rest) = parse_string(v)?;
        return rest.trim().is_empty().then_some(Val::Str(s));
    }
    if let Some(mut rest) = v.strip_prefix('[') {
        let mut items = Vec::new();
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix(']') {
                return after.trim().is_empty().then_some(Val::List(items));
            }
            let (s, after) = parse_string(rest)?;
            items.push(s);
            rest = after.trim_start();
            rest = rest.strip_prefix(',').unwrap_or(rest);
        }
    }
    v.parse().ok().map(Val::Int)
}

/// Parse `server.toml`: `key = value` lines (strings, integers, one-line string arrays),
/// `#` comments. Unknown keys are ignored so newer setup threads can add some.
pub fn parse_server_toml(text: &str) -> Result<ServerConfig, String> {
    let mut cfg = ServerConfig { exe: PathBuf::new(), args: Vec::new(), idle_unload_s: 600, games: Vec::new(), lock_dir: None, health_path: "/health".into() };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let bad = || format!("server.toml line {}: can't read `{line}`", n + 1);
        let (key, val) = line.split_once('=').ok_or_else(bad)?;
        let val = parse_value(val.split(" #").next().unwrap_or(val)).ok_or_else(bad)?;
        match (key.trim(), val) {
            ("exe", Val::Str(s)) => cfg.exe = s.into(),
            ("args", Val::List(l)) => cfg.args = l,
            ("idle_unload_s", Val::Int(i)) => cfg.idle_unload_s = i,
            ("games", Val::List(l)) => cfg.games = l,
            ("lock_dir", Val::Str(s)) => cfg.lock_dir = (!s.is_empty()).then(|| s.into()),
            ("health_path", Val::Str(s)) if s.starts_with('/') => cfg.health_path = s,
            ("exe" | "args" | "idle_unload_s" | "games" | "lock_dir" | "health_path", _) => return Err(bad()),
            _ => {}
        }
    }
    if cfg.exe.as_os_str().is_empty() {
        return Err("server.toml has no `exe`".into());
    }
    if let Some(a) = cfg.args.iter().find(|a| OWNED_FLAGS.iter().any(|f| a.as_str() == *f || a.starts_with(&format!("{f}=")))) {
        return Err(format!("server.toml args may not set {a}: the app picks the host, port and key"));
    }
    Ok(cfg)
}

pub fn load_config(home: &Path) -> Option<Result<ServerConfig, String>> {
    let text = std::fs::read_to_string(config_path(home)).ok()?;
    Some(parse_server_toml(&text))
}

/// The app's pre-launch check (`App::local_server_check`), run before every start and
/// restart: given the one read of server.toml and what was parsed from those bytes, Ok only
/// for the file the user approved naming the verified runtime, with that runtime's files
/// pinned (`local_setup::verified_runtime`). `begin` can't be called without one.
pub type Gate<'a> = &'a (dyn Fn(&[u8], &ServerConfig) -> Result<Pinned, String> + Send + Sync);

const NOT_STARTED: &str = "the local server wasn't started";
const STOPPED: &str = "the local server was stopped";

/// Every wait the supervisor does, injectable so tests run in milliseconds.
#[derive(Clone, Debug)]
pub struct Timings {
    pub game_poll: Duration,
    pub idle_unload: Duration,
    pub heartbeat: Duration,
    pub ttl: Duration,
    pub yield_timeout: Duration,
    pub health_timeout: Duration,
    pub poll: Duration,
}

impl Timings {
    pub fn standard(cfg: &ServerConfig) -> Timings {
        Timings {
            game_poll: Duration::from_secs(10),
            idle_unload: Duration::from_secs(cfg.idle_unload_s),
            heartbeat: Duration::from_secs(30),
            ttl: Duration::from_secs(120),
            yield_timeout: Duration::from_secs(30),
            health_timeout: Duration::from_secs(300),
            poll: Duration::from_millis(500),
        }
    }
}

// ---------------------------------------------------------------- Job Object

/// A Job Object with KILL_ON_JOB_CLOSE: dropping it (or the app dying) ends every process in it.
pub struct Job(windows_sys::Win32::Foundation::HANDLE);

// SAFETY: a job handle is a kernel handle, usable from any thread.
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    pub fn new() -> std::io::Result<Job> {
        Self::with_limits(windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
    }

    fn with_limits(flags: u32) -> std::io::Result<Job> {
        use windows_sys::Win32::System::JobObjects::*;
        // SAFETY: plain Win32 calls; the struct is zeroed and sized for the info class.
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let job = Job(h);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = flags;
            let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(h, JobObjectExtendedLimitInformation, &info as *const _ as *const _, size) == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(job)
        }
    }

    /// Spawn `cmd` hidden at BELOW_NORMAL, suspended until it's in the job, so nothing it
    /// starts can escape the job.
    pub fn spawn(&self, cmd: &mut Command) -> std::io::Result<Child> {
        use std::os::windows::io::AsRawHandle;
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED};
        cmd.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED | BELOW_NORMAL_PRIORITY_CLASS);
        let mut child = cmd.spawn()?;
        if !self.assign(child.as_raw_handle()) || !resume_threads(child.id()) {
            let e = std::io::Error::last_os_error();
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
        Ok(child)
    }
}

impl Job {
    /// Put the process `handle` (still open for the call) in the job.
    pub fn assign(&self, handle: std::os::windows::io::RawHandle) -> bool {
        // SAFETY: both handles are valid for the call.
        unsafe { windows_sys::Win32::System::JobObjects::AssignProcessToJobObject(self.0, handle as _) != 0 }
    }

    /// Every process now in the job.
    pub fn pids(&self) -> Vec<u32> {
        use windows_sys::Win32::System::JobObjects::{JobObjectBasicProcessIdList, QueryInformationJobObject};
        // JOBOBJECT_BASIC_PROCESS_ID_LIST: two u32 counts (assigned, listed), then usize pids.
        let mut buf = [0usize; 130];
        // SAFETY: the buffer holds the header plus 129 ids and outlives the call.
        let ok = unsafe {
            QueryInformationJobObject(self.0, JobObjectBasicProcessIdList, buf.as_mut_ptr() as *mut _, std::mem::size_of_val(&buf) as u32, std::ptr::null_mut())
        } != 0;
        if !ok {
            return Vec::new();
        }
        let listed = (buf[0] >> 32) as usize;
        buf.iter().skip(1).take(listed.min(129)).map(|&p| p as u32).collect()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: we own the handle. Closing the last handle kills the job's processes.
        unsafe { windows_sys::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// The app's own job for the agent CLIs it starts (`runner`): never dropped, so only the app's
/// exit closes it, and the kernel does that on a crash too, ending every CLI and what it started
/// instead of leaving them running unwatched. None if Windows refused to make one.
pub fn app_job() -> Option<&'static Job> {
    static JOB: std::sync::OnceLock<Option<Job>> = std::sync::OnceLock::new();
    use windows_sys::Win32::System::JobObjects::{JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE};
    // BREAKAWAY_OK: an agent's tools may start a program that asks for CREATE_BREAKAWAY_FROM_JOB
    // (some installers and browsers do); without it, that start fails with access denied. Only
    // a program that asks explicitly leaves the job; everything else still ends with the app.
    // Not SILENT_BREAKAWAY_OK: that would let every child leave, and nothing would end with it.
    JOB.get_or_init(|| Job::with_limits(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK).map_err(|e| eprintln!("no job object for agent processes: {e}")).ok()).as_ref()
}

/// Resume every thread of a process started with CREATE_SUSPENDED.
pub(crate) fn resume_threads(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    use windows_sys::Win32::System::Threading::{OpenThread, ResumeThread, THREAD_SUSPEND_RESUME};
    let mut resumed = 0;
    // SAFETY: snapshot and thread handles are closed here; the entry struct is sized as required.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut e: THREADENTRY32 = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<THREADENTRY32>() as u32;
        let mut ok = Thread32First(snap, &mut e) != 0;
        while ok {
            if e.th32OwnerProcessID == pid {
                let t = OpenThread(THREAD_SUSPEND_RESUME, 0, e.th32ThreadID);
                if !t.is_null() {
                    if ResumeThread(t) != u32::MAX {
                        resumed += 1;
                    }
                    CloseHandle(t);
                }
            }
            ok = Thread32Next(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    resumed > 0
}

// ---------------------------------------------------------------- the supervisor

/// Where a local turn sends its requests while the supervised server runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    pub url: String,
    pub key: String,
}

impl Endpoint {
    /// The turn's settings with the local backend pointed at this server.
    pub fn apply(&self, mut s: crate::config::Settings) -> crate::config::Settings {
        s.local_url = self.url.clone();
        s.local_token = self.key.clone();
        s
    }
}

/// Without perf counters, only the user's game list is checked.
struct ListOnlyProbe;
impl GpuProbe for ListOnlyProbe {
    fn sample(&mut self) -> Vec<GpuUse> {
        Vec::new()
    }
    fn processes(&mut self) -> Vec<(u32, String)> {
        crate::local_gpu::process_list()
    }
}

/// The app's supervisor, when `<data dir>/local-ai/server.toml` exists (otherwise the user
/// runs their own server at `local_url`). Creating it releases a stale lease from a crash.
pub fn for_app(home: &Path) -> Option<Arc<Supervisor>> {
    let cfg = match load_config(home)? {
        Ok(c) => c,
        Err(e) => {
            eprintln!("local supervisor off: {e}");
            return None;
        }
    };
    let probe: Box<dyn GpuProbe> = match PdhProbe::new() {
        Some(p) => Box::new(p),
        None => Box::new(ListOnlyProbe),
    };
    let t = Timings::standard(&cfg);
    Some(Supervisor::new(home, cfg, t, probe, None))
}

struct Running {
    child: Child,
    job: Job,
    endpoint: Endpoint,
    last_heartbeat: Instant,
    /// The runtime, held as checked while the server runs (it may load more DLLs after its
    /// start). Dropped with this, after the job is closed.
    pins: Pinned,
}

#[derive(Default)]
struct State {
    running: Option<Running>,
    paused: Option<String>,
    last_game_check: Option<Instant>,
}

pub struct Supervisor {
    home: PathBuf,
    cfg: ServerConfig,
    t: Timings,
    gpu: Gpu,
    probe: Mutex<Box<dyn GpuProbe>>,
    state: tokio::sync::Mutex<State>,
    busy: AtomicUsize,
    last_used: Mutex<Instant>,
    looping: AtomicBool,
}

/// A running local turn; dropping it marks the server used now (the idle clock restarts).
pub struct Busy(Arc<Supervisor>);

impl Drop for Busy {
    fn drop(&mut self) {
        *self.0.last_used.lock().unwrap() = Instant::now();
        self.0.busy.fetch_sub(1, Ordering::SeqCst);
    }
}

pub const PAUSED_GAME: &str = "paused: game";
const EXITED_DURING_START: &str = "the local server exited during start";
/// A llama-server route that needs the API key. Not /health, /v1/health, /models, /v1/models
/// or /api/tags: llama-server serves those without a key.
const KEYED_PATH: &str = "/props";

/// Releases the GPU lease when dropped, unless disarmed (`.0 = None`) after a good start.
struct ReleaseOnDrop<'a>(Option<&'a Gpu>);

impl Drop for ReleaseOnDrop<'_> {
    fn drop(&mut self) {
        if let Some(g) = self.0 {
            g.release();
        }
    }
}

/// Inherited variables the server may see: what Windows and the GPU runtimes need. No cloud
/// keys or tokens, and no `LLAMA_ARG_*` from the app's env (the supervisor sets its own).
const SERVER_ENV: [&str; 14] = [
    "SystemRoot", "windir", "SystemDrive", "PATH", "PATHEXT", "TEMP", "TMP", "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE", "PROCESSOR_IDENTIFIER", "LOCALAPPDATA", "APPDATA", "USERPROFILE", "ProgramData",
];
const SERVER_ENV_PREFIXES: [&str; 8] = ["GGML_", "VK_", "CUDA_", "HIP_", "ROCR_", "HSA_", "GPU_", "OMP_"];

pub fn server_env(vars: impl Iterator<Item = (std::ffi::OsString, std::ffi::OsString)>) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    vars.filter(|(k, _)| {
        let k = k.to_string_lossy().to_ascii_uppercase();
        SERVER_ENV.iter().any(|a| a.eq_ignore_ascii_case(&k)) || SERVER_ENV_PREFIXES.iter().any(|p| k.starts_with(p))
    })
    .collect()
}

/// The status of a loopback GET, None on error or after 5 s.
async fn status(port: u16, path: &str, token: &str) -> Option<u16> {
    tokio::time::timeout(Duration::from_secs(5), crate::runner::http_status("127.0.0.1", port, path, token)).await.ok()?.ok()
}

/// Close the server's job (ending every process in it) and wait, at most 10 s, until the
/// server and everything it started have exited.
async fn end_job(job: Job, child: &mut Child) {
    let pids = job.pids();
    drop(job);
    let deadline = Instant::now() + Duration::from_secs(10);
    let running = |c: &mut Child| matches!(c.try_wait(), Ok(None)) || pids.iter().any(|&p| crate::local_gpu::pid_alive(p));
    while running(child) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if running(child) {
        eprintln!("local supervisor: server pid {} still running 10 s after the job closed", child.id());
    }
}

fn pick_port() -> std::io::Result<u16> {
    Ok(std::net::TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

fn new_key() -> String {
    use rand::RngCore;
    let mut b = [0u8; 24];
    rand::rng().fill_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

impl Supervisor {
    /// Builds the supervisor and, first thing, releases a stale lease left by a crashed run.
    /// `cfg` isn't checked against the approval yet (every start is), so the stale lease is
    /// released only if its lock folder is a plain local folder (`local_setup::check_lock_dir`).
    pub fn new(home: &Path, cfg: ServerConfig, t: Timings, probe: Box<dyn GpuProbe>, tenants: Option<Box<dyn Tenants>>) -> Arc<Supervisor> {
        let tenants = tenants.unwrap_or_else(|| match &cfg.lock_dir {
            Some(d) => Box::new(FileTenants::new(d)),
            None => Box::new(NoTenants),
        });
        let gpu = Gpu::new(home, cfg.lock_dir.clone(), tenants, t.ttl.as_secs().max(1));
        match cfg.lock_dir.as_deref().map(crate::local_setup::check_lock_dir) {
            Some(Err(e)) => eprintln!("local supervisor: not releasing a stale lease at startup: {e}"),
            _ => {
                if let Some(msg) = gpu.cleanup_stale() {
                    eprintln!("local supervisor: {msg}");
                }
            }
        }
        Arc::new(Supervisor {
            home: home.to_path_buf(),
            cfg,
            t,
            gpu,
            probe: Mutex::new(probe),
            state: Default::default(),
            busy: AtomicUsize::new(0),
            last_used: Mutex::new(Instant::now()),
            looping: AtomicBool::new(false),
        })
    }

    #[cfg(test)]
    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// "stopped", "running on :<port>", or "paused: game (<exe>)".
    pub async fn status(&self) -> String {
        let s = self.state.lock().await;
        match (&s.paused, &s.running) {
            (Some(g), _) => format!("{PAUSED_GAME} ({g})"),
            (None, Some(r)) => format!("running on {}", r.endpoint.url),
            (None, None) => "stopped".into(),
        }
    }

    #[cfg(test)]
    pub fn server_pid(&self) -> Option<u32> {
        self.state.try_lock().ok()?.running.as_ref().map(|r| r.child.id())
    }

    /// `ours`: every process in our server's job (the server and anything it started).
    fn game_now(&self, ours: Vec<u32>) -> Option<String> {
        let mut exclude: HashSet<u32> = self.gpu.tenant_pids().into_iter().collect();
        exclude.insert(std::process::id());
        exclude.extend(ours);
        let mut p = self.probe.lock().unwrap();
        let (uses, procs) = (p.sample(), p.processes());
        detect_game(&uses, &procs, &self.cfg.games, &exclude)
    }

    /// Start a local turn: the server is loaded (starting it if needed) and the turn is
    /// counted busy until the guard drops. Fails with "paused: game" while a game runs.
    /// Every start and restart passes `gate` first (see [`Gate`]).
    pub async fn begin(self: &Arc<Self>, gate: Gate<'_>) -> Result<(Endpoint, Busy), String> {
        self.busy.fetch_add(1, Ordering::SeqCst);
        let busy = Busy(self.clone());
        let mut s = self.state.lock().await;
        let ours = s.running.as_ref().map(|r| r.job.pids()).unwrap_or_default();
        s.paused = self.game_now(ours);
        s.last_game_check = Some(Instant::now());
        if s.paused.is_some() {
            self.unload(&mut s).await;
            return Err(PAUSED_GAME.into());
        }
        if let Some(r) = s.running.as_mut() {
            if matches!(r.child.try_wait(), Ok(None)) {
                // Before each turn uses it: a file planted beside the runtime since its check
                // stops the server.
                match r.pins.unchanged() {
                    Ok(()) => return Ok((r.endpoint.clone(), busy)),
                    Err(e) => {
                        self.unload(&mut s).await;
                        return Err(format!("{STOPPED}: {e}"));
                    }
                }
            }
            self.unload(&mut s).await;
        }
        // Checked before the GPU lease too, so a refused config never asks other GPU apps to
        // step aside. `launch` checks again right before it spawns.
        self.checked_config(gate)?;
        // Released on every way out but success, including this future being dropped
        // (the thread was stopped while we waited for a yield or for the server to load).
        let mut guard = ReleaseOnDrop(Some(&self.gpu));
        self.gpu.acquire(self.t.yield_timeout, self.t.poll).await?;
        let mut launched = self.launch(gate).await;
        // The port was free when picked; if something took it first the server exits. Retry.
        for _ in 0..2 {
            if !matches!(&launched, Err(e) if e.starts_with(EXITED_DURING_START)) {
                break;
            }
            launched = self.launch(gate).await;
        }
        let r = launched?;
        guard.0 = None;
        let ep = r.endpoint.clone();
        s.running = Some(r);
        Ok((ep, busy))
    }

    /// Read server.toml once, parse those bytes, and pass the same bytes and their parse to
    /// `gate` (it hashes them: nothing is read twice). The parse must still be the config this
    /// supervisor was built from at app start (games, lock_dir and the idle timeout are fixed
    /// then): a newer approved file takes effect when the app restarts. Returns the runtime's
    /// pins from the gate.
    fn checked_config(&self, gate: Gate<'_>) -> Result<(ServerConfig, Pinned), String> {
        let bytes = std::fs::read(config_path(&self.home)).map_err(|e| format!("{NOT_STARTED}: can't read local-ai/server.toml: {e}"))?;
        let text = std::str::from_utf8(&bytes).map_err(|_| format!("{NOT_STARTED}: local-ai/server.toml isn't UTF-8"))?;
        let cfg = parse_server_toml(text).map_err(|e| format!("{NOT_STARTED}: {e}"))?;
        let pins = gate(&bytes, &cfg).map_err(|e| format!("{NOT_STARTED}: {e}"))?;
        if cfg != self.cfg {
            return Err(format!("{NOT_STARTED}: local-ai/server.toml changed since the app started. Restart the app to use the new one"));
        }
        Ok((cfg, pins))
    }

    async fn launch(&self, gate: Gate<'_>) -> Result<Running, String> {
        // The gate pins the exe and the files beside it before it hashes them; the pins are
        // held while the server runs, so what runs (and loads) is what was checked.
        let (cfg, pins) = self.checked_config(gate)?;
        let job = Job::new().map_err(|e| format!("job object: {e}"))?;
        let port = pick_port().map_err(|e| format!("no free port: {e}"))?;
        let key = new_key();
        let log_dir = self.home.join("local-ai");
        let _ = std::fs::create_dir_all(&log_dir);
        let log = std::fs::File::create(log_dir.join("server.log")).map_err(|e| format!("server.log: {e}"))?;
        let mut cmd = Command::new(&cfg.exe);
        if let Some(d) = cfg.exe.parent() {
            // The checked runtime folder, not the app's: the loader searches the working folder.
            cmd.current_dir(d);
        }
        cmd.args(&cfg.args)
            .env_clear()
            .envs(server_env(std::env::vars_os()))
            .env("LLAMA_ARG_HOST", "127.0.0.1")
            .env("LLAMA_ARG_PORT", port.to_string())
            .env("LLAMA_ARG_API_KEY", &key)
            .stdin(Stdio::null())
            .stdout(log.try_clone().map_err(|e| e.to_string())?)
            .stderr(log);
        let mut child = job.spawn(&mut cmd).map_err(|e| format!("couldn't start {}: {e}", cfg.exe.display()))?;
        let deadline = Instant::now() + self.t.health_timeout;
        let mut last_heartbeat = Instant::now();
        loop {
            if let Ok(Some(code)) = child.try_wait() {
                // Anything it started is still in the job.
                end_job(job, &mut child).await;
                return Err(format!("{EXITED_DURING_START} ({code}); see local-ai/server.log"));
            }
            // A model load can outlast the lease ttl: keep the lease alive while we wait.
            if last_heartbeat.elapsed() >= self.t.heartbeat {
                last_heartbeat = Instant::now();
                self.gpu.heartbeat();
            }
            if status(port, &cfg.health_path, &key).await == Some(200) {
                // /health is public on llama-server; a keyed route must refuse a request without the key.
                if status(port, KEYED_PATH, "").await != Some(401) {
                    end_job(job, &mut child).await;
                    return Err(format!("the local server answers {KEYED_PATH} without the per-launch key; refusing to use it"));
                }
                // Up: anything planted beside the runtime while it started kills it.
                if let Err(e) = pins.unchanged() {
                    end_job(job, &mut child).await;
                    return Err(format!("{NOT_STARTED}: {e}"));
                }
                let endpoint = Endpoint { url: format!("http://127.0.0.1:{port}"), key };
                return Ok(Running { child, job, endpoint, last_heartbeat, pins });
            }
            if Instant::now() >= deadline {
                end_job(job, &mut child).await;
                return Err(format!("the local server didn't become healthy within {} s", self.t.health_timeout.as_secs()));
            }
            tokio::time::sleep(self.t.poll).await;
        }
    }

    /// Unload (terminate the job, wait for exit) and release the GPU lease.
    async fn unload(&self, s: &mut State) {
        if let Some(mut r) = s.running.take() {
            end_job(r.job, &mut r.child).await;
        }
        self.gpu.release();
    }

    /// One supervision step: game check every `game_poll`, lease heartbeat, idle unload.
    pub async fn tick(&self) {
        let mut s = self.state.lock().await;
        let due = s.last_game_check.is_none_or(|t| t.elapsed() >= self.t.game_poll);
        if due && (s.running.is_some() || s.paused.is_some()) {
            let ours = s.running.as_ref().map(|r| r.job.pids()).unwrap_or_default();
            s.last_game_check = Some(Instant::now());
            s.paused = self.game_now(ours);
            if s.paused.is_some() && s.running.is_some() {
                self.unload(&mut s).await;
                return;
            }
        }
        let Some(r) = s.running.as_mut() else { return };
        if !matches!(r.child.try_wait(), Ok(None)) {
            self.unload(&mut s).await;
            return;
        }
        if r.last_heartbeat.elapsed() >= self.t.heartbeat {
            r.last_heartbeat = Instant::now();
            self.gpu.heartbeat();
        }
        let idle = self.busy.load(Ordering::SeqCst) == 0 && self.last_used.lock().unwrap().elapsed() >= self.t.idle_unload;
        if idle {
            self.unload(&mut s).await;
        }
    }

    /// App exit: unload and restore the other tenants.
    pub async fn shutdown(&self) {
        let mut s = self.state.lock().await;
        self.unload(&mut s).await;
    }

    /// Start (once) the background loop that runs `tick` every `poll` while the supervisor lives.
    pub fn ensure_loop(self: &Arc<Self>) {
        if self.looping.swap(true, Ordering::SeqCst) {
            return;
        }
        let weak = Arc::downgrade(self);
        let every = self.t.poll;
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(every).await;
                let Some(s) = weak.upgrade() else { return };
                s.tick().await;
            }
        });
    }

    /// `begin`, but a game holds the turn instead of failing it: `on_pause` is told once
    /// ("paused: game (<exe>)") and the turn waits until the game ends. Cancel by dropping.
    pub async fn begin_held(self: &Arc<Self>, on_pause: impl Fn(&str), gate: Gate<'_>) -> Result<(Endpoint, Busy), String> {
        let mut told = false;
        loop {
            match self.begin(gate).await {
                Err(e) if e == PAUSED_GAME => {
                    if !told {
                        on_pause(&self.status().await);
                        told = true;
                    }
                    tokio::time::sleep(self.t.game_poll.max(self.t.poll)).await;
                }
                r => return r,
            }
        }
    }
}

#[cfg(test)]
#[path = "local_supervisor_tests.rs"]
pub(crate) mod tests;
