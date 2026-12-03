use super::*;

pub(crate) fn dest() -> Dest {
    Dest::new("dev", "mac-mini.local").unwrap()
}

fn s(a: &[OsString]) -> Vec<String> {
    a.iter().map(|x| x.to_string_lossy().into_owned()).collect()
}

/// §1d: host and user can't become options or smuggle anything into the destination.
/// Mutation: drop either check in `Dest::new` (or loosen its charset) and this fails.
#[test]
fn host_and_user_fail_closed() {
    for h in ["mac-mini.local", "192.168.1.20", "[fe80::1]", "[::1]", "a", "Mac2"] {
        assert!(Dest::new("dev", h).is_ok(), "{h}");
    }
    for u in ["dev", "_svc", "first.last", "a-b"] {
        assert!(Dest::new(u, "mac").is_ok(), "{u}");
    }
    let long_host = "a".repeat(254);
    for h in ["-oProxyCommand=calc", "-v", "a=b", "mac mini", "mac\tmini", "a@b", "mac;id", "$(id)", "mac/x", "[fe80::1", "fe80::1]", "[]", "[evil]", ".mac", "", long_host.as_str(), "mäc", "mac\n"] {
        assert!(Dest::new("dev", h).is_err(), "host {h:?}");
    }
    let long_user = "a".repeat(33);
    for u in ["-oProxyCommand=calc", "-l", "a=b", "de v", "a@b", "a:b", "a;b", "", long_user.as_str(), ".dev", "dev\n"] {
        assert!(Dest::new(u, "mac").is_err(), "user {u:?}");
    }
}

/// §1d: the fixed options come first, then `--`, then the destination, then the fixed
/// command, and nothing else. Mutation: drop `--`, BatchMode or StrictHostKeyChecking, or
/// reorder, and this fails.
#[test]
fn ssh_and_scp_args_are_fixed_and_end_options_with_dashdash() {
    let d = dest();
    let ssh = s(&ssh_args(&d, &Remote::Check));
    assert_eq!(ssh, ["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o", "ConnectTimeout=10", "-T", "--", "dev@mac-mini.local", "xcrun simctl list devices booted"]);
    let scp = s(&scp_args(&d, Path::new(r"C:\ws\.orchestrator\preview\gh-1.app.zip")));
    assert_eq!(scp, ["-o", "BatchMode=yes", "-o", "StrictHostKeyChecking=yes", "-o", "ConnectTimeout=10", "-q", "--", r"C:\ws\.orchestrator\preview\gh-1.app.zip", "dev@mac-mini.local:.orchestrator-preview/build.app.zip"]);
    // IPv6: bare for ssh, bracketed for scp's host:path.
    let v6 = Dest::new("dev", "[fe80::1]").unwrap();
    assert_eq!(s(&ssh_args(&v6, &Remote::Check))[8], "dev@fe80::1");
    assert_eq!(s(&scp_args(&v6, Path::new("b.zip")))[9], "dev@[fe80::1]:.orchestrator-preview/build.app.zip");
}

/// §1d: the remote side runs only the fixed table; its one value is a checked UUID.
/// Mutation: let `Udid::parse` take any text, or change a command, and this fails.
#[test]
fn remote_commands_are_a_fixed_table() {
    const U: &str = "0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5F";
    for bad in ["booted", "0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5G", "0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5F; id", "$(id)", "'", "0A1B2C3D0A1B0A1B0A1B0A1B2C3D4E5F", "-0A1B2C3-0A1B-0A1B-0A1B-0A1B2C3D4E5F"] {
        assert!(Udid::parse(bad).is_err(), "{bad}");
    }
    assert!(Udid::parse("").unwrap().is_none());
    let u = Udid::parse(U).unwrap();
    assert_eq!(Remote::Check.text(), "xcrun simctl list devices booted");
    assert_eq!(Remote::Prepare.text(), "mkdir -p \"$HOME/.orchestrator-preview\"");
    assert_eq!(Remote::Stream(None).text(), "while :; do xcrun simctl io booted screenshot --type=jpeg - || exit 3; sleep 0.5; done");
    assert_eq!(
        Remote::Stream(u.clone()).text(),
        format!("xcrun simctl bootstatus {U} -b >/dev/null || exit 4; while :; do xcrun simctl io {U} screenshot --type=jpeg - || exit 3; sleep 0.5; done")
    );
    let inst = Remote::Install(u).text();
    // review-device-s8 LOW: a set udid is booted first (bootstatus -b: boots it if it's shut
    // down, succeeds if it's already booted).
    assert!(inst.starts_with(&format!("set -e; xcrun simctl bootstatus {U} -b >/dev/null || exit 4; d=\"$HOME/.orchestrator-preview\"; rm -rf \"$d/app\";")) && inst.contains(&format!("xcrun simctl install {U} \"$a\"")), "{inst}");
    assert!(Remote::Install(None).text().starts_with("set -e; d=\"$HOME/.orchestrator-preview\";"), "no udid: the booted simulator, no boot step");
    assert!(Remote::Install(None).text().contains("xcrun simctl launch booted \"$(/usr/libexec/PlistBuddy -c 'Print CFBundleIdentifier' \"$a/Info.plist\")\""));
}

