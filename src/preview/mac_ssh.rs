//! Device preview, the user's own Mac over SSH (docs/device-preview-design.md §1d, S8).
//!
//! - The system `ssh`/`scp`, key auth only: `BatchMode=yes` (never a password prompt),
//!   `StrictHostKeyChecking=yes` (a new host key is never accepted for the user).
//! - Host and user pass a fail-closed allowlist (`host_ok`, `user_ok`; never a leading `-`), and
//!   `--` ends the options before the destination for ssh and scp alike.
//! - The remote side only ever runs a command from the fixed table (`Remote`); the only value
//!   in it is the simulator udid, which is a checked UUID (`Udid`). Nothing an agent or the user
//!   types becomes remote command text.
//! - The stream is one long-lived hidden ssh in its own `Job` (Windows' OpenSSH has no
//!   ControlMaster), killed on stop, on a new start, when the panel stops asking for frames
//!   (`IDLE`) and with the app (the job closes with the process).
//! - The panel reads frames from `/api/v1/preview/<ws>/frame` with the stream's own key (fresh
//!   from the OS RNG on every start, handed only to the main window), never the shared token.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// The largest frame relayed (§1d); a bigger one ends the stream.
pub const FRAME_MAX: usize = 2 * 1024 * 1024;
/// About how often the remote loop takes a screenshot.
pub const FPS: u8 = 2;
/// The stream stops when the panel hasn't fetched a frame for this long (closed, reloaded).
pub const IDLE: Duration = Duration::from_secs(20);
/// Where builds go on the Mac (under the remote home; fixed).
const REMOTE_DIR: &str = ".orchestrator-preview";
const STDERR_MAX: usize = 4096;

/// The fixed options, always before `--`: key auth only, never a new host key accepted.
pub const SSH_OPTS: [&str; 6] = ["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o", "ConnectTimeout=10"];

/// A host name, IPv4 or bracketed IPv6 literal (§1d). Never starts with `-`.
pub fn host_ok(h: &str) -> bool {
    let name = h.len() <= 253
        && h.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric())
        && h.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let v6 = h.len() <= 47
        && h.strip_prefix('[').and_then(|r| r.strip_suffix(']')).is_some_and(|i| i.contains(':') && i.bytes().all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.'));
    name || v6
}

/// A Mac account name (§1d). Never starts with `-`.
pub fn user_ok(u: &str) -> bool {
    u.len() <= 32 && u.bytes().next().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_') && u.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'-')
}

