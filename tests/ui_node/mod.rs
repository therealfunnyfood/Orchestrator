//! Runs UI JavaScript under `node` for the UI tests: no window, no browser, nothing on screen.
//! Test files use it with `mod ui_node;` (its own tests are in tests/ui_node_self.rs).
//!
//! - [`node`] runs one script and returns its stdout.
//! - `fixture_run::run` (tests/ui_node/fixture_run.rs) loads `js_files` into a stub-DOM sandbox where `ipcCall` answers from a generated
//!   fixture (`tests/fixtures/share_replies.json`), then runs `driver` and returns its stdout.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(60);

/// Run `script` with `node` (no console window, killed after a minute) and return its
/// stdout. Panics if node fails, so the test shows node's stderr.
pub fn node(script: &str) -> String {
    let mut cmd = Command::new("node");
    // The script goes in on stdin (`node -`): UI files can pass the command-line length limit.
    cmd.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().expect("node must be installed to run the UI tests");
    let (mut out, mut err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let mut input = child.stdin.take().unwrap();
    let script = script.to_string();
    std::thread::spawn(move || {
        use std::io::Write;
        // Dropping `input` closes node's stdin, so it runs the script.
        let _ = input.write_all(script.as_bytes());
    });
    // stdout closes when node exits: wait for it with a deadline, not a sleep.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = tx.send(out.read_to_end(&mut s).map(|_| s));
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        err.read_to_end(&mut s).map(|_| s)
    });
    let Ok(stdout) = rx.recv_timeout(TIMEOUT) else {
        // Our own child, by its handle.
        let _ = child.kill();
        let _ = child.wait();
        panic!("node ran longer than {TIMEOUT:?}");
    };
    let status = child.wait().expect("waiting for node");
    let stdout = stdout.expect("node stdout");
    let stderr = err_reader.join().unwrap().expect("node stderr");
    assert!(status.success(), "node failed: {}", String::from_utf8_lossy(&stderr));
    String::from_utf8(stdout).expect("node printed UTF-8")
}