#[test]
fn frames_split_on_jpeg_markers_and_are_capped() {
    let f1 = [0xFF, 0xD8, 1, 2, 0xFF, 0xD9];
    let f2 = [0xFF, 0xD8, 3, 0xFF, 0xD9];
    let mut sp = Splitter::default();
    let mut all = b"running 1 test\n".to_vec();
    all.extend_from_slice(&f1);
    all.extend_from_slice(b"junk");
    all.extend_from_slice(&f2);
    // Fed a byte at a time: frames across reads come out whole.
    let mut got = Vec::new();
    for b in &all {
        got.extend(sp.push(&[*b]).unwrap());
    }
    assert_eq!(got, vec![f1.to_vec(), f2.to_vec()]);
    let mut big = vec![0xFF, 0xD8];
    big.resize(FRAME_MAX + 1, 0);
    assert!(Splitter::default().push(&big).unwrap_err().contains("over 2 MB"));
    let mut fits = vec![0xFF, 0xD8];
    fits.resize(FRAME_MAX - 2, 0);
    fits.extend_from_slice(&[0xFF, 0xD9]);
    assert_eq!(Splitter::default().push(&fits).unwrap().len(), 1);
}

/// §6: an unknown host key or failed key auth says so (never silent).
#[test]
fn ssh_failures_are_told_plainly() {
    let d = dest();
    assert!(failure(Some(255), "Host key verification failed.\r\n", &d).contains("host key isn't trusted yet"));
    assert!(failure(Some(255), "dev@mac-mini.local: Permission denied (publickey).", &d).contains("key auth failed for dev@mac-mini.local"));
    assert!(failure(Some(255), "ssh: Could not resolve hostname x", &d).starts_with("Can't reach dev@mac-mini.local"));
    assert!(failure(Some(3), "No devices are booted.", &d).contains("exit 3): No devices are booted."));
}

// ---- the fake ssh: this test binary, told what to do by its trailing arguments ----

/// The fake ssh/scp: does nothing in a normal run. Started by `fake()` with `mode=<m>` and
/// `log=<file>` after `--`; it writes its pid and arguments to the log, then:
/// frames: JPEG frames forever; hostkey / auth: ssh's message and exit 255; ok: exit 0.
#[test]
fn fake_ssh() {
    let args: Vec<String> = std::env::args().collect();
    let Some(mode) = args.iter().find_map(|a| a.strip_prefix("mode=")) else { return };
    use std::io::Write;
    if let Some(log) = args.iter().find_map(|a| a.strip_prefix("log=")) {
        let _ = std::fs::write(log, format!("{}\n{}", std::process::id(), args.join("\n")));
    }
    match mode {
        "frames" => loop {
            let mut o = std::io::stdout();
            let _ = o.write_all(&[0xFF, 0xD8, 7, 7, 0xFF, 0xD9]);
            let _ = o.flush();
            std::thread::sleep(Duration::from_millis(50));
        },
        "hostkey" => {
            eprintln!("Host key verification failed.");
            std::process::exit(255)
        }
        "auth" => {
            eprintln!("dev@mac-mini.local: Permission denied (publickey).");
            std::process::exit(255)
        }
        _ => std::process::exit(0),
    }
}

