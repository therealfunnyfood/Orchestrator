//! Sharing the GPU with games and other tenants (docs/local-ai-design.md §7.1):
//! game detection from read-only perf counters, the pc-gpu lock, the heartbeat lease, and
//! asking other GPU tenants (another GPU app) to yield and later restoring their mode.
//!
//! Nothing here sends input, changes focus or enumerates windows. The probe only reads
//! perf counters and the process list.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// The default game rule: another process using more than 2 GB of VRAM...
pub const GAME_VRAM_BYTES: u64 = 2 * 1024 * 1024 * 1024;
/// ...or more than 15% of the GPU counts as a game.
pub const GAME_GPU_PCT: f64 = 15.0;
/// The mode we ask other tenants for while we hold the GPU.
pub const YIELD_MODE: &str = "force_off";
const HOLDER: &str = "orchestrator";
const LOCK_FILE: &str = "pc-gpu.lock";

/// One process's GPU use from one probe sample.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuUse {
    pub pid: u32,
    pub exe: String,
    pub vram: u64,
    pub gpu_pct: f64,
}

/// What the game check reads. The real one is `PdhProbe`; tests inject a fake.
pub trait GpuProbe: Send {
    /// Per-process GPU use (dedicated VRAM bytes, busiest-engine-type %).
    fn sample(&mut self) -> Vec<GpuUse>;
    /// Running processes as (pid, exe file name), for the user's game list.
    fn processes(&mut self) -> Vec<(u32, String)>;
}

/// The game, if any: a running exe on the user's list, or any process outside `exclude`
/// (us, our server, the tenants) over the VRAM or GPU threshold.
pub fn detect_game(uses: &[GpuUse], procs: &[(u32, String)], games: &[String], exclude: &HashSet<u32>) -> Option<String> {
    let listed = |exe: &str| games.iter().any(|g| g.eq_ignore_ascii_case(exe));
    if let Some((_, exe)) = procs.iter().find(|(_, exe)| listed(exe)) {
        return Some(exe.clone());
    }
    uses.iter()
        .find(|u| !exclude.contains(&u.pid) && (u.vram > GAME_VRAM_BYTES || u.gpu_pct > GAME_GPU_PCT))
        .map(|u| if u.exe.is_empty() { format!("pid {}", u.pid) } else { u.exe.clone() })
}

fn now_s() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A running process's creation time (FILETIME ticks), so a reused pid isn't mistaken for
/// the holder: None = not running; Some(0) = running but its times can't be read.
pub fn process_start(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ACCESS_DENIED, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    if pid == 0 {
        return None;
    }
    // SAFETY: plain Win32 calls on a handle we open and close here; out-pointers to locals.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return (GetLastError() == ERROR_ACCESS_DENIED).then_some(0);
        }
        let mut code = 0u32;
        let running = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE as u32;
        let (mut c, mut e, mut k, mut u): (FILETIME, FILETIME, FILETIME, FILETIME) = Default::default();
        let start = if GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u) != 0 { (u64::from(c.dwHighDateTime) << 32) | u64::from(c.dwLowDateTime) } else { 0 };
        CloseHandle(h);
        running.then_some(start)
    }
}

/// Whether a process with this pid is still running. Access denied counts as running.
pub fn pid_alive(pid: u32) -> bool {
    process_start(pid).is_some()
}

/// The holder `pid` started at `start` is still running (0 on either side: pid only).
pub fn holder_alive(pid: u32, start: u64) -> bool {
    process_start(pid).is_some_and(|s| start == 0 || s == 0 || s == start)
}

fn my_start() -> u64 {
    static START: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *START.get_or_init(|| process_start(std::process::id()).unwrap_or(0))
}

// ---------------------------------------------------------------- tenants

/// Another GPU app that can be asked to step aside.
/// The file protocol below is the generic one; an app-specific adapter can replace it.
pub trait Tenant: Send + Sync {
    fn name(&self) -> String;
    /// Its current mode ("auto", "force_on", "force_off"), or None if it isn't running.
    fn mode(&self) -> Option<String>;
    /// Ask it to switch mode. It applies the request on its own side.
    fn request_mode(&self, mode: &str) -> Result<(), String>;
    /// It has unloaded and freed its VRAM.
    fn gpu_freed(&self) -> bool;
    /// Its own processes, so the game check doesn't count it as a game.
    fn pids(&self) -> Vec<u32>;
}

