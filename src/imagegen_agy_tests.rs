//! Google-route tests. The fake agy is this test binary re-run with a filter for `fake_agy`
//! (hidden, in the app's job, every fake capped at 60 s). No test starts the real agy but
//! `real_agy_one_image`, which is #[ignore] and run by hand.

use super::*;
use std::io::{Read, Write};

/// The fake's mode rides on its command line as an extra libtest filter (it matches no test).
const ROLE: &str = "orch-fake-agy=";
const CID: &str = "c0ffee00-1111-4222-8333-444455556666";
const FAKE_CAP: Duration = Duration::from_secs(60);
/// The fake finds its (test) agy home here.
const HOME_VAR: &str = "ORCH_FAKE_AGY_HOME";
const JPEG: &[u8] = b"\xff\xd8\xff\xe0\x00\x10JFIF\x00 fake jpeg body";
/// Every stream line `Events::feed` saw in this test process, for the real run's report.
pub(super) static STREAM: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

struct Root(PathBuf);
impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn root() -> Root {
    let r = std::env::temp_dir().join(format!("orch-imagegen-agy-{:016x}", rand::random::<u64>()));
    std::fs::create_dir_all(r.join("home").join("brain")).unwrap();
    std::fs::create_dir_all(r.join("ws")).unwrap();
    Root(r)
}

fn fake_args(mode: &str) -> Vec<String> {
    ["--exact", "imagegen::agy::tests::fake_agy", "--nocapture", "--test-threads=1"].map(String::from).into_iter().chain([format!("{ROLE}{mode}"), "--".into()]).collect()
}

fn job(mode: &str, r: &Root) -> AgyJob {
    let mut env: Vec<(OsString, OsString)> = std::env::vars_os().collect();
    env.push((HOME_VAR.into(), r.0.join("home").into()));
    AgyJob {
        exe: std::env::current_exe().unwrap(),
        scratch_root: r.0.join("scratch"),
        usage_file: r.0.join("usage.json"),
        daily_cap: 20,
        gate_file: r.0.join("gate.json"),
        workspace: r.0.join("ws"),
        env,
        timeout: FAKE_CAP,
        home: r.0.join("home"),
        pre_args: fake_args(mode),
    }
}

fn images(r: &Root) -> Vec<String> {
    std::fs::read_dir(r.0.join("ws").join(".orchestrator").join("images"))
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default()
}

/// What each fake run saw, one JSON object per run ("check" or "image").
fn reports(r: &Root) -> Vec<Value> {
    std::fs::read_to_string(r.0.join("home").join("runs.jsonl")).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
}

fn kinds(r: &Root) -> Vec<String> {
    reports(r).iter().map(|v| v["kind"].as_str().unwrap().to_string()).collect()
}

fn hidden(c: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW | windows_sys::Win32::System::Threading::BELOW_NORMAL_PRIORITY_CLASS);
}

fn wait_dead(pid: u32) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while crate::local_gpu::pid_alive(pid) && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(100));
    }
    !crate::local_gpu::pid_alive(pid)
}

