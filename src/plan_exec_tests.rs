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
    for ok in ["rg -n needle src/a.rs", "rg.exe -F -e x .", "findstr /n x a.txt", "rg -n -e -x a.txt", "rg --regexp=x a.txt"] {
        assert_eq!(read_only(&argv(ok)), None, "{ok}");
    }
    for bad in ["cargo test -q x", "python t.py", "rg --pre=./x.bat y .", "rg --pre ./x y", "rg --pre-glob '*' y", "rg -nz x .",
        "rg --search-zip x .", "rg --hostname-bin=./h x .", r"C:\tools\rg.exe x .", "./rg x .", "cmd /c mkdir m", "git diff --exit-code"] {
        assert!(read_only(&argv(bad)).is_some(), "{bad}");
    }
}

/// Review s6 HIGH-1: `--` can be the value of -e/-g, and rg then still reads later arguments
/// as flags. Real ripgrep ran the planted program for the first command here.
#[test]
fn a_double_dash_never_hides_a_later_flag_from_the_check() {
    let argv = |c: &str| split_command(c).unwrap();
    for bad in ["rg -e -- --pre=wt/x.exe x .", "rg -g -- --pre=wt/x.exe x .", "rg --regexp=-- --pre=wt/x.exe x .",
        "rg --glob=-- --pre wt/x.exe x .", "rg -e -- -nz x .", "rg -ne -- --search-zip x .", "rg -g -- --hostname-bin=h x .",
        "rg -n -- x .", "rg -n -- -z a.txt", "rg -e x -- y"] {
        assert!(read_only(&argv(bad)).is_some(), "{bad}");
    }
    assert!(read_only(&argv("rg -e -- x .")).unwrap().contains("bare `--`"));
}

/// Re-review LOW-1: rg flags are an allowlist, so a flag the app doesn't know (one a future
/// rg might add) is refused; known read-only flags pass in both value forms.
#[test]
fn rg_flags_are_an_allowlist() {
    let argv = |c: &str| split_command(c).unwrap();
    for ok in ["rg --pretty x .", "rg -nw -e x a.txt", "rg -C2 -g '*.rs' --glob=x --max-count 3 x .", "rg --type=rust -t py -i x",
        "rg -uu --hidden --no-ignore-vcs -l x", "rg -ie x .", "rg --regexp=-x .", "rg -m5 -A 1 x ."] {
        assert_eq!(read_only(&argv(ok)), None, "{ok}");
    }
    for bad in ["rg --exec=x y .", "rg --exec x y .", "rg --pretty=1 x .", "rg -L x .", "rg -nZ x .", "rg -C2x y .", "rg -gx y .", "rg -tpy x .",
        "rg -f pats.txt .", "rg - x", "rg --PRE=x y .", "rg --type-add=x:*.x y .", "rg --replace=x y ."] {
        assert!(read_only(&argv(bad)).is_some(), "{bad}");
    }
    assert!(read_only(&argv("rg --exec=x y .")).unwrap().contains("isn't on the app's list"));
    assert!(read_only(&argv("rg --pre-glob=x y .")).unwrap().contains("runs other programs"));
    assert!(read_only(&argv("rg -nz x .")).unwrap().contains("runs other programs"), "-z is named, not just unknown");
}

#[test]
fn a_program_inside_the_worktree_or_on_a_relative_path_is_never_used() {
    let base = dir("find");
    let wt = base.join("wt");
    let planted = wt.join("bin");
    std::fs::create_dir_all(&planted).unwrap();
    std::fs::write(planted.join("rg.exe"), "x").unwrap();
    let real = fake_rg(&base);
    let path = std::env::join_paths([planted.clone(), PathBuf::from(&real)]).unwrap();
    assert_eq!(find_program("rg", &path, &wt), Some(std::fs::canonicalize(PathBuf::from(&real)).unwrap().join("rg.exe")));
    let only_planted = std::env::join_paths([planted]).unwrap();
    assert_eq!(find_program("rg", &only_planted, &wt), None);
    // A relative entry that does lead to an rg (from the test process's folder) is skipped:
    // it would resolve against whatever folder the app runs in.
    let here = std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap();
    let there = std::fs::canonicalize(PathBuf::from(&real)).unwrap();
    let names = |p: &Path| p.components().filter_map(|c| match c { std::path::Component::Normal(n) => Some(n.to_os_string()), _ => None }).collect::<Vec<_>>();
    let (h, t) = (names(&here), names(&there));
    let common = h.iter().zip(&t).take_while(|(a, b)| a.to_ascii_lowercase() == b.to_ascii_lowercase()).count();
    let mut rel = PathBuf::new();
    for _ in common..h.len() {
        rel.push("..");
    }
    for n in &t[common..] {
        rel.push(n);
    }
    assert!(rel.is_relative() && rel.join("rg.exe").is_file(), "{}", rel.display());
    assert_eq!(find_program("rg", &std::env::join_paths([rel]).unwrap(), &wt), None, "relative PATH entry used");
}