pub trait Tenants: Send + Sync {
    fn all(&self) -> Vec<Box<dyn Tenant>>;
    fn by_name(&self, name: &str) -> Option<Box<dyn Tenant>>;
}

/// No lock dir configured: no other tenants.
pub struct NoTenants;
impl Tenants for NoTenants {
    fn all(&self) -> Vec<Box<dyn Tenant>> {
        Vec::new()
    }
    fn by_name(&self, _: &str) -> Option<Box<dyn Tenant>> {
        None
    }
}

/// A tenant's published status, `<lock_dir>/tenants/<name>.json` (written by the tenant).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TenantStatus {
    pub pid: u32,
    pub mode: String,
    #[serde(default)]
    pub vram_mb: u64,
    #[serde(default)]
    pub pids: Vec<u32>,
}

/// Our request to a tenant, `<lock_dir>/tenants/<name>.request.json` (written by us).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TenantRequest {
    pub mode: String,
    pub by: String,
    pub pid: u32,
    pub at: u64,
}

pub struct FileTenant {
    dir: PathBuf,
    name: String,
}

impl FileTenant {
    fn status(&self) -> Option<TenantStatus> {
        let text = std::fs::read_to_string(self.dir.join(format!("{}.json", self.name))).ok()?;
        serde_json::from_str::<TenantStatus>(&text).ok().filter(|s| pid_alive(s.pid))
    }
}