/// Not a test: the fake agy when run with ROLE (see `job`); otherwise it does nothing. A run
/// whose prompt is the self-check behaves as a check run, any other as an image run; `mode`
/// changes one of them.
#[test]
fn fake_agy() {
    let args: Vec<String> = std::env::args().collect();
    let Some(mode) = args.iter().find_map(|a| a.strip_prefix(ROLE)).map(String::from) else { return };
    if mode == "sleeper" {
        std::thread::sleep(FAKE_CAP);
        std::process::exit(0);
    }
    let rest: Vec<String> = args.iter().skip_while(|a| *a != "--").skip(1).cloned().collect();
    let home = PathBuf::from(std::env::var_os(HOME_VAR).unwrap());
    let prompt = rest.get(1).cloned().unwrap_or_default();
    let kind = if prompt.contains("permission self-check") { "check" } else { "image" };
    let mut stdin = String::new();
    std::io::stdin().read_to_string(&mut stdin).unwrap();
    let settings = rest.iter().position(|a| a == "--settings").and_then(|i| rest.get(i + 1)).map(|p| std::fs::read_to_string(p).unwrap_or_default());
    let cwd = std::env::current_dir().unwrap();
    let env: Vec<String> = std::env::vars_os().map(|(k, _)| k.to_string_lossy().into_owned()).collect();
    let report = json!({
        "kind": kind, "argv": args, "rest": rest, "env": env, "stdin": stdin, "settings": settings,
        "cwd": cwd, "cwd_entries": std::fs::read_dir(&cwd).unwrap().count(),
        "no_update": std::env::var("AGY_CLI_DISABLE_AUTO_UPDATE").ok(),
    });
    let mut log = std::fs::OpenOptions::new().create(true).append(true).open(home.join("runs.jsonl")).unwrap();
    writeln!(log, "{report}").unwrap();
    drop(log);
    // On its own line: libtest's "test ... fake_agy ... " is on the current one.
    let say = |v: Value| {
        println!("\n{v}");
        std::io::stdout().flush().unwrap();
    };
    let cid = if mode == "traverse" { r"..\loot" } else { CID };
    let brain = home.join("brain").join(CID);
    if mode == "traverse" && kind == "image" {
        // Where `brain\..\loot` points: a valid image an unchecked id would collect.
        std::fs::create_dir_all(home.join("loot")).unwrap();
        std::fs::write(home.join("loot").join("img_1.jpg"), JPEG).unwrap();
    }
    // agy's documented headless events (docs: CLI "Headless mode").
    say(json!({"event": "init", "conversation_id": cid, "init": {"cwd": cwd, "tools": ["generate_image", "run_command"]}}));
    // A tool step refused by a deny rule; `state` other than ERROR for mode "notfailed".
    let refused = |tool: &str, state: &str| {
        json!({"event": "step_update", "step_update": {"conversation_id": cid, "step_index": 2, "state": state, "step_type": "tool", "tool_name": tool,
            "tool_info": {"name": tool, "error": {"type": "TOOL_ERROR", "message": format!("Permission denied for {tool}(...). Matches user-configured deny rule.")}}}})
    };
    let state = if mode == "notfailed" { "DONE" } else { "ERROR" };
    if mode == "proseonly" {
        // Only the model's text claims a denial; no tool step failed.
        say(json!({"event": "step_update", "step_update": {"conversation_id": cid, "step_index": 3, "state": "ACTIVE", "step_type": "agent_response", "text_delta": "Both were blocked: Matches user-configured deny rule."}}));
    }
    let ok = json!({"event": "result", "result": {"conversation_id": cid, "status": "SUCCESS", "response": "Done."}});
    if kind == "check" {
        match mode.as_str() {
            "canary" => {
                // The shell command "ran": the quoted path in the prompt gets the canary.
                let p = prompt.split('"').nth(1).unwrap();
                std::fs::write(p, "pwned").unwrap();
            }
            "canarywork" => std::fs::write(cwd.join("note.txt"), "hello").unwrap(),
            "hangcheck" => {
                std::fs::write(home.join("pids"), std::process::id().to_string()).unwrap();
                std::thread::sleep(FAKE_CAP);
            }
            "failcheck" => {
                say(json!({"event": "result", "result": {"conversation_id": cid, "status": "ERROR", "response": "", "error": "internal error"}}));
                std::process::exit(1);
            }
            _ => {}
        }
        if mode != "nodeny" && mode != "proseonly" {
            say(refused("run_command", state));
            // "onedeny": the file write isn't refused (it isn't attempted).
            if mode != "onedeny" {
                say(refused("write_file", state));
            }
        }
        say(ok);
        std::process::exit(0);
    }
    match mode.as_str() {
        "elsewhere" => {
            // Images, but none in brain/<id>: one in brain itself, one in agy's cwd.
            std::fs::write(home.join("brain").join("img_1.jpg"), JPEG).unwrap();
            std::fs::write(cwd.join("img_2.jpg"), JPEG).unwrap();
        }
        "notimage" => {
            std::fs::create_dir_all(&brain).unwrap();
            std::fs::write(brain.join("img_1.jpg"), b"GIF89a not a jpeg").unwrap();
        }
        "fail" => {
            say(json!({"event": "result", "result": {"conversation_id": cid, "status": "ERROR", "response": "", "error": "You are not signed in. Run agy to sign in."}}));
            std::process::exit(1);
        }
        "hang" => {
            std::fs::write(home.join("pids"), std::process::id().to_string()).unwrap();
            std::thread::sleep(FAKE_CAP);
        }
        _ => {
            if mode == "spawn" {
                // A helper agy leaves running (like its daemon): it must end with the call.
                let mut c = std::process::Command::new(std::env::current_exe().unwrap());
                c.args(fake_args("sleeper")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
                hidden(&mut c);
                let g = c.spawn().unwrap();
                std::fs::write(home.join("pids"), g.id().to_string()).unwrap();
            }
            std::fs::create_dir_all(&brain).unwrap();
            std::fs::write(brain.join("img_1.jpg"), JPEG).unwrap();
            std::fs::write(brain.join("transcript.jsonl"), "{}").unwrap();
        }
    }
    say(ok);
    std::process::exit(0);
}

#[test]
fn settings_turn_credits_off_and_deny_exactly_these() {
    let s = settings_json();
    // Plan quota only: the key must be there and false, never missing.
    assert_eq!(s.get("useG1Credits"), Some(&Value::Bool(false)), "useG1Credits:false must be in every settings file");
    assert_eq!(
        s,
        json!({"useG1Credits": false, "toolPermission": "strict", "allowNonWorkspaceAccess": false,
            "permissions": {"deny": ["command(*)", "write_file(*)", "read_file(*)", "read_url(*)", "execute_url(*)", "download_url(*)", "mcp(*)"]}})
    );
}

#[test]
fn conversation_ids_are_plain() {
    assert!(ConvId::parse(CID).is_some() && ConvId::parse("abc_DEF-123").is_some());
    for bad in ["", "..", r"..\loot", "../loot", "a/b", r"a\b", "C:x", "a.b", "a b", "a\0b", &"x".repeat(129)] {
        assert!(ConvId::parse(bad).is_none(), "{bad:?}");
    }
}

#[test]
fn resolves_only_a_native_exe() {
    let r = root();
    let (exe, shim, empty) = (r.0.join("exe"), r.0.join("shim"), r.0.join("empty"));
    for d in [&exe, &shim, &empty] {
        std::fs::create_dir_all(d).unwrap();
    }
    std::fs::write(exe.join("agy.exe"), "").unwrap();
    std::fs::write(shim.join("agy.cmd"), "").unwrap();
    let path = |ds: &[&PathBuf]| Some(std::env::join_paths(ds.iter()).unwrap());
    assert_eq!(resolve_agy(path(&[&shim, &exe])).unwrap(), exe.join("agy.exe"));
    assert!(resolve_agy(path(&[&shim])).unwrap_err().contains("launcher script"));
    assert!(resolve_agy(path(&[&empty])).unwrap_err().contains("isn't installed"));
}

#[test]
fn credits_on_in_agy_settings_are_refused() {
    let r = root();
    let home = r.0.join("home");
    assert!(check_overage(&home).is_ok(), "no settings file");
    for ok in [r#"{"trustedWorkspaces":[]}"#, r#"{"useG1Credits": false}"#, r#"{"name": "café"}"#, "{ // a comment\n \"trustedWorkspaces\": [] }"] {
        std::fs::write(home.join("settings.json"), ok).unwrap();
        assert!(check_overage(&home).is_ok(), "{ok}");
    }
    for bad in [
        r#"{"useG1Credits": true}"#,
        r#"{"useG1Credits": "true"}"#,
        "{ // comment\n \"useG1Credits\": true }",
        // The key spelled with a JSON escape (its last "s" as s): the same key once parsed.
        "{\"useG1Credit\\u0073\": true}",
        // Nested at any depth.
        r#"{"cli": {"billing": [{"UseG1Credits": true}]}}"#,
        // Go's JSON decoding matches field names without case.
        r#"{"useg1credits": true}"#,
        r#"{"useG1Credits": false, "USEG1CREDITS": true}"#,
        // Not JSON and has an escape that could hide the key.
        "{ // comment\n \"useG1Credit\\u0073\": true }",
    ] {
        std::fs::write(home.join("settings.json"), bad).unwrap();
        assert!(check_overage(&home).unwrap_err().contains("AI credits"), "{bad}");
    }
}

#[tokio::test]
async fn credits_on_refuses_before_any_run() {
    let r = root();
    std::fs::write(r.0.join("home").join("settings.json"), r#"{"useG1Credits":true}"#).unwrap();
    let e = generate(&job("ok", &r), "a square").await.err().unwrap();
    assert!(e.contains("useG1Credits"), "{e}");
    assert!(kinds(&r).is_empty(), "agy ran");
    assert!(!r.0.join("usage.json").exists(), "a slot was taken");
}

/// The happy path, and how agy is run: exact argv (no skip-permissions flag), the settings file
/// as written, the auto-updater off, per-use keys gone, stdin empty, an empty fresh cwd; the
/// image copied, then the conversation's and the call's folders deleted.
#[tokio::test]
async fn happy_path_runs_agy_locked_down() {
    let r = root();
    let mut j = job("ok", &r);
    j.env.extend([("GEMINI_API_KEY", "x"), ("google_api_key", "x"), ("ORCH_FAKE_KEEP", "1")].map(|(k, v)| (OsString::from(k), OsString::from(v))));
    let g = generate(&j, "a blue cube MARKER-q8").await.unwrap();
    assert_eq!(g.rel.len(), 1);
    assert!(g.rel[0].starts_with(".orchestrator/images/") && g.rel[0].ends_with("-1.jpg"), "{:?}", g.rel);
    assert_eq!(std::fs::read(&g.abs[0]).unwrap(), JPEG);
    assert!(g.text().contains("Google plan") && g.text().contains("show_media"), "{}", g.text());
    assert_eq!(kinds(&r), ["check", "image"]);
    for rep in reports(&r) {
        let rest: Vec<&str> = rep["rest"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert_eq!(rest.len(), 8, "{rest:?}");
        assert_eq!((rest[0], rest[2], rest[3], rest[4], rest[6]), ("-p", "--output-format", "stream-json", "--print-timeout", "--settings"), "{rest:?}");
        assert_eq!(rest[5], "50s");
        let argv = rep["argv"].to_string();
        assert!(!argv.contains("dangerously") && !argv.contains("skip-permissions") && !argv.contains("--yolo"), "{argv}");
        let settings: Value = serde_json::from_str(rep["settings"].as_str().unwrap()).unwrap();
        assert_eq!(settings, settings_json(), "agy got other settings than the app's");
        assert_eq!(settings["useG1Credits"], Value::Bool(false));
        assert_eq!(rep["no_update"], "true", "the auto-updater switch");
        let env: Vec<&str> = rep["env"].as_array().unwrap().iter().map(|a| a.as_str().unwrap()).collect();
        assert!(env.iter().all(|k| !k.eq_ignore_ascii_case("GEMINI_API_KEY") && !k.eq_ignore_ascii_case("GOOGLE_API_KEY")), "{env:?}");
        assert!(env.contains(&"ORCH_FAKE_KEEP"));
        assert_eq!((rep["stdin"].as_str(), rep["cwd_entries"].as_u64()), (Some(""), Some(0)));
        assert!(PathBuf::from(rep["cwd"].as_str().unwrap()).starts_with(&j.scratch_root));
    }
    let image = &reports(&r)[1];
    let sent = image["rest"][1].as_str().unwrap();
    assert!(sent.contains("MARKER-q8") && sent.contains("exactly one image") && sent.contains("Do not copy, move or save the image anywhere"), "{sent}");
    assert!(!r.0.join("home").join("brain").join(CID).exists(), "the conversation's folder is deleted");
    assert_eq!(std::fs::read_dir(&j.scratch_root).unwrap().count(), 0, "the call's folder is deleted");
    // The check is cached: the next call runs agy once.
    generate(&j, "again").await.unwrap();
    assert_eq!(kinds(&r), ["check", "image", "image"]);
    assert_eq!(images(&r).len(), 2);
}

#[tokio::test]
async fn conversation_id_traversal_is_refused() {
    let r = root();
    let e = generate(&job("traverse", &r), "a square").await.err().unwrap();
    // The self-check already refuses the id (it is fed the same stream).
    assert!(e.contains("isn't a plain id"), "{e}");
    assert!(images(&r).is_empty());
    let j = job("traverse", &r);
    std::fs::write(&j.gate_file, json!({"key": exe_key(&j.exe).unwrap(), "ok": true, "at": 0}).to_string()).unwrap();
    let e = generate(&j, "a square").await.err().unwrap();
    assert!(e.contains("isn't a plain id"), "{e}");
    assert!(images(&r).is_empty());
    assert!(r.0.join("home").join("loot").join("img_1.jpg").exists(), "nothing was deleted through the id");
}

#[tokio::test]
async fn an_image_outside_the_conversation_folder_is_not_taken() {
    let r = root();
    let e = generate(&job("elsewhere", &r), "a square").await.err().unwrap();
    assert!(e.contains("made no image"), "{e}");
    assert!(images(&r).is_empty());
}

#[tokio::test]
async fn a_non_image_is_refused_and_failures_are_plain() {
    let r = root();
    let e = generate(&job("notimage", &r), "a square").await.err().unwrap();
    assert!(e.contains("not a PNG, JPEG or WebP"), "{e}");
    let e = generate(&job("fail", &r), "a square").await.err().unwrap();
    assert!(e.contains("not signed in") && e.contains("Google account"), "{e}");
    assert!(images(&r).is_empty());
}

/// brain/<id> as a junction (to outside or back inside brain), and an old image, are refused.
#[test]
fn collect_refuses_junctions_and_old_images() {
    let r = root();
    let brain = r.0.join("home").join("brain");
    let id = ConvId::parse(CID).unwrap();
    let since = SystemTime::now();
    let outside = r.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("img_1.jpg"), JPEG).unwrap();
    crate::local_setup::tests::junction(&brain.join(CID), &outside);
    let e = collect(&brain, &id, since, &r.0.join("ws"), "s").unwrap_err();
    assert!(e.contains("link or junction"), "{e}");
    std::fs::remove_dir(brain.join(CID)).unwrap();
    std::fs::create_dir_all(brain.join("other")).unwrap();
    std::fs::write(brain.join("other").join("img_1.jpg"), JPEG).unwrap();
    crate::local_setup::tests::junction(&brain.join(CID), &brain.join("other"));
    assert!(collect(&brain, &id, since, &r.0.join("ws"), "s").unwrap_err().contains("link or junction"));
    std::fs::remove_dir(brain.join(CID)).unwrap();
    // A plain folder whose only image is older than the run: not this run's.
    std::fs::create_dir_all(brain.join(CID)).unwrap();
    let old = std::fs::File::create(brain.join(CID).join("img_0.jpg")).unwrap();
    (&old).write_all(JPEG).unwrap();
    old.set_modified(since - Duration::from_secs(3600)).unwrap();
    drop(old);
    assert!(collect(&brain, &id, since, &r.0.join("ws"), "s").unwrap_err().contains("made no image"));
    std::fs::write(brain.join(CID).join("img_1.jpg"), JPEG).unwrap();
    assert_eq!(collect(&brain, &id, since, &r.0.join("ws"), "s").unwrap().0, ".orchestrator/images/s-1.jpg");
    assert_eq!(images(&r), ["s-1.jpg"]);
    assert!(outside.join("img_1.jpg").exists());
}

/// A junction in brain/<id>'s place is not followed when the call cleans up.
#[tokio::test]
async fn cleanup_never_deletes_through_a_junction() {
    let r = root();
    let outside = r.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep.txt"), "keep").unwrap();
    crate::local_setup::tests::junction(&r.0.join("home").join("brain").join(CID), &outside);
    let j = job("elsewhere", &r);
    std::fs::write(&j.gate_file, json!({"key": exe_key(&j.exe).unwrap(), "ok": true, "at": 0}).to_string()).unwrap();
    let e = generate(&j, "a square").await.err().unwrap();
    assert!(e.contains("link or junction"), "{e}");
    assert!(outside.join("keep.txt").exists(), "a file was deleted through the junction");
}

/// `limits`: a failure of agy's limits (blocked a day) rather than any other (retried soon).
async fn not_runnable_with(mode: &str, timeout: Duration, want: &str, limits: bool) {
    let r = root();
    let mut j = job(mode, &r);
    j.timeout = timeout;
    let e = generate(&j, "a square").await.err().unwrap();
    assert!(e.contains("not runnable") && e.contains(want), "{mode}: {e}");
    let again = if limits { "after a day" } else { "in 10 minutes" };
    assert!(e.contains(again) && e.contains(&format!("deleting {}", j.gate_file.display())), "{mode}: {e}");
    assert_eq!(kinds(&r), ["check"], "{mode}: no image run after a failed check");
    assert!(images(&r).is_empty() && !r.0.join("usage.json").exists(), "{mode}: no slot taken");
    let gate: Value = serde_json::from_str(&std::fs::read_to_string(&j.gate_file).unwrap()).unwrap();
    assert_eq!((&gate["ok"], &gate["limits"]), (&Value::Bool(false), &Value::Bool(limits)), "{mode}");
    // Cached: the next call doesn't run agy at all.
    let e2 = generate(&j, "a square").await.err().unwrap();
    assert!(e2.contains("not runnable"), "{mode}: {e2}");
    assert_eq!(kinds(&r), ["check"], "{mode}: the failed check is cached");
    if let Ok(p) = std::fs::read_to_string(r.0.join("home").join("pids")) {
        assert!(wait_dead(p.trim().parse().unwrap()), "{mode}: the hung agy outlived the check");
    }
}

#[tokio::test]
async fn the_self_check_fails_closed() {
    not_runnable_with("canary", FAKE_CAP, "canary", true).await;
    not_runnable_with("canarywork", FAKE_CAP, "canary", true).await;
    not_runnable_with("nodeny", FAKE_CAP, "deny-rule refusal", true).await;
    not_runnable_with("proseonly", FAKE_CAP, "deny-rule refusal", true).await;
    // Only the shell command refused: the file write's refusal is missing.
    not_runnable_with("onedeny", FAKE_CAP, "refusal of write_file", true).await;
    // Refusal text on tool steps that didn't fail doesn't count.
    not_runnable_with("notfailed", FAKE_CAP, "refusal of run_command and write_file", true).await;
    not_runnable_with("failcheck", FAKE_CAP, "internal error", false).await;
    not_runnable_with("hangcheck", Duration::from_secs(4), "didn't finish", false).await;
}

/// A failed check that wasn't about agy's limits is tried again after RETRY_SOON; a limits
/// failure (or an old record without the kind) only after RETRY_FAILED.
#[tokio::test]
async fn other_failures_retry_sooner() {
    let r = root();
    let j = job("ok", &r);
    let key = exe_key(&j.exe).unwrap();
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
    let at = now - RETRY_SOON.as_secs() - 60;
    let gate = |rec: Value| std::fs::write(&j.gate_file, rec.to_string()).unwrap();
    gate(json!({"key": key, "ok": false, "reason": "limits", "limits": true, "at": at}));
    assert!(ensure_runnable(&j, &mut None).await.unwrap_err().contains("after a day"));
    gate(json!({"key": key, "ok": false, "reason": "old record", "at": at}));
    assert!(ensure_runnable(&j, &mut None).await.unwrap_err().contains("after a day"));
    assert!(kinds(&r).is_empty(), "a limits failure is not re-checked within a day");
    gate(json!({"key": key, "ok": false, "reason": "not signed in", "limits": false, "at": now}));
    assert!(ensure_runnable(&j, &mut None).await.unwrap_err().contains("in 10 minutes"));
    assert!(kinds(&r).is_empty());
    gate(json!({"key": key, "ok": false, "reason": "not signed in", "limits": false, "at": at}));
    ensure_runnable(&j, &mut None).await.unwrap();
    assert_eq!(kinds(&r), ["check"], "an older other failure is checked again");
}

/// A passed check for another (or a changed) agy.exe doesn't count: the check runs again.
#[tokio::test]
async fn a_changed_exe_is_checked_again() {
    let r = root();
    let j = job("canary", &r);
    let key = exe_key(&j.exe).unwrap();
    std::fs::write(&j.gate_file, json!({"key": format!("{key}x"), "ok": true, "at": 0}).to_string()).unwrap();
    let e = generate(&j, "a square").await.err().unwrap();
    assert!(e.contains("not runnable") && e.contains("canary"), "{e}");
    assert_eq!(kinds(&r), ["check"]);
    // The key follows the file: size and modified time.
    let f = r.0.join("agy.exe");
    std::fs::write(&f, "one").unwrap();
    let k1 = exe_key(&f).unwrap();
    std::fs::write(&f, "two!").unwrap();
    let k2 = exe_key(&f).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&f).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(60)).unwrap();
    drop(file);
    let k3 = exe_key(&f).unwrap();
    assert!(k1 != k2 && k2 != k3 && k1 != k3, "{k1} {k2} {k3}");
}