/// A simulator udid: a UUID (8-4-4-4-12 hex).
pub fn udid_ok(u: &str) -> bool {
    let parts: Vec<&str> = u.split('-').collect();
    parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// A checked `user@host`: only `Dest::new` builds one.
#[derive(Clone, Debug)]
pub struct Dest {
    user: String,
    host: String,
}

impl Dest {
    pub fn new(user: &str, host: &str) -> Result<Dest, String> {
        if host.is_empty() || user.is_empty() {
            return Err("Set the Mac's host and user first (Device preview, Mac over SSH)".into());
        }
        if !host_ok(host) {
            return Err("mac host: a host name or IP address (letters, digits, '.', '-'; not starting with '-')".into());
        }
        if !user_ok(user) {
            return Err("mac user: letters, digits, '_', '.', '-' (not starting with '-')".into());
        }
        Ok(Dest { user: user.into(), host: host.into() })
    }

    /// For ssh: `user@host` (an IPv6 literal without its brackets).
    fn ssh(&self) -> String {
        format!("{}@{}", self.user, self.host.trim_start_matches('[').trim_end_matches(']'))
    }

    pub fn label(&self) -> String {
        format!("{}@{}", self.user, self.host)
    }
}

/// A checked simulator udid (`udid_ok`).
#[derive(Clone, Debug)]
pub struct Udid(String);

impl Udid {
    /// "" means the booted simulator.
    pub fn parse(u: &str) -> Result<Option<Udid>, String> {
        match u {
            "" => Ok(None),
            u if udid_ok(u) => Ok(Some(Udid(u.into()))),
            _ => Err("mac udid: a simulator UUID like 0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5F".into()),
        }
    }
}

/// The fixed remote command table. No remote text comes from anywhere else.
#[derive(Clone, Debug)]
pub enum Remote {
    /// Is the Mac reachable, and which simulators are booted?
    Check,
    /// Make the folder the build is copied into.
    Prepare,
    /// Unpack the copied build, install it in the simulator and launch it.
    Install(Option<Udid>),
    /// Boot the simulator if a udid is set, then screenshots as JPEG on stdout, about `FPS` a second.
    Stream(Option<Udid>),
}

impl Remote {
    pub fn text(&self) -> String {
        let target = |u: &Option<Udid>| u.as_ref().map_or("booted".to_string(), |u| u.0.clone());
        // A set udid is booted first: `bootstatus -b` boots it if it's shut down and succeeds
        // if it's already booted.
        let boot = |u: &Option<Udid>| u.as_ref().map(|u| format!("xcrun simctl bootstatus {} -b >/dev/null || exit 4; ", u.0)).unwrap_or_default();
        match self {
            Remote::Check => "xcrun simctl list devices booted".into(),
            Remote::Prepare => format!("mkdir -p \"$HOME/{REMOTE_DIR}\""),
            Remote::Install(u) => format!(
                "set -e; {b}d=\"$HOME/{REMOTE_DIR}\"; rm -rf \"$d/app\"; mkdir \"$d/app\"; ditto -x -k \"$d/build.app.zip\" \"$d/app\"; \
                 a=$(find \"$d/app\" -maxdepth 3 -name '*.app' -type d | head -n 1); test -n \"$a\"; \
                 xcrun simctl install {t} \"$a\"; xcrun simctl launch {t} \"$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' \"$a/Info.plist\")\"",
                b = boot(u),
                t = target(u)
            ),
            Remote::Stream(u) => {
                format!("{}while :; do xcrun simctl io {} screenshot --type=jpeg - || exit 3; sleep 0.5; done", boot(u), target(u))
            }
        }
    }
}

/// ssh or scp: the exe, and arguments that go before everything else (empty in the app; the
/// tests' fake uses them to reach its test).
#[derive(Clone, Debug)]
pub struct Tool {
    pub exe: PathBuf,
    pub pre: Vec<OsString>,
}

impl Tool {
    /// Windows' own OpenSSH client.
    pub fn system(name: &str) -> Tool {
        Tool { exe: crate::local_setup::system_tool("OpenSSH").join(name), pre: Vec::new() }
    }

    fn command(&self, args: Vec<OsString>) -> std::process::Command {
        let mut c = std::process::Command::new(&self.exe);
        c.args(&self.pre).args(args);
        c
    }
}

/// ssh's arguments: the fixed options, `-T`, `--`, the destination, the fixed command.
pub fn ssh_args(d: &Dest, r: &Remote) -> Vec<OsString> {
    let mut a: Vec<OsString> = SSH_OPTS.iter().map(OsString::from).collect();
    a.extend(["-T".into(), "--".into(), d.ssh().into(), r.text().into()]);
    a
}

/// scp's arguments: the fixed options, `--`, the local build, the fixed remote path.
pub fn scp_args(d: &Dest, local: &Path) -> Vec<OsString> {
    let mut a: Vec<OsString> = SSH_OPTS.iter().map(OsString::from).collect();
    a.extend(["-q".into(), "--".into(), local.into(), format!("{}:{REMOTE_DIR}/build.app.zip", d.label()).into()]);
    a
}

/// What the user sees when ssh or the remote command fails (§6: never silent).
pub fn failure(code: Option<i32>, stderr: &str, d: &Dest) -> String {
    let err = crate::vault::redact_line(stderr.trim(), crate::vault::Shape::OneLine, 300);
    match code {
        Some(255) if stderr.contains("Host key verification failed") || stderr.contains("host key") => format!(
            "This Mac's host key isn't trusted yet (or it changed). Run `ssh {}` once in your own terminal, check the fingerprint and accept it, then try again. ssh said: {err}",
            d.label()
        ),
        Some(255) if stderr.contains("Permission denied") => {
            format!("SSH key auth failed for {}: add your public key to the Mac's ~/.ssh/authorized_keys (passwords aren't used). ssh said: {err}", d.label())
        }
        Some(255) => format!("Can't reach {} over SSH: {err}", d.label()),
        Some(c) => format!("The command on the Mac failed (exit {c}): {err}"),
        None => format!("ssh ended without an exit code: {err}"),
    }
}

/// Run `tool args` hidden in a fresh job, bounded by `timeout`: Ok(stdout), or the failure text.
pub fn run(tool: &Tool, args: Vec<OsString>, d: &Dest, timeout: Duration) -> Result<String, String> {
    let job = crate::local_supervisor::Job::new().map_err(|e| format!("job object: {e}"))?;
    let (status, out, err) = crate::local_setup::run_hidden_status(tool.command(args), timeout, Some(job), None).map_err(|e| format!("{}: {e}", tool.exe.display()))?;
    if status.success() { Ok(out) } else { Err(failure(status.code(), &err, d)) }
}

/// Copy `build` (a `.app.zip`) to the Mac, install it in the simulator and launch it.
pub fn install(ssh: &Tool, scp: &Tool, d: &Dest, udid: Option<Udid>, build: &Path) -> Result<(), String> {
    run(ssh, ssh_args(d, &Remote::Prepare), d, Duration::from_secs(60))?;
    run(scp, scp_args(d, build), d, Duration::from_secs(600))?;
    run(ssh, ssh_args(d, &Remote::Install(udid)), d, Duration::from_secs(300)).map(|_| ())
}

/// Splits a JPEG stream into frames (start `FF D8`, end `FF D9`), each at most `FRAME_MAX`.
#[derive(Default)]
pub struct Splitter {
    buf: Vec<u8>,
}

impl Splitter {
    pub fn push(&mut self, data: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        loop {
            let Some(soi) = self.buf.windows(2).position(|w| w == [0xFF, 0xD8]) else {
                // Keep a trailing FF: it may start the next frame.
                let keep = usize::from(self.buf.last() == Some(&0xFF));
                self.buf.drain(..self.buf.len() - keep);
                return Ok(out);
            };
            self.buf.drain(..soi);
            match self.buf[2..].windows(2).position(|w| w == [0xFF, 0xD9]) {
                Some(e) if e + 4 <= FRAME_MAX => out.push(self.buf.drain(..e + 4).collect()),
                Some(_) => return Err("a frame from the Mac was over 2 MB".into()),
                None if self.buf.len() > FRAME_MAX => return Err("a frame from the Mac was over 2 MB".into()),
                None => return Ok(out),
            }
        }
    }
}

/// A frame and its sequence number.
pub type Frame = (u64, Arc<Vec<u8>>);

/// Why the frame route refuses.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// No stream, another workspace's, or not its key (one answer for all three).
    Key,
    /// The stream ended (its reason is in the workspace's Mac status).
    Ended,
}