impl Tenant for FileTenant {
    fn name(&self) -> String {
        self.name.clone()
    }
    fn mode(&self) -> Option<String> {
        self.status().map(|s| s.mode)
    }
    fn request_mode(&self, mode: &str) -> Result<(), String> {
        let req = TenantRequest { mode: mode.into(), by: HOLDER.into(), pid: std::process::id(), at: now_s() };
        let path = self.dir.join(format!("{}.request.json", self.name));
        let text = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        match crate::config::write_atomic(&path, &text, Duration::from_secs(2)) {
            Ok(true) => Ok(()),
            Ok(false) => Err(format!("{} is held open", path.display())),
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
    fn gpu_freed(&self) -> bool {
        self.status().is_none_or(|s| s.vram_mb == 0)
    }
    fn pids(&self) -> Vec<u32> {
        self.status().map(|s| std::iter::once(s.pid).chain(s.pids).collect()).unwrap_or_default()
    }
}

/// Every tenant that publishes a status file in `<lock_dir>/tenants`.
pub struct FileTenants {
    dir: PathBuf,
}

impl FileTenants {
    pub fn new(lock_dir: &Path) -> FileTenants {
        FileTenants { dir: lock_dir.join("tenants") }
    }
}

impl Tenants for FileTenants {
    fn all(&self) -> Vec<Box<dyn Tenant>> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else { return Vec::new() };
        let mut names: Vec<String> = rd
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter_map(|n| n.strip_suffix(".json").filter(|s| !s.ends_with(".request") && !s.contains(".tmp")).map(String::from))
            .collect();
        names.sort();
        names.into_iter().filter_map(|n| self.by_name(&n)).collect()
    }
    fn by_name(&self, name: &str) -> Option<Box<dyn Tenant>> {
        let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        ok.then(|| Box::new(FileTenant { dir: self.dir.clone(), name: name.into() }) as Box<dyn Tenant>)
    }
}

// ---------------------------------------------------------------- lock and lease

#[derive(Clone, Debug, Serialize, Deserialize)]
struct LockInfo {
    holder: String,
    pid: u32,
    #[serde(default)]
    start: u64,
    at: u64,
}

fn busy(h: &LockInfo) -> String {
    format!("GPU busy: the pc-gpu lock is held by {} (pid {})", h.holder, h.pid)
}

/// Take the lock file at `path` as `me`. The file is written whole under a unique temp name
/// and hard-linked into place, so it appears complete or not at all, and the link fails if a
/// lock exists. Only the holder of `<path>.takeover` (taken the same way) may delete a lock
/// whose holder isn't `alive`, and only if it still reads exactly as judged; so a fresh lock is
/// never removed as stale. A takeover file older than 10 s was left by a crash and is cleared.
fn take_lock_at(path: &Path, me: &LockInfo, alive: &dyn Fn(&LockInfo) -> bool) -> Result<(), String> {
    let text = serde_json::to_string(me).map_err(|e| e.to_string())?;
    let tmp = path.with_extension(format!("tmp{}-{:x}", me.pid, rand::random::<u64>()));
    let takeover = path.with_extension("takeover");
    std::fs::write(&tmp, &text).map_err(|e| format!("pc-gpu lock: {e}"))?;
    let result = (|| {
        for _ in 0..100 {
            match std::fs::hard_link(&tmp, path) {
                Ok(()) => return Ok(()),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("pc-gpu lock: {e}")),
            }
            let Ok(held_text) = std::fs::read_to_string(path) else { continue };
            match serde_json::from_str::<LockInfo>(&held_text).ok() {
                Some(h) if h.pid == me.pid && h.start == me.start => return Ok(()),
                Some(h) if alive(&h) => return Err(busy(&h)),
                _ => {}
            }
            // Stale: clear it under the takeover file, if it's still the same lock.
            match std::fs::hard_link(&tmp, &takeover) {
                Ok(()) => {
                    if std::fs::read_to_string(path).is_ok_and(|t| t == held_text) {
                        let _ = std::fs::remove_file(path);
                    }
                    let _ = std::fs::remove_file(&takeover);
                }
                Err(_) => {
                    clear_old_takeover(&takeover);
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
        Err("GPU busy: couldn't take the pc-gpu lock".into())
    })();
    let _ = std::fs::remove_file(&tmp);
    result
}

fn older_than_10s(p: &Path) -> bool {
    std::fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(10)))
}

/// A takeover file left by a crash (older than 10 s) is moved to a unique name and checked
/// again there before it's deleted; if a fresh one was moved instead, it's linked back.
fn clear_old_takeover(takeover: &Path) {
    if !older_than_10s(takeover) {
        return;
    }
    let aside = takeover.with_extension(format!("takeover-old{}-{:x}", std::process::id(), rand::random::<u64>()));
    if std::fs::rename(takeover, &aside).is_err() {
        return;
    }
    if !older_than_10s(&aside) {
        let _ = std::fs::hard_link(&aside, takeover);
    }
    let _ = std::fs::remove_file(&aside);
}

/// `<ORCH_HOME>/local-ai/gpu-lease.json` (design doc §7.1): `prior_modes` holds each tenant's mode before we asked it to yield.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Lease {
    pub holder: String,
    pub pid: u32,
    pub prior_modes: BTreeMap<String, String>,
    pub acquired_at: u64,
    pub heartbeat_at: u64,
    pub ttl_s: u64,
    /// The holder's process start time, against pid reuse (0 = unknown).
    #[serde(default)]
    pub start: u64,
}

/// The lease plus the pc-gpu lock plus the tenants we asked to yield.
pub struct Gpu {
    lease_path: PathBuf,
    lock_dir: Option<PathBuf>,
    tenants: Box<dyn Tenants>,
    ttl_s: u64,
}

impl Gpu {
    pub fn new(home: &Path, lock_dir: Option<PathBuf>, tenants: Box<dyn Tenants>, ttl_s: u64) -> Gpu {
        Gpu { lease_path: home.join("local-ai").join("gpu-lease.json"), lock_dir, tenants, ttl_s }
    }

    pub fn lease(&self) -> Option<Lease> {
        serde_json::from_str(&std::fs::read_to_string(&self.lease_path).ok()?).ok()
    }

    fn write_lease(&self, lease: &Lease) -> Result<(), String> {
        if let Some(dir) = self.lease_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(lease).map_err(|e| e.to_string())?;
        match crate::config::write_atomic(&self.lease_path, &text, Duration::from_secs(2)) {
            Ok(true) => Ok(()),
            Ok(false) => Err("the GPU lease file is held open".into()),
            Err(e) => Err(format!("GPU lease: {e}")),
        }
    }

    fn lock_path(&self) -> Option<PathBuf> {
        self.lock_dir.as_ref().map(|d| d.join(LOCK_FILE))
    }