pub(crate) fn fake(mode: &str, log: &Path) -> Tool {
    let pre = ["--exact", "preview::mac_ssh::tests::fake_ssh", "--nocapture", "--test-threads=1", "--"].into_iter().map(OsString::from);
    let mut pre: Vec<OsString> = pre.collect();
    pre.push(format!("mode={mode}").into());
    pre.push(format!("log={}", log.display()).into());
    Tool { exe: std::env::current_exe().unwrap(), pre }
}

/// A fresh, empty scratch folder: a leftover from an earlier run (same pid, after a panic)
/// would hand `logged` a stale log with a dead pid.
pub(crate) fn scratch(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orch-mac-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The fake's pid and arguments, once it has written them.
pub(crate) fn logged(log: &Path) -> (u32, Vec<String>) {
    for _ in 0..200 {
        if let Ok(t) = std::fs::read_to_string(log) {
            let mut l = t.lines();
            if let Some(Ok(pid)) = l.next().map(str::parse) {
                return (pid, l.map(str::to_string).collect());
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("the fake ssh didn't start");
}

pub(crate) fn alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY: plain Win32 calls on a handle this function opens and closes.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == 259 // STILL_ACTIVE
    }
}

fn gone_soon(pid: u32) -> bool {
    (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        !alive(pid)
    })
}

fn wait_frame(st: &Streamer, ws: &str, key: &str) -> Frame {
    for _ in 0..200 {
        if let Ok(Some(f)) = st.frame(ws, key) {
            return f;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("no frame from the fake ssh");
}

/// The stream: one hidden ssh with the fixed arguments; frames only with this start's key
/// (never the shared token, never the previous start's); stop kills ssh and voids the key.
/// Mutations: compare the key loosely, skip the ws check, keep the key after stop, or don't
/// kill ssh on stop, and this fails.
#[test]
fn the_stream_needs_its_own_key_and_stop_kills_ssh_and_the_key() {
    let dir = scratch("stream");
    let (st, d) = (Streamer::default(), dest());
    let log1 = dir.join("1.log");
    let k1 = st.start(&fake("frames", &log1), &d, None, "ws1", IDLE, Box::new(|_| {})).unwrap();
    assert_eq!(k1.len(), 32, "128 bits, hex");
    let (pid1, args) = logged(&log1);
    let dash = args.iter().position(|a| a == "-T").unwrap() + 1;
    assert_eq!(args[dash], "--");
    assert_eq!(args[dash + 1..], ["dev@mac-mini.local".to_string(), Remote::Stream(None).text()], "the fake saw the fixed arguments");
    let (seq, f) = wait_frame(&st, "ws1", &k1);
    assert!(seq >= 1 && f.as_slice() == [0xFF, 0xD8, 7, 7, 0xFF, 0xD9]);
    for bad in ["", "shared-token", &k1[..31], &format!("{k1}0"), &k1.to_uppercase()] {
        assert_eq!(st.frame("ws1", bad), Err(Refused::Key), "{bad:?}");
    }
    assert_eq!(st.frame("ws2", &k1), Err(Refused::Key), "another workspace's frames");
    // A new start ends the old ssh and rotates the key.
    let log2 = dir.join("2.log");
    let k2 = st.start(&fake("frames", &log2), &d, None, "ws1", IDLE, Box::new(|_| {})).unwrap();
    assert_ne!(k1, k2);
    assert!(gone_soon(pid1), "the old ssh is killed");
    assert_eq!(st.frame("ws1", &k1), Err(Refused::Key), "the old key is void");
    wait_frame(&st, "ws1", &k2);
    let (pid2, _) = logged(&log2);
    st.stop_ws("ws1");
    assert!(!alive(pid2), "stop returns with ssh already ended");
    assert_eq!(st.frame("ws1", &k2), Err(Refused::Key), "stop voids the key");
    let _ = std::fs::remove_dir_all(&dir);
}

/// §6: ssh's exit 255 (unknown host key, failed key auth) reaches the user; the frame route
/// then says the stream ended. Mutation: drop the exit-code mapping and this fails.
#[test]
fn ssh_failures_end_the_stream_visibly() {
    let dir = scratch("fail");
    for (mode, want) in [("hostkey", "host key isn't trusted yet"), ("auth", "key auth failed")] {
        let st = Streamer::default();
        let (tx, rx) = std::sync::mpsc::channel();
        let tx = Mutex::new(tx);
        let k = st.start(&fake(mode, &dir.join(format!("{mode}.log"))), &dest(), None, "ws", IDLE, Box::new(move |m| tx.lock().unwrap().send(m).unwrap())).unwrap();
        let m = rx.recv_timeout(Duration::from_secs(30)).unwrap();
        assert!(m.contains(want), "{mode}: {m}");
        assert_eq!(st.frame("ws", &k), Err(Refused::Ended));
        // Leaving the source voids an ended stream's key too; another workspace's stop doesn't.
        st.stop_ws("other");
        assert_eq!(st.frame("ws", &k), Err(Refused::Ended));
        st.stop_ws("ws");
        assert_eq!(st.frame("ws", &k), Err(Refused::Key));
        // The one-shot path says the same.
        let e = run(&fake(mode, &dir.join(format!("{mode}-run.log"))), ssh_args(&dest(), &Remote::Check), &dest(), Duration::from_secs(30)).unwrap_err();
        assert!(e.contains(want), "{mode} run: {e}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A panel that stops asking for frames (closed, reloaded) ends the stream and its ssh.
/// Mutation: drop the idle check and this fails.
#[test]
fn an_idle_stream_is_stopped() {
    let dir = scratch("idle");
    let st = Streamer::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = Mutex::new(tx);
    let log = dir.join("idle.log");
    st.start(&fake("frames", &log), &dest(), None, "ws", Duration::from_secs(1), Box::new(move |m| tx.lock().unwrap().send(m).unwrap())).unwrap();
    let (pid, _) = logged(&log);
    let m = rx.recv_timeout(Duration::from_secs(30)).unwrap();
    assert!(m.contains("stopped asking for frames"), "{m}");
    assert!(gone_soon(pid), "its ssh is killed");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Dropping the streamer (the app quitting) leaves no ssh behind.
#[test]
fn dropping_the_streamer_kills_ssh() {
    let dir = scratch("drop");
    let st = Streamer::default();
    let log = dir.join("drop.log");
    st.start(&fake("frames", &log), &dest(), None, "ws", IDLE, Box::new(|_| {})).unwrap();
    let (pid, _) = logged(&log);
    let t = Instant::now();
    drop(st);
    assert!(!alive(pid) && t.elapsed() < Duration::from_secs(5), "ssh ended at once, not by the idle stop ({:?})", t.elapsed());
    let _ = std::fs::remove_dir_all(&dir);
}

/// Install: prepare, copy, install, each with the fixed arguments (scp's `--` too).
#[test]
fn install_runs_prepare_copy_install() {
    let dir = scratch("install");
    let build = dir.join("gh-1.app.zip");
    std::fs::write(&build, b"zip").unwrap();
    let (l1, l2) = (dir.join("ssh.log"), dir.join("scp.log"));
    install(&fake("ok", &l1), &fake("ok", &l2), &dest(), None, &build).unwrap();
    let (_, ssh) = logged(&l1);
    assert_eq!(ssh.last().unwrap(), &Remote::Install(None).text().lines().last().unwrap().to_string(), "the last ssh ran Install");
    let (_, scp) = logged(&l2);
    let n = scp.len();
    assert_eq!(scp[n - 3..], ["--".to_string(), build.display().to_string(), "dev@mac-mini.local:.orchestrator-preview/build.app.zip".into()]);
    // With a udid, the Install command boots that simulator first.
    let u = Udid::parse("0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5F").unwrap();
    install(&fake("ok", &l1), &fake("ok", &l2), &dest(), u.clone(), &build).unwrap();
    let (_, ssh) = logged(&l1);
    assert!(ssh.last().unwrap().starts_with("set -e; xcrun simctl bootstatus 0A1B2C3D-0A1B-0A1B-0A1B-0A1B2C3D4E5F -b"), "{:?}", ssh.last());
    let e = install(&fake("auth", &l1), &fake("ok", &l2), &dest(), None, &build).unwrap_err();
    assert!(e.contains("key auth failed"), "{e}");
    let _ = std::fs::remove_dir_all(&dir);
}
