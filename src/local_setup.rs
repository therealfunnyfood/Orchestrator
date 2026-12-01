//! The local AI setup thread's helpers (docs/local-ai-design.md §7, §8 item 4; the thread's
//! brief is docs/local-ai/setup-playbook.md).
//!
//! Everything that downloads, installs or runs the GPU takes an [`Approved`], and only the
//! window can mint one ([`Approved::by_window`] needs a `WindowSeal`, which only main.rs's
//! window module builds). Agents, HTTP and the shared token can't. Hardware detection and
//! the server.toml writer are read-only / local-file only and need no approval.

use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// The setup thread's brief, shipped in the binary.
pub const PLAYBOOK: &str = include_str!("../docs/local-ai/setup-playbook.md");
/// The setup thread's name (it runs on Claude, never on a local model).
pub const SETUP_THREAD: &str = "local-setup";
/// The largest file a download may be (a 35B Q4 GGUF is about 21 GB).
pub const MAX_DOWNLOAD: u64 = 64 << 30;
/// Official sources only (playbook §0). Redirect targets are checked by the SHA-256.
pub const DOWNLOAD_HOSTS: [&str; 4] = ["github.com", "huggingface.co", "objects.githubusercontent.com", "release-assets.githubusercontent.com"];
/// Flags the supervisor adds itself (random port, per-launch key, loopback): never in server.toml.
const SUPERVISOR_FLAGS: [&str; 5] = ["--host", "--port", "--api-key", "--api-key-file", "--path"];
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `<ORCH_HOME>/local-ai`: everything the setup thread writes lives under it.
pub fn local_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("local-ai")
}

/// `rel` under `<data_dir>/local-ai`, refusing absolute paths, `..`, drive prefixes and
/// anything that resolves (through a link) outside it.
pub fn confined(data_dir: &Path, rel: &str) -> Result<PathBuf, String> {
    let rel = rel.trim().replace('\\', "/");
    let p = Path::new(&rel);
    if rel.is_empty() || !p.components().all(|c| matches!(c, Component::Normal(_))) || rel.contains(':') {
        return Err(format!("{rel:?} must be a plain relative path under local-ai/ (no .., no drive, no root)"));
    }
    let root = local_dir(data_dir);
    let full = root.join(p);
    // A link inside local-ai/ must not lead out of it: check the deepest existing ancestor.
    let mut probe = full.as_path();
    while !probe.exists() {
        match probe.parent() {
            Some(q) => probe = q,
            None => break,
        }
    }
    if let (Ok(r), Ok(q)) = (std::fs::canonicalize(&root), std::fs::canonicalize(probe)) {
        if !q.starts_with(&r) {
            return Err(format!("{rel:?} leads outside local-ai/"));
        }
    }
    Ok(full)
}

// ---------------------------------------------------------------- approval

/// What the user approves: one exact download, or one GPU run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    Download(DownloadRequest),
    /// A GPU-heavy run (benchmark, cache check); `what` is what the user read.
    Gpu { what: String },
}

/// Proof the user approved one [`Action`] in the window. The field is private: the only
/// constructor takes a `WindowSeal`.
#[derive(Debug)]
pub struct Approved {
    action: Action,
}

impl Approved {
    /// The window's Approve click (handle_ipc op "local_ai_req" only).
    pub fn by_window(_seal: &crate::WindowSeal, action: Action) -> Approved {
        Approved { action }
    }

    pub fn action(&self) -> &Action {
        &self.action
    }

    fn gpu(&self) -> Result<(), String> {
        match self.action {
            Action::Gpu { .. } => Ok(()),
            _ => Err("this needs the user's approval of a GPU run".into()),
        }
    }
}

// ---------------------------------------------------------------- downloads

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DownloadRequest {
    pub url: String,
    /// Lowercase hex SHA-256 from the release checksum or the Hugging Face LFS hash.
    pub sha256: String,
    pub size: u64,
    /// Where it goes, relative to local-ai/ (e.g. "models/x.gguf", "bin/b6100/llama.zip").
    pub dest: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub licence: String,
}