    /// Take the pc-gpu lock. A lock left by a dead process is cleared once; a live holder
    /// other than us means the GPU is busy (a benchmark, another tenant).
    fn take_lock(&self) -> Result<(), String> {
        let Some(path) = self.lock_path() else { return Ok(()) };
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let me = LockInfo { holder: HOLDER.into(), pid: std::process::id(), start: my_start(), at: now_s() };
        take_lock_at(&path, &me, &|h| holder_alive(h.pid, h.start))
    }

    /// Remove the lock only if the process `pid` started at `start` holds it.
    fn release_lock(&self, pid: u32, start: u64) {
        let Some(path) = self.lock_path() else { return };
        let held = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<LockInfo>(&t).ok());
        if held.is_some_and(|h| h.pid == pid && (h.start == start || start == 0 || h.start == 0)) {
            let _ = std::fs::remove_file(&path);
        }
    }

    /// Pids of every tenant, for the game check's exclude list.
    pub fn tenant_pids(&self) -> Vec<u32> {
        self.tenants.all().iter().flat_map(|t| t.pids()).collect()
    }

    /// Custom plan §2 Acquire: lock, record each tenant's mode in the lease, ask them to
    /// yield, and wait for their VRAM to drop. On timeout everything is released and restored.
    pub async fn acquire(&self, yield_timeout: Duration, poll: Duration) -> Result<(), String> {
        if self.lease().is_some_and(|l| l.pid == std::process::id()) {
            return Ok(());
        }
        self.take_lock()?;
        let tenants = self.tenants.all();
        let prior: BTreeMap<String, String> = tenants.iter().filter_map(|t| Some((t.name(), t.mode()?))).collect();
        let now = now_s();
        let lease = Lease { holder: HOLDER.into(), pid: std::process::id(), prior_modes: prior.clone(), acquired_at: now, heartbeat_at: now, ttl_s: self.ttl_s, start: my_start() };
        if let Err(e) = self.write_lease(&lease) {
            self.release_lock(std::process::id(), my_start());
            return Err(e);
        }
        let asked: Vec<&Box<dyn Tenant>> = tenants.iter().filter(|t| prior.get(&t.name()).is_some_and(|m| m != YIELD_MODE)).collect();
        for t in &asked {
            if let Err(e) = t.request_mode(YIELD_MODE) {
                self.release();
                return Err(format!("GPU busy: couldn't ask {} to yield: {e}", t.name()));
            }
        }
        let deadline = tokio::time::Instant::now() + yield_timeout;
        loop {
            let waiting: Vec<String> = tenants.iter().filter(|t| !t.gpu_freed()).map(|t| t.name()).collect();
            if waiting.is_empty() {
                return Ok(());
            }
            if tokio::time::Instant::now() >= deadline {
                self.release();
                return Err(format!("GPU busy: {} didn't free the GPU within {} s", waiting.join(", "), yield_timeout.as_secs()));
            }
            tokio::time::sleep(poll).await;
        }
    }

    /// Custom plan §2 Hold.
    pub fn heartbeat(&self) {
        if let Some(mut l) = self.lease().filter(|l| l.pid == std::process::id()) {
            l.heartbeat_at = now_s();
            let _ = self.write_lease(&l);
        }
    }

    /// Custom plan §2 Release (after the server is unloaded): restore modes, unlock, delete the lease.
    pub fn release(&self) {
        if let Some(l) = self.lease() {
            self.release_lease(&l);
        } else {
            self.release_lock(std::process::id(), my_start());
        }
    }

    fn release_lease(&self, l: &Lease) {
        for (name, mode) in &l.prior_modes {
            if let Some(t) = self.tenants.by_name(name) {
                let _ = t.request_mode(mode);
            }
        }
        self.release_lock(l.pid, l.start);
        let _ = std::fs::remove_file(&self.lease_path);
    }

    /// Custom plan §2 item 4a, at startup: a lease whose holder is dead (or is us, from a
    /// reused pid) or whose heartbeat is older than its ttl is released and its modes restored.
    /// Returns what was cleaned, for the log.
    pub fn cleanup_stale(&self) -> Option<String> {
        let l = self.lease()?;
        let age = now_s().saturating_sub(l.heartbeat_at);
        let stale = l.pid == std::process::id() || !holder_alive(l.pid, l.start) || age > l.ttl_s;
        if !stale {
            return None;
        }
        self.release_lease(&l);
        Some(format!("released a stale GPU lease (pid {}, heartbeat {age} s old); restored {:?}", l.pid, l.prior_modes))
    }
}

