//! Tests for `plan_exec` (slice 6). Fakes only: `rg` is findstr renamed; nothing shows on screen.

use super::*;
use crate::tasks::Step;
use std::ffi::OsString;

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("orch-plan-exec-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A fake `rg`: findstr renamed (`rg -n needle file` exits 0 when found, 1 when not).
fn fake_rg(base: &Path) -> OsString {
    let tools = base.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::copy(r"C:\Windows\System32\findstr.exe", tools.join("rg.exe")).unwrap();
    tools.into_os_string()
}

fn step(text: &str, verify: &str) -> Step {
    Step { text: text.into(), acceptance: "it is there".into(), verify: verify.into() }
}

/// A workspace with task-1 (the given steps) and a worktree folder beside it.
fn setup(tag: &str, steps: Vec<Step>) -> (PathBuf, PathBuf, PathBuf) {
    let base = dir(tag);
    let (ws, wt) = (base.join("ws"), base.join("wt"));
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::create_dir_all(&wt).unwrap();
    let t = tasks::create(&ws, Task { title: "Plan".into(), steps, ..Default::default() }).unwrap();
    assert_eq!(t.id, 1);
    (base, ws, wt)
}

#[test]
fn the_models_report_lines_parse() {
    let r = parse_report("did it\nstep 1: PASS added fn\n- `step 2: FAIL no such file`\nStep 3:pass ok\nstep x: PASS\nstep 4: MAYBE\nstep 1: FAIL redo");
    assert_eq!(r.get(&1), Some(&(false, "redo".to_string())), "the last line wins");
    assert_eq!(r.get(&2), Some(&(false, "no such file".to_string())));
    assert_eq!(r.get(&3), Some(&(true, "ok".to_string())));
    assert_eq!(r.len(), 3);
}

#[test]
fn verify_commands_split_without_a_shell() {
    assert_eq!(split_command(r#"rg -n "fn a(b" src/x.rs"#).unwrap(), ["rg", "-n", "fn a(b", "src/x.rs"]);
    assert_eq!(split_command("rg -n 'a|b' ''").unwrap(), ["rg", "-n", "a|b", ""]);
    for bad in ["rg x | tail", "cargo test && rm -rf x", "rg x > out", "rg $(evil)", "rg 'x", "", "a; b", "rg %PATH%"] {
        assert!(split_command(bad).is_err(), "{bad}");
    }
}

#[test]
fn only_read_only_programs_run_at_l2() {
    let argv = |c: &str| split_command(c).unwrap();
    for ok in ["rg -n needle src/a.rs", "rg.exe -F -e x .", "findstr /n x a.txt", "rg -n -- -z a.txt"] {
        assert_eq!(read_only(&argv(ok)), None, "{ok}");
    }
    for bad in ["cargo test -q x", "python t.py", "rg --pre=./x.bat y .", "rg --pre ./x y", "rg --pre-glob '*' y", "rg -nz x .",
        "rg --search-zip x .", "rg --hostname-bin=./h x .", r"C:\tools\rg.exe x .", "./rg x .", "cmd /c mkdir m", "git diff --exit-code"] {
        assert!(read_only(&argv(bad)).is_some(), "{bad}");
    }
}

#[test]
fn a_program_inside_the_worktree_or_on_a_relative_path_is_never_used() {
    let base = dir("find");
    let wt = base.join("wt");
    let planted = wt.join("bin");
    std::fs::create_dir_all(&planted).unwrap();
    std::fs::write(planted.join("rg.exe"), "x").unwrap();
    let real = fake_rg(&base);
    let path = std::env::join_paths([planted.clone(), PathBuf::from("bin"), PathBuf::from(&real)]).unwrap();
    assert_eq!(find_program("rg", &path, &wt), Some(std::fs::canonicalize(PathBuf::from(&real)).unwrap().join("rg.exe")));
    let only_planted = std::env::join_paths([planted]).unwrap();
    assert_eq!(find_program("rg", &only_planted, &wt), None);
}

/// The orchestrator's decision (2026-12-01): at L2 the app never runs code from the
/// worktree. A build/test/script verify is DEFERRED to the reviewer, not run; a program
/// planted in the worktree under an allowed name is not run either.
#[test]
fn l2_never_runs_worktree_code() {
    let base = dir("noexec");
    let wt = base.join("wt");
    let planted = wt.join("bin");
    std::fs::create_dir_all(&planted).unwrap();
    // cmd.exe planted as "rg": `rg /c mkdir m2` would make a folder if it ran.
    std::fs::copy(r"C:\Windows\System32\cmd.exe", planted.join("rg.exe")).unwrap();
    let path = std::env::join_paths([planted]).unwrap();
    assert!(matches!(verify(&wt, "cmd /c mkdir m1", &path), Check::Deferred(_)));
    assert!(matches!(verify(&wt, "cargo test -q x", &path), Check::Deferred(_)));
    assert!(matches!(verify(&wt, "rg /c mkdir m2", &path), Check::Deferred(_)));
    // With the system folder on PATH, the real cmd would be found if it were allowed.
    let sys = std::env::join_paths([PathBuf::from(r"C:\Windows\System32")]).unwrap();
    assert!(matches!(verify(&wt, "cmd /c mkdir m3", &sys), Check::Deferred(_)));
    for m in ["m1", "m2", "m3"] {
        assert!(!wt.join(m).exists(), "{m}: the app ran a command that runs code");
    }
}

#[test]
fn a_read_only_verify_runs_hidden_and_its_exit_code_decides() {
    let base = dir("run");
    let path = fake_rg(&base);
    let base = base.join("wt");
    std::fs::create_dir_all(&base).unwrap();
    std::fs::write(base.join("n.txt"), "a\nneedle\n").unwrap();
    assert!(matches!(verify(&base, "rg -n needle n.txt", &path), Check::Pass(e) if e.contains("needle")));
    assert!(matches!(verify(&base, "rg -n nothere n.txt", &path), Check::Fail(e) if e.starts_with("exit 1")));
    assert!(matches!(verify(&base, "", &path), Check::Fail(_)));
    assert!(matches!(verify(&base, "rg x | tail", &path), Check::Fail(_)));
    let none = OsString::new();
    assert!(matches!(verify(&base, "rg -n needle n.txt", &none), Check::Deferred(e) if e.contains("isn't installed")));
}

#[test]
fn plans_a_local_model_cant_follow_are_refused() {
    let ok = Task { steps: vec![step("Add fn a to src/x.rs", "rg -n 'fn a' src/x.rs")], ..Default::default() };
    assert_eq!(lint(&ok), (vec![], vec![]));
    assert!(lint(&Task::default()).0[0].contains("no numbered steps"));
    let many = Task { steps: (0..16).map(|_| step("x", "rg x")).collect(), ..Default::default() };
    assert!(lint(&many).0.iter().any(|e| e.contains("16 steps")));
    let bad = Task { steps: vec![Step { text: "Clean up the module".into(), acceptance: "".into(), verify: "cargo test && x".into() }], ..Default::default() };
    let (errs, warns) = lint(&bad);
    assert!(errs.iter().any(|e| e.contains("no acceptance")) && errs.iter().any(|e| e.contains("shell")), "{errs:?}");
    assert!(warns[0].contains("clean up"), "{warns:?}");
}

/// The app decides each step: the model's PASS alone never passes a step, its FAIL or
/// silence fails it, and a deferred step goes to the reviewer.
#[test]
fn the_app_not_the_model_decides_each_step() {
    let (base, ws, wt) = setup("decide", vec![step("Add needle", "rg -n needle n.txt"), step("Add test", "cargo test -q t")]);
    let path = fake_rg(&base);
    // The model says PASS, but the file has no needle: the app's verify fails the step.
    let o = check_attempt(&ws, &wt, 1, "step 1: PASS added\nstep 2: PASS added", false, &path).unwrap();
    assert!(!o.pass && o.failed == vec![1] && o.attempt == 1, "{o:?}");
    std::fs::write(wt.join("n.txt"), "needle\n").unwrap();
    // The app's verify passes, but the model said FAIL: still FAIL.
    let o = check_attempt(&ws, &wt, 1, "step 1: FAIL unsure\nstep 2: PASS", false, &path).unwrap();
    assert_eq!((o.pass, o.failed.clone(), o.failed_total), (false, vec![1], 2));
    // Escalated now (K = 2): another attempt is refused.
    assert!(gate(&ws, &wt, 1).unwrap_err().contains("escalated to a Claude builder"));
    let log = tasks::read_task_log(&ws, 1);
    assert!(log.contains("step 1 (attempt 1): FAIL (model: PASS added; app verify `rg -n needle n.txt`: FAIL exit 1"), "{log}");
    assert!(log.contains("step 2 (attempt 1): DEFERRED"), "{log}");
    assert!(log.contains("attempt 2: FAIL (steps 1)"), "{log}");
    assert_eq!(failed_attempts(&ws, 1), 2, "step lines don't count as attempts");
}

#[test]
fn a_pass_lists_the_deferred_steps_for_the_reviewer() {
    let (base, ws, wt) = setup("pass", vec![step("Add needle", "rg -n needle n.txt"), step("Add test", "cargo test -q t")]);
    let path = fake_rg(&base);
    std::fs::write(wt.join("n.txt"), "needle\n").unwrap();
    let o = check_attempt(&ws, &wt, 1, "step 1: PASS added\nstep 2: PASS added test", false, &path).unwrap();
    assert!(o.pass && o.failed.is_empty() && o.deferred.len() == 1 && o.deferred[0].0 == 2, "{o:?}");
    let r = report(1, &o);
    assert!(r.contains("PASS") && r.contains("reviewer must run") && r.contains("cargo test -q t"), "{r}");
    // A turn that ended in an error fails the attempt whatever the steps say.
    let o = check_attempt(&ws, &wt, 1, "step 1: PASS\nstep 2: PASS", true, &path).unwrap();
    assert!(!o.pass && o.failed_total == 1, "{o:?}");
    assert!(report(1, &o).contains("1 local attempt left"), "{}", report(1, &o));
    assert!(gate(&ws, &wt, 1).is_ok(), "one failure: not escalated yet");
    let o = check_attempt(&ws, &wt, 1, "", false, &path).unwrap();
    assert!(!o.pass && o.failed == vec![1, 2], "no report: every step fails");
    assert!(report(1, &o).contains("escalated") && report(1, &o).contains("tasks/task-1/log.md"));
}

#[test]
fn the_gate_wants_a_good_plan_and_a_folder_away_from_the_task_files() {
    let (_base, ws, wt) = setup("gate", vec![step("Add needle", "rg -n needle n.txt")]);
    assert!(gate(&ws, &wt, 1).is_ok());
    assert!(gate(&ws, &ws, 1).unwrap_err().contains("contains the task files"), "cwd = workspace");
    assert!(gate(&ws.join("sub"), &ws, 1).is_err(), "no such task");
    let t = tasks::create(&ws, Task { title: "No steps".into(), ..Default::default() }).unwrap();
    assert!(gate(&ws, &wt, t.id).unwrap_err().contains("no numbered steps"));
}