fn url_host(url: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.contains('@') {
        return None;
    }
    Some((scheme, authority))
}

/// https on an official host. In test builds also http on 127.0.0.1 (the fake file server).
pub fn url_allowed(url: &str) -> bool {
    let Some((scheme, authority)) = url_host(url) else { return false };
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if cfg!(test) && scheme == "http" && authority.split(':').next() == Some("127.0.0.1") {
        return true;
    }
    scheme == "https" && DOWNLOAD_HOSTS.iter().any(|h| authority.eq_ignore_ascii_case(h))
}

impl DownloadRequest {
    /// Checked before the user is asked, and again before the download.
    pub fn validate(&self, data_dir: &Path) -> Result<PathBuf, String> {
        if !url_allowed(&self.url) {
            return Err(format!("{} isn't an official https source (allowed: {})", self.url, DOWNLOAD_HOSTS.join(", ")));
        }
        if self.sha256.len() != 64 || !self.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("sha256 must be the 64-hex-digit SHA-256 from the release checksum or the HF LFS hash".into());
        }
        if self.size == 0 || self.size > MAX_DOWNLOAD {
            return Err(format!("size must be 1 byte to {} GB", MAX_DOWNLOAD >> 30));
        }
        let top = self.dest.replace('\\', "/");
        if !(top.starts_with("bin/") || top.starts_with("models/")) {
            return Err("dest must be under bin/ or models/".into());
        }
        let full = confined(data_dir, &self.dest)?;
        if full.exists() {
            return Err(format!("{} already exists: delete it first or pick another name", self.dest));
        }
        Ok(full)
    }
}

/// SHA-256 of a file, lowercase hex.
pub fn sha256_file(p: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(p).map_err(|e| format!("open {}: {e}", p.display()))?;
    let mut h = Sha256::new();
    std::io::copy(&mut std::io::BufReader::with_capacity(1 << 20, &mut f), &mut h).map_err(|e| format!("read {}: {e}", p.display()))?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Download `approved`'s file to `<dest>.part` (hidden curl.exe), check size and SHA-256,
/// then rename it into place. On any mismatch the part file is deleted.
pub fn download(approved: &Approved, data_dir: &Path, timeout: Duration) -> Result<PathBuf, String> {
    let Action::Download(req) = approved.action() else { return Err("this needs the user's approval of a download".into()) };
    let dest = req.validate(data_dir)?;
    let part = dest.with_file_name(format!("{}.part", dest.file_name().and_then(|n| n.to_str()).unwrap_or("download")));
    std::fs::create_dir_all(dest.parent().ok_or("no parent")?).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&part);
    let proto = if req.url.starts_with("https://") { "=https" } else { "=http" };
    let curl = std::env::var_os("SystemRoot").map(|r| PathBuf::from(r).join("System32").join("curl.exe")).unwrap_or_else(|| "curl.exe".into());
    let mut c = Command::new(curl);
    c.args(["-sS", "--fail", "-L", "--max-redirs", "5", "--proto", proto, "--proto-redir", proto, "--max-filesize"])
        .arg(req.size.to_string())
        .arg("-o")
        .arg(&part)
        .arg("--")
        .arg(&req.url);
    let out = run_hidden(c, timeout);
    let fail = |msg: String| {
        let _ = std::fs::remove_file(&part);
        Err(msg)
    };
    match out {
        Ok((true, _, _)) => {}
        Ok((false, _, err)) => return fail(format!("download failed: {}", err.trim())),
        Err(e) => return fail(e),
    }
    let len = std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0);
    if len != req.size {
        return fail(format!("size mismatch: got {len} bytes, expected {}; deleted it", req.size));
    }
    let got = sha256_file(&part)?;
    if !got.eq_ignore_ascii_case(&req.sha256) {
        return fail(format!("SHA-256 mismatch: got {got}, expected {}; deleted it. Stop and tell the user", req.sha256));
    }
    std::fs::rename(&part, &dest).map_err(|e| format!("rename: {e}"))?;
    Ok(dest)
}

