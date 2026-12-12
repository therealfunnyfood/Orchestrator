//! The real exe as a shared session's PreToolUse hook (`--policy-hook`, src/policy/hook.rs):
//! main.rs dispatches it before anything else, it opens no window, and every error exits 2.

use std::io::Write;
use std::os::windows::process::CommandExt;
use std::process::{Command, Output, Stdio};
use std::time::Duration;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Run the exe as the hook with `args`, `stdin` piped in; the output. Bounded: a hook still
/// running after 20 s (its own watchdog is 4 s) fails the test.
fn hook<A: AsRef<std::ffi::OsStr>>(args: &[A], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_orchestrator"))
        .args(args)
        // A debug build refuses to start without a scratch ORCH_HOME (the app a hook runs under
        // passes its own on); the hook itself never touches it.
        .env("ORCH_HOME", std::env::temp_dir().join("orch-policy-hook-home"))
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start the hook");
    let mut input = child.stdin.take().unwrap();
    let _ = input.write_all(stdin.as_bytes());
    drop(input);
    let (tx, rx) = std::sync::mpsc::channel();
    let id = child.id();
    let waiter = std::thread::spawn(move || {
        let out = child.wait_with_output();
        let _ = tx.send(());
        out
    });
    if rx.recv_timeout(Duration::from_secs(20)).is_err() {
        panic!("the hook (pid {id}) still runs after 20 s");
    }
    waiter.join().unwrap().expect("hook output")
}

fn scratch(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("orch-policy-hook-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(d.join("ws").join("src")).unwrap();
    d
}

#[test]
fn hook_error_exits_2() {
    let d = scratch("err");
    let ws = d.join("ws");
    let scope = d.join("scope.json");
    std::fs::write(&scope, serde_json::json!({"root": ws, "read_deny": []}).to_string()).unwrap();
    let scope_s = scope.to_string_lossy().into_owned();
    // The import closure file (B1): an empty list, so each case below is refused for its own reason.
    let closure = d.join("closure.json");
    std::fs::write(&closure, "[]").unwrap();
    let closure_s = closure.to_string_lossy().into_owned();
    let call = |tool: &str, input: serde_json::Value| serde_json::json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input, "cwd": ws}).to_string();
    let at = |rel: &str| ws.join(rel).to_string_lossy().into_owned();

    // Errors and refusals: exit 2, nothing on stdout, the reason on stderr.
    for (args, input) in [
        (vec!["--policy-hook", scope_s.as_str(), closure_s.as_str()], "not json".to_string()),
        (vec!["--policy-hook", scope_s.as_str(), closure_s.as_str()], String::new()),
        (vec!["--policy-hook"], call("Read", serde_json::json!({"file_path": at("src/a.rs")}))),
        (vec!["--policy-hook", "C:\\no\\such\\scope.json"], call("Read", serde_json::json!({"file_path": at("src/a.rs")}))),
        (vec!["--policy-hook", scope_s.as_str(), closure_s.as_str()], call("Read", serde_json::json!({"file_path": at(".ENV")}))),
        (vec!["--policy-hook", scope_s.as_str(), closure_s.as_str()], call("Write", serde_json::json!({"file_path": at("CLAUDE.md")}))),
        (vec!["--policy-hook", scope_s.as_str(), closure_s.as_str()], call("Agent", serde_json::json!({"prompt": "x"}))),
        // No closure file named, or one that doesn't exist: refused even for an in-root read.
        (vec!["--policy-hook", scope_s.as_str()], call("Read", serde_json::json!({"file_path": at("src/a.rs")}))),
        (vec!["--policy-hook", scope_s.as_str(), "C:\\no\\such\\closure.json"], call("Read", serde_json::json!({"file_path": at("src/a.rs")}))),
    ] {
        let o = hook(&args, &input);
        assert_eq!(o.status.code(), Some(2), "{args:?} {input}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(o.stdout.is_empty(), "{input}");
        assert!(String::from_utf8_lossy(&o.stderr).contains("Blocked in a shared workspace"), "{input}");
    }
    // An in-root read: exit 0 with an explicit allow.
    let o = hook(&["--policy-hook", &scope_s, &closure_s], &call("Read", serde_json::json!({"file_path": at("src/a.rs")})));
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "allow");
    let _ = std::fs::remove_dir_all(&d);
}

/// Review LOW: an argument that isn't valid Unicode (a lone surrogate) never panics the hook
/// outside its watchdog (a panic exits 101, which the CLI takes as a non-blocking error).
#[test]
fn hook_non_unicode_argument_exits_2() {
    use std::os::windows::ffi::OsStringExt;
    let bad = std::ffi::OsString::from_wide(&[0x43, 0x3A, 0x5C, 0xD800, 0x2E, 0x6A]);
    for args in [vec![std::ffi::OsString::from("--policy-hook"), bad.clone()], vec![std::ffi::OsString::from("--policy-hook"), std::ffi::OsString::from("C:\\x.json"), bad]] {
        let o = hook(&args, "{}");
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    }
}
