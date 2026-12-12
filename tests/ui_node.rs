//! Runs UI JavaScript under `node` for the UI tests: no window, no browser, nothing on screen.
//! Test files use it with `mod ui_node;`.
//!
//! - [`node`] runs one script and returns its stdout.
//! - [`run`] loads `js_files` into a stub-DOM sandbox where `ipcCall` answers from a generated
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

/// Load `js_files` (sources, in order) into a sandbox with a stub DOM (`document`), the
/// generated `fixture` (JSON text: op → `{request, reply}`) behind `ipcCall(op, body)`, and the
/// names `setup` defines; then run `driver` there and return what it printed. `ipcCall` on an
/// op the fixture doesn't have rejects, so a UI test can't call an op nobody generated.
pub fn run(setup: &str, js_files: &[&str], fixture: &str, driver: &str) -> String {
    serde_json::from_str::<serde_json::Value>(fixture).expect("the fixture is JSON");
    let files = serde_json::to_string(js_files).unwrap();
    let script = format!(
        r#"
"use strict";
const vm = require("vm");
const FIXTURE = {fixture};
function el(tag) {{
  return {{
    tagName: String(tag).toUpperCase(), className: "", textContent: "", children: [], listeners: {{}}, attrs: {{}},
    append(...xs) {{ this.children.push(...xs); }},
    appendChild(x) {{ this.children.push(x); return x; }},
    setAttribute(k, v) {{ this.attrs[k] = String(v); }},
    addEventListener(k, f) {{ (this.listeners[k] ||= []).push(f); }},
  }};
}}
const document = {{ createElement: el, body: el("body") }};
const calls = [];
async function ipcCall(op, body = {{}}) {{
  calls.push({{ op, body }});
  const r = FIXTURE[op];
  if (!r) throw new Error(`no generated fixture for ${{op}}`);
  if (r.reply.ok) return r.reply.result;
  throw new Error(r.reply.error);
}}
const ctx = vm.createContext({{ console, document, ipcCall, calls, FIXTURE, Promise, JSON }});
vm.runInContext({setup}, ctx);
for (const src of {files}) vm.runInContext(src, ctx);
Promise.resolve(vm.runInContext({driver}, ctx)).catch((e) => {{ console.error(e); process.exit(1); }});
"#,
        setup = serde_json::to_string(setup).unwrap(),
        driver = serde_json::to_string(driver).unwrap(),
    );
    node(&script)
}

/// The runner itself: files run in order in one sandbox, `ipcCall` answers from the fixture
/// (ok and error replies) and rejects an op the fixture lacks.
#[test]
fn ui_node_runs_files_against_the_fixture() {
    let fixture = r#"{"share_a": {"request": {}, "reply": {"ok": true, "result": {"n": 2}}},
                      "share_b": {"request": {}, "reply": {"ok": false, "error": "nope"}}}"#;
    let out = run(
        "var seen = [];",
        &["function twice(x) { return x * 2; }", "seen.push(twice(1));"],
        fixture,
        r#"(async () => {
            const a = await ipcCall("share_a");
            const b = await ipcCall("share_b").catch((e) => e.message);
            const c = await ipcCall("share_c").catch((e) => e.message);
            const d = document.createElement("div"); d.append(document.createElement("span"));
            console.log(JSON.stringify([seen, a.n, b, c, d.children.length, calls.map((x) => x.op)]));
        })()"#,
    );
    let v: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v, serde_json::json!([[2], 2, "nope", "no generated fixture for share_c", 1, ["share_a", "share_b", "share_c"]]));
}

/// A failing script fails the test, with node's stderr.
#[test]
#[should_panic(expected = "node failed")]
fn ui_node_reports_a_failing_script() {
    node("throw new Error('boom')");
}