/// Run a child with no window, stdin closed, killed after `timeout`. (ok, stdout, stderr).
fn run_hidden(mut c: Command, timeout: Duration) -> Result<(bool, String, String), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("start: {e}"))?;
    let (mut so, mut se) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let a = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = so.read_to_string(&mut s);
        s
    });
    let b = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = se.read_to_string(&mut s);
        s
    });
    let start = Instant::now();
    let status = loop {
        if let Some(st) = child.try_wait().map_err(|e| e.to_string())? {
            break st;
        }
        if start.elapsed() > timeout {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("timed out after {} s", timeout.as_secs()));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    Ok((status.success(), a.join().unwrap_or_default(), b.join().unwrap_or_default()))
}

// ---------------------------------------------------------------- server.toml

/// `<ORCH_HOME>/local-ai/server.toml`, read by the supervisor (slice 5). Flat keys only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ServerToml {
    /// Under local-ai/ (relative, e.g. "bin/b6100/llama-server.exe").
    pub exe: String,
    /// Model and tuning flags; never --host/--port/--api-key (the supervisor adds them).
    pub args: Vec<String>,
    pub idle_unload_s: u64,
    pub games: Vec<String>,
    pub lock_dir: Option<String>,
    pub health_path: String,
}

fn toml_str(s: &str) -> String {
    let mut o = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 || c == '\u{7f}' => o.push_str(&format!("\\u{:04X}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

fn toml_list(v: &[String]) -> String {
    format!("[{}]", v.iter().map(|s| toml_str(s)).collect::<Vec<_>>().join(", "))
}

/// Validate and write server.toml (atomically). The exe must sit under local-ai/; the file
/// always lands at `<data_dir>/local-ai/server.toml`. Returns its path.
pub fn write_server_toml(data_dir: &Path, cfg: &ServerToml) -> Result<PathBuf, String> {
    let exe = confined(data_dir, &cfg.exe)?;
    for a in &cfg.args {
        let flag = a.split('=').next().unwrap_or("").trim().to_ascii_lowercase();
        if SUPERVISOR_FLAGS.contains(&flag.as_str()) {
            return Err(format!("{flag} isn't allowed in args: the supervisor sets host, port and key itself"));
        }
    }
    if !cfg.health_path.starts_with('/') || cfg.health_path.contains("://") {
        return Err("health_path must be a path like /health".into());
    }
    if !(30..=86_400).contains(&cfg.idle_unload_s) {
        return Err("idle_unload_s must be 30 to 86400".into());
    }
    if let Some(l) = &cfg.lock_dir {
        if !Path::new(l).is_absolute() {
            return Err("lock_dir must be an absolute path".into());
        }
    }
    let mut t = String::from("# Written by the local AI setup thread. Read by the app's server supervisor.\n");
    t += &format!("exe = {}\n", toml_str(&exe.to_string_lossy()));
    t += &format!("args = {}\n", toml_list(&cfg.args));
    t += &format!("idle_unload_s = {}\n", cfg.idle_unload_s);
    t += &format!("games = {}\n", toml_list(&cfg.games));
    if let Some(l) = &cfg.lock_dir {
        t += &format!("lock_dir = {}\n", toml_str(l));
    }
    t += &format!("health_path = {}\n", toml_str(&cfg.health_path));
    let dir = local_dir(data_dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join("server.toml");
    let tmp = dir.join("server.toml.tmp");
    std::fs::write(&tmp, t).map_err(|e| format!("write server.toml: {e}"))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("write server.toml: {e}"))?;
    Ok(path)
}

// ---------------------------------------------------------------- hardware

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vram_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Hardware {
    pub os: String,
    pub cpu: String,
    pub cores: u32,
    pub ram_bytes: u64,
    pub gpus: Vec<Gpu>,
}

/// Read-only CIM and registry queries (playbook §1). The registry's qwMemorySize is the
/// real VRAM; AdapterRAM caps at 4 GB.
const DETECT_PS: &str = r#"$ErrorActionPreference='SilentlyContinue'
$os=Get-CimInstance Win32_OperatingSystem; $cs=Get-CimInstance Win32_ComputerSystem; $p=@(Get-CimInstance Win32_Processor)
$reg=@(Get-ItemProperty 'HKLM:\SYSTEM\CurrentControlSet\Control\Class\{4d36e968-e325-11ce-bfc1-08002be10318}\0*' | Where-Object { $_.'HardwareInformation.qwMemorySize' } | ForEach-Object { @{name=[string]$_.DriverDesc; vram=[uint64]$_.'HardwareInformation.qwMemorySize'} })
$gpus=@(Get-CimInstance Win32_VideoController | ForEach-Object { $n=[string]$_.Name; $r=$reg | Where-Object { $_.name -eq $n } | Select-Object -First 1; @{name=$n; vram=$(if ($r) { $r.vram } else { [uint64]$_.AdapterRAM })} })
@{os=[string]$os.Caption; cpu=[string]$p[0].Name; cores=[int]($p | Measure-Object NumberOfCores -Sum).Sum; ram=[uint64]$cs.TotalPhysicalMemory; gpus=$gpus} | ConvertTo-Json -Depth 4 -Compress"#;

/// Parse DETECT_PS's JSON.
pub fn parse_hardware(json: &str) -> Result<Hardware, String> {
    let v: Value = serde_json::from_str(json.trim()).map_err(|e| format!("hardware JSON: {e}"))?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let n = |x: Option<&Value>| x.and_then(Value::as_u64).unwrap_or(0);
    // ConvertTo-Json writes a one-item array as a bare object.
    let gpus = match v.get("gpus") {
        Some(Value::Array(a)) => a.clone(),
        Some(o @ Value::Object(_)) => vec![o.clone()],
        _ => vec![],
    };
    Ok(Hardware {
        os: s("os"),
        cpu: s("cpu"),
        cores: n(v.get("cores")) as u32,
        ram_bytes: n(v.get("ram")),
        gpus: gpus.iter().map(|g| Gpu { name: g.get("name").and_then(Value::as_str).unwrap_or("").trim().into(), vram_bytes: n(g.get("vram")) }).collect(),
    })
}

/// Detect this PC's hardware: one hidden, non-elevated PowerShell running read-only queries.
pub fn detect_hardware() -> Result<Hardware, String> {
    let mut c = Command::new("powershell.exe");
    c.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-Command", DETECT_PS]);
    match run_hidden(c, Duration::from_secs(60))? {
        (true, out, _) => parse_hardware(&out),
        (false, _, err) => Err(format!("hardware query failed: {}", err.trim())),
    }
}

/// The playbook §2 tier from the largest GPU's VRAM ("T0".."T4").
pub fn tier(hw: &Hardware) -> &'static str {
    let gb = hw.gpus.iter().map(|g| g.vram_bytes).max().unwrap_or(0) as f64 / (1u64 << 30) as f64;
    match gb {
        g if g >= 31.5 => "T4",
        g if g >= 23.5 => "T3",
        g if g >= 15.5 => "T2",
        g if g >= 7.5 => "T1",
        _ => "T0",
    }
}

// ---------------------------------------------------------------- benchmark + cache check

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Bench {
    /// (prompt tokens, tok/s) per prefill size.
    pub pp: Vec<(u64, f64)>,
    /// (generated tokens, tok/s).
    pub tg: Vec<(u64, f64)>,
}

/// Parse `llama-bench -o json`.
pub fn parse_bench(json: &str) -> Result<Bench, String> {
    let v: Vec<Value> = serde_json::from_str(json.trim()).map_err(|e| format!("llama-bench JSON: {e}"))?;
    let mut b = Bench::default();
    for r in &v {
        let (p, g) = (r.get("n_prompt").and_then(Value::as_u64).unwrap_or(0), r.get("n_gen").and_then(Value::as_u64).unwrap_or(0));
        let ts = r.get("avg_ts").and_then(Value::as_f64).ok_or("llama-bench row without avg_ts")?;
        match (p, g) {
            (p, 0) if p > 0 => b.pp.push((p, ts)),
            (0, g) if g > 0 => b.tg.push((g, ts)),
            _ => {}
        }
    }
    if b.pp.is_empty() && b.tg.is_empty() {
        return Err("llama-bench reported no results".into());
    }
    Ok(b)
}

/// Run llama-bench (hidden) on a model under local-ai/. GPU-heavy: needs an approved GPU run.
pub fn benchmark(approved: &Approved, data_dir: &Path, exe: &str, gguf: &str, extra: &[String], timeout: Duration) -> Result<Bench, String> {
    approved.gpu()?;
    let (exe, gguf) = (confined(data_dir, exe)?, confined(data_dir, gguf)?);
    let mut c = Command::new(exe);
    c.args(["-m"]).arg(gguf).args(["-p", "512,4096,16384", "-n", "128", "-fa", "1", "-o", "json"]).args(extra);
    match run_hidden(c, timeout)? {
        (true, out, _) => parse_bench(&out),
        (false, _, err) => Err(format!("llama-bench failed: {}", crate::vault::redact_clip(&err, crate::vault::Shape::OneLine, crate::vault::Cut::Chars(400)).0)),
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct CacheCheck {
    pub first_ms: u64,
    pub second_ms: u64,
    /// The cached time-to-first-token is under 15% of the cold one (playbook §6).
    pub ok: bool,
}

/// One POST /v1/messages over plain HTTP to a loopback server; time to the first response byte.
async fn ttft(port: u16, key: &str, body: &str, timeout: Duration) -> Result<Duration, String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let go = async {
        let mut s = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.map_err(|e| format!("connect: {e}"))?;
        let req = format!(
            "POST /v1/messages HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nx-api-key: {key}\r\nanthropic-version: 2023-06-01\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        let t = Instant::now();
        s.write_all(req.as_bytes()).await.map_err(|e| e.to_string())?;
        let mut b = [0u8; 1];
        s.read_exact(&mut b).await.map_err(|e| format!("no response: {e}"))?;
        Ok::<_, String>(t.elapsed())
    };
    tokio::time::timeout(timeout, go).await.map_err(|_| "the server didn't answer in time".to_string())?
}

/// Send the same long prompt twice: the second time-to-first-token must be under 15% of the
/// first, or prompt caching is broken. Loopback only; needs an approved GPU run.
pub async fn cache_check(approved: &Approved, port: u16, key: &str, model: &str, prompt: &str, timeout: Duration) -> Result<CacheCheck, String> {
    approved.gpu()?;
    if key.contains(['\r', '\n']) {
        return Err("bad key".into());
    }
    let body = serde_json::json!({"model": model, "max_tokens": 16, "stream": true, "messages": [{"role": "user", "content": prompt}]}).to_string();
    let first = ttft(port, key, &body, timeout).await?;
    let second = ttft(port, key, &body, timeout).await?;
    Ok(CacheCheck { first_ms: first.as_millis() as u64, second_ms: second.as_millis() as u64, ok: second.as_secs_f64() < 0.15 * first.as_secs_f64() })
}

/// The brief the setup thread starts with: the playbook plus where this app keeps things.
pub fn setup_brief(data_dir: &Path) -> String {
    format!(
        "You are the local AI setup thread. Follow this playbook step by step. ORCH_HOME/local-ai is {}.\n\
Use the app tool local_ai_request for every download (action download: url, sha256, size, dest under bin/ or models/) \
and every GPU run (action benchmark or cache_check): the app asks the user, checks the SHA-256 and runs it hidden. \
Never download or run the GPU any other way. Write server.toml with local_ai_request action server_toml.\n\n{PLAYBOOK}",
        local_dir(data_dir).display()
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Write;

    pub fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join("orch-scratch").join(format!("lsetup-{tag}-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn seal() -> crate::WindowSeal {
        crate::test_seal()
    }

    /// A 127.0.0.1 file server: serves `body` for any GET and counts requests.
    pub fn file_server(body: Vec<u8>) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                let mut buf = [0u8; 4096];
                let _ = s.read(&mut buf);
                h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(&body);
            }
        });
        (port, hits)
    }

    pub fn hex(b: &[u8]) -> String {
        Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect()
    }

    pub fn req(port: u16, body: &[u8], sha: &str, dest: &str) -> DownloadRequest {
        DownloadRequest { url: format!("http://127.0.0.1:{port}/m.gguf"), sha256: sha.into(), size: body.len() as u64, dest: dest.into(), ..Default::default() }
    }

    #[test]
    fn download_checks_the_sha256_and_deletes_a_mismatch() {
        let home = scratch("dl");
        let body = b"fake gguf bytes 0123456789".to_vec();
        let (port, hits) = file_server(body.clone());
        let ok = Approved::by_window(&seal(), Action::Download(req(port, &body, &hex(&body), "models/a.gguf")));
        let p = download(&ok, &home, Duration::from_secs(30)).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), body);
        assert_eq!(p, local_dir(&home).join("models").join("a.gguf"));
        // A wrong hash: nothing is left behind, not even the part file.
        let bad = Approved::by_window(&seal(), Action::Download(req(port, &body, &hex(b"other"), "models/b.gguf")));
        let e = download(&bad, &home, Duration::from_secs(30)).unwrap_err();
        assert!(e.contains("SHA-256 mismatch"), "{e}");
        assert!(!local_dir(&home).join("models/b.gguf").exists() && !local_dir(&home).join("models/b.gguf.part").exists());
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
        // A GPU approval is not a download approval.
        let gpu = Approved::by_window(&seal(), Action::Gpu { what: "bench".into() });
        assert!(download(&gpu, &home, Duration::from_secs(5)).is_err());
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 2);
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn download_requests_are_validated() {
        let home = scratch("val");
        let sha = "a".repeat(64);
        let r = |url: &str, dest: &str| DownloadRequest { url: url.into(), sha256: sha.clone(), size: 10, dest: dest.into(), ..Default::default() };
        assert!(r("https://huggingface.co/x/y/resolve/main/m.gguf", "models/m.gguf").validate(&home).is_ok());
        assert!(r("https://github.com/ggml-org/llama.cpp/releases/download/b1/x.zip", "bin/b1/x.zip").validate(&home).is_ok());
        for bad in ["http://huggingface.co/m", "https://evil.example/m", "https://huggingface.co.evil.example/m", "https://user@huggingface.co/m", "file:///c:/x", "http://127.0.0.2/m"] {
            assert!(r(bad, "models/m.gguf").validate(&home).is_err(), "{bad}");
        }
        for bad in ["../x.gguf", "models/../../x", "C:/x.gguf", "/models/x", "models", "other/x", "models\\..\\..\\x"] {
            assert!(r("https://huggingface.co/m", bad).validate(&home).is_err(), "{bad}");
        }
        let mut short = r("https://huggingface.co/m", "models/m.gguf");
        short.sha256 = "abc".into();
        assert!(short.validate(&home).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn server_toml_is_confined_and_has_only_the_agreed_keys() {
        let home = scratch("toml");
        let mut cfg = ServerToml {
            exe: "bin/b1/llama-server.exe".into(),
            args: vec!["-m".into(), "C:\\m \"q\".gguf".into(), "-c".into(), "65536".into()],
            idle_unload_s: 600,
            games: vec!["game.exe".into()],
            lock_dir: None,
            health_path: "/health".into(),
        };
        let p = write_server_toml(&home, &cfg).unwrap();
        assert_eq!(p, local_dir(&home).join("server.toml"));
        let t = std::fs::read_to_string(&p).unwrap();
        let keys: Vec<&str> = t.lines().filter(|l| !l.starts_with('#')).map(|l| l.split(" = ").next().unwrap()).collect();
        assert_eq!(keys, ["exe", "args", "idle_unload_s", "games", "health_path"]);
        assert!(t.contains(r#""C:\\m \"q\".gguf""#), "{t}");
        // The exe must stay under local-ai/.
        for bad in ["../evil.exe", "C:/Windows/System32/cmd.exe", "bin/../../evil.exe", "\\\\server\\share\\x.exe"] {
            cfg.exe = bad.into();
            assert!(write_server_toml(&home, &cfg).is_err(), "{bad}");
        }
        cfg.exe = "bin/b1/llama-server.exe".into();
        for flag in ["--host", "--port=1", "--API-KEY"] {
            let mut c = cfg.clone();
            c.args.push(flag.into());
            assert!(write_server_toml(&home, &c).is_err(), "{flag}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn hardware_json_parses_and_tiers() {
        let one = r#"{"os":"Microsoft Windows 11 Pro","cpu":"AMD Ryzen 7","cores":8,"ram":34359738368,"gpus":{"name":"AMD Radeon RX 9070 XT","vram":17095983104}}"#;
        let hw = parse_hardware(one).unwrap();
        assert_eq!((hw.cores, hw.ram_bytes, hw.gpus.len()), (8, 34359738368, 1));
        assert_eq!(tier(&hw), "T2");
        let two = r#"{"os":"x","cpu":"y","cores":4,"ram":1,"gpus":[{"name":"iGPU","vram":536870912},{"name":"RTX","vram":25769803776}]}"#;
        assert_eq!(tier(&parse_hardware(two).unwrap()), "T3");
        assert_eq!(tier(&parse_hardware(r#"{"gpus":[]}"#).unwrap()), "T0");
        assert!(parse_hardware("not json").is_err());
    }

    /// The real query (read-only, hidden). Ignored by default: it reads this PC.
    #[test]
    #[ignore]
    fn detect_hardware_live() {
        let hw = detect_hardware().unwrap();
        assert!(hw.cores > 0 && hw.ram_bytes > 0, "{hw:?}");
    }

    #[test]
    fn benchmark_runs_hidden_with_a_gpu_approval_only() {
        let home = scratch("bench");
        let bin = local_dir(&home).join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("out.json"), r#"[{"n_prompt":512,"n_gen":0,"avg_ts":420.5},{"n_prompt":0,"n_gen":128,"avg_ts":37.2}]"#).unwrap();
        // The fake runtime: prints the canned JSON.
        std::fs::write(bin.join("fake-bench.cmd"), "@type \"%~dp0out.json\"\r\n").unwrap();
        std::fs::write(local_dir(&home).join("m.gguf"), b"x").unwrap();
        let dl = Approved::by_window(&seal(), Action::Download(DownloadRequest::default()));
        assert!(benchmark(&dl, &home, "bin/fake-bench.cmd", "m.gguf", &[], Duration::from_secs(20)).is_err());
        let gpu = Approved::by_window(&seal(), Action::Gpu { what: "bench".into() });
        let b = benchmark(&gpu, &home, "bin/fake-bench.cmd", "m.gguf", &[], Duration::from_secs(20)).unwrap();
        assert_eq!(b.pp, vec![(512, 420.5)]);
        assert_eq!(b.tg, vec![(128, 37.2)]);
        assert!(benchmark(&gpu, &home, "../x.cmd", "m.gguf", &[], Duration::from_secs(5)).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }

    #[tokio::test]
    async fn cache_check_compares_cold_and_warm_ttft() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            for delay in [600u64, 20] {
                let (mut s, _) = l.accept().await.unwrap();
                let mut b = vec![0u8; 8192];
                let _ = s.read(&mut b).await;
                tokio::time::sleep(Duration::from_millis(delay)).await;
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").await;
            }
        });
        let gpu = Approved::by_window(&seal(), Action::Gpu { what: "cache".into() });
        let c = cache_check(&gpu, port, "k", "m", "hello", Duration::from_secs(10)).await.unwrap();
        assert!(c.ok && c.first_ms >= 500, "{c:?}");
        let dl = Approved::by_window(&seal(), Action::Download(DownloadRequest::default()));
        assert!(cache_check(&dl, port, "k", "m", "hello", Duration::from_secs(2)).await.is_err());
    }

    #[test]
    fn the_brief_ships_the_playbook() {
        let b = setup_brief(Path::new("C:/scratch"));
        assert!(b.contains("# Local AI setup playbook") && b.contains("local_ai_request"));
    }
}