/// RIPGREP_CONFIG_PATH would let a config file add flags (like --pre): the app's verify run
/// never inherits it. The fake rg here is cmd.exe, outside the worktree; it exits 1 if it sees the variable.
#[test]
fn a_verify_run_never_sees_ripgrep_config_path() {
    let base = dir("rgcfg");
    let tools = base.join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::copy(r"C:\Windows\System32\cmd.exe", tools.join("rg.exe")).unwrap();
    let wt = base.join("wt");
    std::fs::create_dir_all(&wt).unwrap();
    let path = tools.into_os_string();
    let (c, probe) = {
        // Process-wide variables, cleared again when the guard drops (even on a panic).
        let _env = EnvGuard::set(&[("RIPGREP_CONFIG_PATH", base.join("rgrc").into_os_string()), ("ORCH_S6_PROBE", "1".into())]);
        // The probe shows a variable that is passed on is seen.
        (verify(&wt, "rg /c if defined RIPGREP_CONFIG_PATH exit 1", &path), verify(&wt, "rg /c if defined ORCH_S6_PROBE exit 1", &path))
    };
    assert!(matches!(c, Check::Pass(_)), "{c:?}");
    assert!(matches!(probe, Check::Fail(_)), "{probe:?}");
    assert!(std::env::var_os("RIPGREP_CONFIG_PATH").is_none() && std::env::var_os("ORCH_S6_PROBE").is_none(), "the guard cleared them");
}