// ---------------------------------------------------------------- the real probe

/// Read-only perf counters: `GPU Process Memory(*)\Dedicated Usage` and
/// `GPU Engine(*)\Utilization Percentage`, plus a Toolhelp process snapshot for exe names.
pub struct PdhProbe {
    query: windows_sys::Win32::System::Performance::PDH_HQUERY,
    mem: windows_sys::Win32::System::Performance::PDH_HCOUNTER,
    util: windows_sys::Win32::System::Performance::PDH_HCOUNTER,
}

// SAFETY: PDH handles may be used from any thread; the probe sits behind a Mutex.
unsafe impl Send for PdhProbe {}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

impl PdhProbe {
    pub fn new() -> Option<PdhProbe> {
        use windows_sys::Win32::System::Performance::*;
        // SAFETY: out-pointers to locals; the query is closed in Drop.
        unsafe {
            let mut query = std::ptr::null_mut();
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let (mut mem, mut util) = (std::ptr::null_mut(), std::ptr::null_mut());
            let a = PdhAddEnglishCounterW(query, wide(r"\GPU Process Memory(*)\Dedicated Usage").as_ptr(), 0, &mut mem);
            let b = PdhAddEnglishCounterW(query, wide(r"\GPU Engine(*)\Utilization Percentage").as_ptr(), 0, &mut util);
            if a != 0 || b != 0 {
                PdhCloseQuery(query);
                return None;
            }
            PdhCollectQueryData(query);
            Some(PdhProbe { query, mem, util })
        }
    }

    fn read(&self, counter: windows_sys::Win32::System::Performance::PDH_HCOUNTER) -> Vec<(String, f64)> {
        use windows_sys::Win32::System::Performance::*;
        // SAFETY: the buffer is sized by the first call and outlives the item pointers we read.
        unsafe {
            let (mut size, mut count) = (0u32, 0u32);
            let r = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, std::ptr::null_mut());
            if r != PDH_MORE_DATA || size == 0 {
                return Vec::new();
            }
            let n = (size as usize).div_ceil(std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
            let mut buf: Vec<PDH_FMT_COUNTERVALUE_ITEM_W> = (0..n).map(|_| Default::default()).collect();
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, buf.as_mut_ptr()) != 0 {
                return Vec::new();
            }
            buf.iter()
                .take(count as usize)
                .filter(|i| i.FmtValue.CStatus == 0 && !i.szName.is_null())
                .map(|i| {
                    let len = (0..).take_while(|&k| *i.szName.add(k) != 0).count();
                    (String::from_utf16_lossy(std::slice::from_raw_parts(i.szName, len)), i.FmtValue.Anonymous.doubleValue)
                })
                .collect()
        }
    }
}

impl Drop for PdhProbe {
    fn drop(&mut self) {
        // SAFETY: the query was opened in new().
        unsafe { windows_sys::Win32::System::Performance::PdhCloseQuery(self.query) };
    }
}

/// `pid_1234_luid_..._engtype_3D` → (1234, "3D").
fn parse_instance(name: &str) -> Option<(u32, &str)> {
    let rest = name.strip_prefix("pid_")?;
    let pid = rest.split('_').next()?.parse().ok()?;
    Some((pid, name.rsplit_once("engtype_").map_or("", |(_, t)| t)))
}

/// Sum VRAM per pid; GPU % is the busiest engine type per pid (as Task Manager shows it).
pub fn fold_counters(mem: &[(String, f64)], util: &[(String, f64)], exes: &HashMap<u32, String>) -> Vec<GpuUse> {
    let mut by_pid: BTreeMap<u32, GpuUse> = BTreeMap::new();
    fn entry<'a>(m: &'a mut BTreeMap<u32, GpuUse>, exes: &HashMap<u32, String>, pid: u32) -> &'a mut GpuUse {
        m.entry(pid).or_insert_with(|| GpuUse { pid, exe: exes.get(&pid).cloned().unwrap_or_default(), ..Default::default() })
    }
    for (name, v) in mem {
        if let Some((pid, _)) = parse_instance(name) {
            entry(&mut by_pid, exes, pid).vram += *v as u64;
        }
    }
    let mut per_type: HashMap<(u32, String), f64> = HashMap::new();
    for (name, v) in util {
        if let Some((pid, t)) = parse_instance(name) {
            *per_type.entry((pid, t.to_string())).or_default() += v;
        }
    }
    for ((pid, _), pct) in per_type {
        let u = entry(&mut by_pid, exes, pid);
        u.gpu_pct = u.gpu_pct.max(pct);
    }
    by_pid.into_values().filter(|u| u.pid != 0).collect()
}