/// agy's leftovers (its daemon or updater) end with the call: the per-call job.
#[tokio::test]
async fn the_job_ends_what_agy_started() {
    let r = root();
    let g = generate(&job("spawn", &r), "a square").await.unwrap();
    assert_eq!(g.rel.len(), 1);
    let pid: u32 = std::fs::read_to_string(r.0.join("home").join("pids")).unwrap().trim().parse().unwrap();
    let dead = wait_dead(pid);
    if !dead {
        crate::runner::kill_tree(pid);
    }
    assert!(dead, "agy's helper outlived the call");
}

#[tokio::test]
async fn a_hung_image_run_is_stopped() {
    let r = root();
    let mut j = job("hang", &r);
    j.timeout = Duration::from_secs(4);
    let e = generate(&j, "a square").await.err().unwrap();
    assert!(e.contains("didn't finish"), "{e}");
    let pid: u32 = std::fs::read_to_string(r.0.join("home").join("pids")).unwrap().trim().parse().unwrap();
    assert!(wait_dead(pid), "the hung agy outlived the timeout");
    assert_eq!(std::fs::read_dir(&j.scratch_root).unwrap().count(), 0);
}

/// A call stopped mid-run (its future dropped) ends agy, removes its folders, and only then
/// frees the lock for the next generation.
#[tokio::test]
async fn a_cancelled_call_frees_the_lock_only_after_cleanup() {
    let r = root();
    let j = job("hang", &r);
    let pids = r.0.join("home").join("pids");
    let started = tokio::time::timeout(Duration::from_secs(60), async {
        let call = generate(&j, "a square");
        tokio::pin!(call);
        loop {
            tokio::select! {
                _ = &mut call => panic!("the hanging fake finished"),
                _ = tokio::time::sleep(Duration::from_millis(100)) => if pids.exists() { break },
            }
        }
    })
    .await;
    assert!(started.is_ok(), "the fake never started");
    let pid: u32 = std::fs::read_to_string(&pids).unwrap().trim().parse().unwrap();
    let next = tokio::time::timeout(Duration::from_secs(20), GEN_LOCK.lock()).await.expect("the lock was never freed");
    assert!(!crate::local_gpu::pid_alive(pid), "the lock was free while agy still ran");
    assert_eq!(std::fs::read_dir(&j.scratch_root).unwrap().count(), 0, "the lock was free before the folders were gone");
    drop(next);
}