/// Sets process-wide env vars for one test and puts back their earlier values on drop.
struct EnvGuard(Vec<(&'static str, Option<OsString>)>);

impl EnvGuard {
    fn set(vars: &[(&'static str, OsString)]) -> EnvGuard {
        let saved = vars.iter().map(|(k, _)| (*k, std::env::var_os(k))).collect();
        for (k, v) in vars {
            std::env::set_var(k, v);
        }
        EnvGuard(saved)
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        for (k, old) in &self.0 {
            match old {
                Some(v) => std::env::set_var(k, v),
                None => std::env::remove_var(k),
            }
        }
    }
}

#[test]
fn env_guard_puts_back_earlier_values() {
    std::env::set_var("ORCH_S6_GUARD", "before");
    {
        let _g = EnvGuard::set(&[("ORCH_S6_GUARD", "during".into()), ("ORCH_S6_GUARD_NEW", "x".into())]);
        assert_eq!(std::env::var("ORCH_S6_GUARD").unwrap(), "during");
    }
    assert_eq!(std::env::var("ORCH_S6_GUARD").unwrap(), "before");
    assert!(std::env::var_os("ORCH_S6_GUARD_NEW").is_none());
    std::env::remove_var("ORCH_S6_GUARD");
}

/// Review s6 MED-1 (9d808a4): findstr reads file and folder lists from /F: /G: /D: (which
/// the UNC check didn't see) and maps fullwidth '＼' to '\'. Its flags are an allowlist now,
/// and every verify argument must be ASCII.
#[test]
fn findstr_flags_are_an_allowlist_and_args_are_ascii() {
    let argv = |c: &str| split_command(c).unwrap();
    for ok in ["findstr /n x a.txt", "findstr /N /I /C:two words a.txt", "findstr -n -r x a.txt", "findstr /offline /s x *.rs"] {
        assert_eq!(read_only(&argv(ok)), None, "{ok}");
    }
    for bad in [r"findstr /F:\\host\s\list.txt x", r"findstr /f:list.txt x", r"findstr /G:\\host\s\pats x a.txt", "findstr /g:pats x a.txt",
        r"findstr '/D:a;\\host\s' x *.txt", "findstr '-d:a;b' x *.txt", "findstr /d:a x *.txt", "findstr /A:4f x a.txt", "findstr /ni x a.txt", "findstr /Q x a.txt"] {
        let why = read_only(&argv(bad));
        assert!(why.as_deref().is_some_and(|w| w.contains("list of read-only flags")), "{bad}: {why:?}");
    }
    for bad in ["findstr /n x ＼＼host＼share＼a.txt", "rg -n x ＼＼host＼share", "rg -n café a.txt", "findstr /C:é a.txt"] {
        let why = read_only(&argv(bad));
        assert!(why.as_deref().is_some_and(|w| w.contains("non-ASCII")), "{bad}: {why:?}");
    }
}

/// Reviewer note on 3ce16dd: a UNC or device path makes rg (or findstr) connect to another
/// machine, sending the user's credentials. Refused in both slash styles and any case.
#[test]
fn network_and_device_paths_are_refused() {
    let argv = |c: &str| split_command(c).unwrap();
    for bad in [r"rg -n x \\host\share", "rg -n x //host/share", r"rg x \\?\UNC\host\s", r"rg x \\.\pipe\p", r"rg x \/HOST/s",
        r"rg x /\host\s", r"rg -g=\\host\s x .", r"rg --glob=//host/s x .", r"findstr /n x \\host\share\a.txt", r"rg x \??\UNC\h\s",
        r"rg x \\?\unc\HOST\s"] {
        let why = read_only(&argv(bad));
        assert!(why.as_deref().is_some_and(|w| w.contains("network or device path")), "{bad}: {why:?}");
    }
    for ok in [r"rg -n x src\a.rs", "rg -n x ./a.rs", "rg -n x /a"] {
        assert_eq!(read_only(&argv(ok)), None, "{ok}");
    }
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
    let log = tasks::read_task_log(&ws, 1).unwrap();
    assert!(log.contains("step 1 (attempt 1): FAIL (model: PASS added; app verify `rg -n needle n.txt`: FAIL exit 1"), "{log}");
    assert!(log.contains("step 2 (attempt 1): DEFERRED"), "{log}");
    assert!(log.contains("attempt 2: FAIL (steps 1)"), "{log}");
    assert_eq!(failed_attempts(&ws, 1), Ok(2), "step lines don't count as attempts");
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
    // A folder above the workspace contains its task files too.
    let above = ws.parent().unwrap();
    assert!(gate(&ws, above, 1).unwrap_err().contains("contains the task files"), "cwd = an ancestor");
    // A worktree with its own .orchestrator/ is refused (review s6 LOW-3).
    std::fs::create_dir_all(wt.join(tasks::DIR)).unwrap();
    assert!(gate(&ws, &wt, 1).unwrap_err().contains("may not contain one"));
    std::fs::remove_dir_all(wt.join(tasks::DIR)).unwrap();
    assert!(gate(&ws, &wt, 1).is_ok());
    assert!(gate(&ws.join("sub"), &ws, 1).is_err(), "no such task");
    let t = tasks::create(&ws, Task { title: "No steps".into(), ..Default::default() }).unwrap();
    assert!(gate(&ws, &wt, t.id).unwrap_err().contains("no numbered steps"));
}

/// Review s6 LOW-1: a log the app can't read fails closed (no turn), not as "no failures".
#[test]
fn an_unreadable_log_refuses_the_turn() {
    let (_base, ws, wt) = setup("unreadable", vec![step("Add needle", "rg -n needle n.txt")]);
    // A folder where the log file should be: reading it is an error (not "not found").
    std::fs::create_dir_all(ws.join(tasks::DIR).join(tasks::task_log_rel(1))).unwrap();
    assert!(tasks::read_task_log(&ws, 1).is_err());
    assert!(gate(&ws, &wt, 1).is_err(), "an unreadable log must refuse the turn");
}

/// Review s6 MED-1: an attempt the app can't check (here the task file vanished) is still
/// logged as a failed attempt and counts toward K.
#[test]
fn an_attempt_the_app_cannot_check_still_counts() {
    let (base, ws, wt) = setup("nocheck", vec![step("Add needle", "rg -n needle n.txt")]);
    let path = fake_rg(&base);
    let task_file = ws.join(tasks::DIR).join("tasks").join("task-1.md");
    let saved = std::fs::read(&task_file).unwrap();
    std::fs::remove_file(&task_file).unwrap();
    let o = check_or_fail(&ws, &wt, 1, "step 1: PASS", false, &path).unwrap();
    assert!(!o.pass && o.failed_total == 1 && o.attempt == 1, "{o:?}");
    assert_eq!(failed_attempts(&ws, 1), Ok(1));
    assert!(tasks::read_task_log(&ws, 1).unwrap().contains("attempt 1: FAIL (the app couldn't check the work"));
    std::fs::write(&task_file, saved).unwrap();
    record_failed(&ws, 1, "the app's check stopped").unwrap();
    assert!(gate(&ws, &wt, 1).unwrap_err().contains("escalated"));
}