impl GpuProbe for PdhProbe {
    fn sample(&mut self) -> Vec<GpuUse> {
        // SAFETY: the query is valid for self's lifetime.
        if unsafe { windows_sys::Win32::System::Performance::PdhCollectQueryData(self.query) } != 0 {
            return Vec::new();
        }
        let exes: HashMap<u32, String> = self.processes().into_iter().collect();
        fold_counters(&self.read(self.mem), &self.read(self.util), &exes)
    }

    fn processes(&mut self) -> Vec<(u32, String)> {
        process_list()
    }
}

/// (pid, exe file name) for every process, from a read-only Toolhelp snapshot.
pub fn process_list() -> Vec<(u32, String)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed below; the entry struct is sized as the API requires.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap, &mut e) != 0;
        while ok {
            let exe: Vec<u16> = e.szExeFile.iter().copied().take_while(|&c| c != 0).collect();
            out.push((e.th32ProcessID, String::from_utf16_lossy(&exe)));
            ok = Process32NextW(snap, &mut e) != 0;
        }
        CloseHandle(snap);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1024 * 1024 * 1024;

    /// The published vectors round-trip through the real structs, so a field rename breaks this.
    #[test]
    fn gpu_lock_vectors_round_trip() {
        fn rt<T: Serialize + serde::de::DeserializeOwned>(v: &serde_json::Value) {
            let back = serde_json::to_value(serde_json::from_value::<T>(v.clone()).unwrap()).unwrap();
            assert_eq!(&back, v);
        }
        let all: serde_json::Value = serde_json::from_str(include_str!("../docs/gpu-lock-vectors.json")).unwrap();
        let f = &all["files"];
        rt::<LockInfo>(&f["pc-gpu.lock"]);
        rt::<Lease>(&f["gpu-lease.json"]);
        rt::<TenantStatus>(&f["tenants/example-tenant.json"]);
        rt::<TenantRequest>(&f["tenants/example-tenant.request.json"]);
    }

    fn use_(pid: u32, exe: &str, vram: u64, pct: f64) -> GpuUse {
        GpuUse { pid, exe: exe.into(), vram, gpu_pct: pct }
    }

    #[test]
    fn game_thresholds_are_over_2_gb_or_over_15_percent() {
        let none = HashSet::new();
        assert_eq!(detect_game(&[use_(7, "a.exe", 2 * GB, 15.0)], &[], &[], &none), None, "at the line is not a game");
        assert_eq!(detect_game(&[use_(7, "a.exe", 2 * GB + 1, 0.0)], &[], &[], &none).as_deref(), Some("a.exe"));
        assert_eq!(detect_game(&[use_(7, "b.exe", 0, 15.1)], &[], &[], &none).as_deref(), Some("b.exe"));
        assert_eq!(detect_game(&[use_(7, "", 3 * GB, 0.0)], &[], &[], &none).as_deref(), Some("pid 7"));
        let ours: HashSet<u32> = [7].into();
        assert_eq!(detect_game(&[use_(7, "llama-server.exe", 12 * GB, 99.0)], &[], &[], &ours), None, "our server and tenants are excluded");
    }

    #[test]
    fn listed_game_counts_even_when_idle() {
        let games = vec!["Game.EXE".to_string()];
        let procs = vec![(1, "explorer.exe".to_string()), (9, "game.exe".into())];
        assert_eq!(detect_game(&[], &procs, &games, &HashSet::new()).as_deref(), Some("game.exe"));
        assert_eq!(detect_game(&[], &procs[..1], &games, &HashSet::new()), None);
    }

    #[test]
    fn counters_fold_per_pid() {
        let mem = vec![("pid_10_luid_0x0_0x1_phys_0".to_string(), 3.0e9), ("pid_10_luid_0x0_0x2_phys_0".into(), 1.0e9), ("bogus".into(), 9.0)];
        let util = vec![
            ("pid_10_luid_0x0_phys_0_eng_0_engtype_3D".to_string(), 10.0),
            ("pid_10_luid_0x0_phys_0_eng_1_engtype_3D".into(), 8.0),
            ("pid_10_luid_0x0_phys_0_eng_2_engtype_Copy".into(), 12.0),
            ("pid_11_luid_0x0_phys_0_eng_0_engtype_3D".into(), 1.0),
        ];
        let exes: HashMap<u32, String> = [(10, "g.exe".to_string())].into();
        let got = fold_counters(&mem, &util, &exes);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], use_(10, "g.exe", 4_000_000_000, 18.0), "3D engines add up; busiest type wins");
        assert_eq!(got[1].pid, 11);
    }

    fn lock_race(rounds: usize, stale_first: bool) {
        let dir = std::env::temp_dir().join(format!("orch-ls5-lockrace-{}-{:x}", std::process::id(), rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(LOCK_FILE);
        for round in 0..rounds {
            let _ = std::fs::remove_file(&path);
            if stale_first {
                std::fs::write(&path, r#"{"holder":"gone","pid":1,"start":1,"at":1}"#).unwrap();
            }
            let barrier = std::sync::Arc::new(std::sync::Barrier::new(7));
            // A reader spinning on the lock never sees it empty or half-written.
            let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let observer = {
                let (b, p, done) = (barrier.clone(), path.clone(), done.clone());
                std::thread::spawn(move || {
                    b.wait();
                    let mut torn = 0;
                    while !done.load(std::sync::atomic::Ordering::SeqCst) {
                        if let Ok(t) = std::fs::read_to_string(&p) {
                            torn += usize::from(serde_json::from_str::<LockInfo>(&t).is_err());
                        }
                    }
                    torn
                })
            };
            let wins: Vec<bool> = (0..6u32)
                .map(|i| {
                    let (b, p) = (barrier.clone(), path.clone());
                    std::thread::spawn(move || {
                        let me = LockInfo { holder: format!("t{i}"), pid: 100 + i, start: 7, at: 1 };
                        b.wait();
                        take_lock_at(&p, &me, &|h| h.pid != 1).is_ok()
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|h| h.join().unwrap())
                .collect();
            done.store(true, std::sync::atomic::Ordering::SeqCst);
            assert_eq!(observer.join().unwrap(), 0, "round {round}: a reader saw a torn lock file");
            assert_eq!(wins.iter().filter(|w| **w).count(), 1, "round {round}: exactly one holder, got {wins:?}");
        }
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert_eq!(left, [std::ffi::OsString::from(LOCK_FILE)], "no temp or aside files left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Racing takers on a free lock: one wins (a half-written lock never reads as stale).
    #[test]
    fn lock_race_on_a_free_lock_has_one_winner() {
        lock_race(100, false);
    }

    /// Racing takers on a dead holder's lock: one wins (a fresh lock is never removed as stale).
    #[test]
    fn lock_race_on_a_stale_lock_has_one_winner() {
        lock_race(100, true);
    }

    #[test]
    fn holder_identity_survives_pid_reuse() {
        let me = std::process::id();
        let start = my_start();
        assert!(start != 0 && holder_alive(me, start));
        assert!(!holder_alive(me, start + 1), "same pid, another start time: a different process");
        assert!(holder_alive(me, 0), "no start recorded: pid only");
        assert!(!holder_alive(0, 0) && process_start(0).is_none());
    }

    /// The real counters, read-only. Run by hand: `cargo test pdh_probe_reads -- --ignored`.
    #[test]
    #[ignore]
    fn pdh_probe_reads() {
        let mut p = PdhProbe::new().expect("pdh query");
        std::thread::sleep(Duration::from_millis(500));
        let s = p.sample();
        eprintln!("{} GPU processes; top: {:?}", s.len(), s.iter().max_by_key(|u| u.vram));
        assert!(!p.processes().is_empty());
    }
}