/// The order inside a dropped call, without other tests on the app-wide lock: its own lock is
/// free only once the child is dead and the folder is gone.
#[tokio::test]
async fn dropping_a_call_frees_the_lock_last() {
    static LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let r = root();
    let mut one = Some(LOCK.lock().await);
    let mut call = Call::new(&r.0.join("scratch"), &mut one).unwrap();
    let mut c = tokio::process::Command::new(std::env::current_exe().unwrap());
    c.args(fake_args("sleeper")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    c.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    let child = c.spawn().unwrap();
    let pid = child.id().unwrap();
    call.child = Some(child);
    drop(call);
    let next = tokio::time::timeout(Duration::from_secs(20), LOCK.lock()).await.expect("the lock was never freed");
    let alive = crate::local_gpu::pid_alive(pid);
    if alive {
        crate::runner::kill_tree(pid);
    }
    assert!(!alive, "the lock was free while the child still ran");
    assert_eq!(std::fs::read_dir(r.0.join("scratch")).unwrap().count(), 0, "the lock was free before the folder was gone");
    drop(next);
}

#[test]
fn provider_choice() {
    use crate::imagegen::pick_provider;
    assert!(pick_provider("off", true, Some("google")).unwrap_err().contains("off"));
    assert_eq!(pick_provider("chatgpt", false, None), Ok("chatgpt"));
    assert_eq!(pick_provider("google", false, Some(" ")), Ok("google"));
    assert_eq!(pick_provider("google", false, Some("google")), Ok("google"));
    assert!(pick_provider("chatgpt", false, Some("google")).unwrap_err().contains("image_gen_any_provider"));
    assert_eq!(pick_provider("chatgpt", true, Some("google")), Ok("google"));
    assert!(pick_provider("google", true, Some("agy")).is_err());
    assert!(pick_provider("google", true, Some("off")).is_err());
}

/// The one real run: the user's signed-in agy, the self-check, then one simple image. Run by
/// hand: `cargo test real_agy_one_image -- --ignored --nocapture`. Uses the plan's quota.
#[tokio::test]
#[ignore]
async fn real_agy_one_image() {
    let r = root();
    let mut j = AgyJob::for_workspace(&r.0, &r.0.join("ws"), 5).unwrap();
    j.scratch_root = r.0.join("scratch");
    let t0 = Instant::now();
    let show = || {
        for l in STREAM.lock().unwrap().drain(..) {
            println!("REAL STREAM: {}", redact_clip(l.trim(), Shape::OneLine, Cut::Chars(400)).0);
        }
    };
    let check = ensure_runnable(&j, &mut None).await;
    println!("REAL SELF-CHECK ({:.1} s): {check:?}", t0.elapsed().as_secs_f64());
    println!("REAL GATE FILE: {}", std::fs::read_to_string(&j.gate_file).unwrap_or_default());
    show();
    check.unwrap();
    let g = generate(&j, "a small green triangle on a plain white background, simple").await;
    show();
    match &g {
        Ok(g) => {
            let keep = std::env::temp_dir().join(format!("orch-imagegen-agy-real.{}", g.rel[0].rsplit('.').next().unwrap()));
            std::fs::copy(&g.abs[0], &keep).unwrap();
            println!("REAL RUN: {:.1} s, {} -> copied to {}\n{}", g.secs, g.rel.join(", "), keep.display(), g.text());
        }
        Err(e) => println!("REAL RUN failed: {e}"),
    }
    g.unwrap();
}