struct Shared {
    frame: Mutex<Option<Frame>>,
    fetched: Mutex<Instant>,
    ended: Mutex<Option<String>>,
    stop: AtomicBool,
}

struct Running {
    ws: String,
    key: String,
    shared: Arc<Shared>,
    job: Option<crate::local_supervisor::Job>,
    watch: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        // Closing the job kills ssh (KILL_ON_JOB_CLOSE); the watcher then reaps it.
        drop(self.job.take());
        if let Some(w) = self.watch.take() {
            let _ = w.join();
        }
    }
}

/// The app's one Mac stream (one Mac, one ssh).
#[derive(Default)]
pub struct Streamer(Mutex<Option<Running>>);

pub fn streamer() -> &'static Streamer {
    static S: OnceLock<Streamer> = OnceLock::new();
    S.get_or_init(Streamer::default)
}

/// A fresh frame key: 128 bits from the OS RNG, hex.
fn new_key() -> Result<String, String> {
    use rand::TryRngCore;
    let mut b = [0u8; 16];
    rand::rngs::OsRng.try_fill_bytes(&mut b).map_err(|e| format!("random: {e}"))?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

impl Streamer {
    /// Start the stream for workspace key `ws` (ending any other first). `on_end` gets the
    /// reason when it ends on its own (ssh failed or exited, the panel went idle), never on
    /// `stop`. Returns the frame key (for the main window only).
    pub fn start(&self, ssh: &Tool, d: &Dest, udid: Option<Udid>, ws: &str, idle: Duration, on_end: Box<dyn Fn(String) + Send>) -> Result<String, String> {
        let mut slot = self.0.lock().unwrap();
        drop(slot.take());
        let key = new_key()?;
        let job = crate::local_supervisor::Job::new().map_err(|e| format!("job object: {e}"))?;
        let mut c = ssh.command(ssh_args(d, &Remote::Stream(udid)));
        c.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
        let mut child = job.spawn(&mut c).map_err(|e| format!("{}: {e} (is Windows' OpenSSH Client installed?)", ssh.exe.display()))?;
        let (mut so, mut se) = (child.stdout.take().ok_or("ssh: no output")?, child.stderr.take().ok_or("ssh: no error output")?);
        let shared = Arc::new(Shared { frame: Mutex::new(None), fetched: Mutex::new(Instant::now()), ended: Mutex::new(None), stop: AtomicBool::new(false) });
        // ssh's message (the first `STDERR_MAX` bytes), sent once its stderr ends or fills.
        let (etx, erx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = (&mut se).take(STDERR_MAX as u64).read_to_end(&mut b);
            let _ = etx.send(String::from_utf8_lossy(&b).into_owned());
            let _ = std::io::copy(&mut se, &mut std::io::sink());
        });
        let sh = shared.clone();
        let reader = std::thread::spawn(move || -> Option<String> {
            let (mut sp, mut buf, mut seq) = (Splitter::default(), vec![0u8; 64 * 1024], 0u64);
            loop {
                let n = match so.read(&mut buf) {
                    Ok(0) | Err(_) => return None,
                    Ok(n) => n,
                };
                match sp.push(&buf[..n]) {
                    Ok(frames) => {
                        if let Some(f) = frames.into_iter().last() {
                            seq += 1;
                            *sh.frame.lock().unwrap() = Some((seq, Arc::new(f)));
                        }
                    }
                    Err(e) => return Some(e),
                }
            }
        });
        let (sh, d) = (shared.clone(), d.clone());
        let watch = std::thread::spawn(move || {
            let why = loop {
                if sh.stop.load(Ordering::Acquire) {
                    break None;
                }
                if reader.is_finished() {
                    if let Ok(Some(e)) = reader.join() {
                        break Some(e);
                    }
                    // Output closed: ssh is ending; its exit code says why.
                    break match wait_exit(&mut child, &sh.stop) {
                        _ if sh.stop.load(Ordering::Acquire) => None,
                        Some(Some(0)) => Some("The Mac stream ended".into()),
                        Some(code) => Some(failure(code, &erx.recv_timeout(Duration::from_secs(2)).unwrap_or_default(), &d)),
                        None => Some("ssh stopped sending frames and didn't exit".into()),
                    };
                }
                if sh.fetched.lock().unwrap().elapsed() > idle {
                    break Some("The Mac stream stopped: the panel stopped asking for frames".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            };
            let _ = child.kill();
            let _ = child.wait();
            if let Some(w) = why {
                *sh.ended.lock().unwrap() = Some(w.clone());
                on_end(w);
            }
        });
        *slot = Some(Running { ws: ws.into(), key: key.clone(), shared, job: Some(job), watch: Some(watch) });
        Ok(key)
    }

    /// Stop workspace key `ws`'s stream, running or ended (another workspace's is left alone):
    /// ssh is killed and reaped and the key is void before this returns.
    pub fn stop_ws(&self, ws: &str) {
        let mut g = self.0.lock().unwrap();
        if g.as_ref().is_some_and(|r| r.ws == ws) {
            drop(g.take());
        }
    }

    /// The latest frame for `ws`, if `key` is this stream's key (compared in constant time).
    pub fn frame(&self, ws: &str, key: &str) -> Result<Option<Frame>, Refused> {
        use subtle::ConstantTimeEq;
        let g = self.0.lock().unwrap();
        let r = g.as_ref().ok_or(Refused::Key)?;
        if !bool::from(r.key.as_bytes().ct_eq(key.as_bytes())) || r.ws != ws {
            return Err(Refused::Key);
        }
        if r.shared.ended.lock().unwrap().is_some() {
            return Err(Refused::Ended);
        }
        *r.shared.fetched.lock().unwrap() = Instant::now();
        let f = r.shared.frame.lock().unwrap().clone();
        Ok(f)
    }
}

/// After ssh closed its output: its exit code within 10 s (None when stopped meanwhile or it hangs).
fn wait_exit(child: &mut std::process::Child, stop: &AtomicBool) -> Option<Option<i32>> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(10) && !stop.load(Ordering::Acquire) {
        if let Ok(Some(s)) = child.try_wait() {
            return Some(s.code());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    None
}

#[cfg(test)]
pub(crate) mod tests;
