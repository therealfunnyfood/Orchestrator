//! Tests for open folder (P28), the report export (P29) and the `/api/open` fix
//! (docs/pipeline-wave4-plan.md Slice 3). Owned by Slice 3.
//!
//! Nothing here opens anything: the folder opener is the recording stub under `cfg(test)`,
//! and `/api/open`'s command is only built (`web::open_command`), never spawned.

use super::*;
use serde_json::json;
use std::ffi::OsStr;
use std::path::PathBuf;

fn tmp(tag: &str) -> crate::pipeline::tests::Tmp {
    crate::pipeline::tests::tmp(&format!("pexp-{tag}"))
}

// ---- /api/open (web.rs `open_command`) ----

/// A plain file `name` in a fresh folder (absolute, drive-letter path).
fn file_in(root: &Path, name: &str) -> PathBuf {
    let p = root.join(name);
    std::fs::write(&p, "x").unwrap();
    p
}

fn program(c: &std::process::Command) -> String {
    c.get_program().to_string_lossy().to_string()
}

fn args(c: &std::process::Command) -> Vec<String> {
    c.get_args().map(|a: &OsStr| a.to_string_lossy().to_string()).collect()
}

/// A stand-in for VS Code's launcher: built into a command, never run.
fn code_cmd(root: &Path) -> PathBuf {
    file_in(root, "code.cmd")
}

#[test]
fn open_editor_refuses_shell_metacharacters_in_the_path() {
    let t = tmp("meta");
    let code = code_cmd(&t);
    for name in ["a&calc.txt", "a|b.txt", "a^b.txt", "a%PATH%b.txt", "a!x!.txt", "a<b", "a>b"] {
        // `<` and `>` can't be in a real file name; the check runs on the path alone.
        let p = t.join(name);
        let r = crate::web::open_command(&p, "editor", None, Some(&code));
        assert!(r.is_err(), "{name} must be refused, got {:?}", r.map(|c| (program(&c), args(&c))));
    }
    let r = crate::web::open_command(&file_in(&t, "x.txt"), "editor", Some(7), Some(&code));
    assert!(r.is_ok(), "a plain path still opens: {:?}", r.err());
}

#[test]
fn open_editor_runs_the_launcher_directly_with_separate_args() {
    let t = tmp("code");
    let code = code_cmd(&t);
    let p = file_in(&t, "notes.md");
    let ps = p.to_string_lossy().to_string();
    let c = crate::web::open_command(&p, "editor", None, Some(&code)).unwrap();
    assert_eq!(program(&c), code.to_string_lossy(), "the launcher by full path, no cmd");
    assert_eq!(args(&c), vec!["-g".to_string(), ps.clone()]);
    let c = crate::web::open_command(&p, "editor", Some(12), Some(&code)).unwrap();
    assert_eq!(args(&c), vec!["-g".to_string(), format!("{ps}:12")]);
    assert!(!args(&c).iter().any(|a| a.eq_ignore_ascii_case("/c")), "no cmd /c");
}

#[test]
fn open_reveal_refuses_a_comma_path_and_keeps_select_for_plain_ones() {
    let t = tmp("reveal");
    let bad = file_in(&t, "out,x.txt");
    assert!(crate::web::open_command(&bad, "reveal", None, None).is_err(), "a comma would split /select");
    let semi = file_in(&t, "a;b.txt");
    assert!(crate::web::open_command(&semi, "reveal", None, None).is_err());
    let ok = file_in(&t, "plain.txt");
    let c = crate::web::open_command(&ok, "reveal", None, None).unwrap();
    assert!(program(&c).to_ascii_lowercase().ends_with("explorer.exe"));
    assert_eq!(args(&c), vec![format!("/select,{}", ok.to_string_lossy())]);
}

#[test]
fn open_plain_and_editor_refuse_paths_shell_safe_refuses() {
    let t = tmp("plain");
    let code = code_cmd(&t);
    let comma = t.join("a,b");
    std::fs::create_dir_all(&comma).unwrap();
    assert!(crate::web::open_command(&comma, "folder", None, None).is_err(), "plain branch: comma");
    assert!(crate::web::open_command(&comma, "editor", None, Some(&code)).is_err(), "editor: comma");
    // Not a drive-absolute path (a client `base` can yield these): refused, never an argument.
    for rel in [r"-x\y.txt", r"rel\y.txt", r"\\server\share\y.txt", r"\\?\C:\y.txt"] {
        let p = Path::new(rel);
        assert!(crate::web::open_command(p, "folder", None, None).is_err(), "{rel}");
        assert!(crate::web::open_command(p, "reveal", None, None).is_err(), "{rel}");
        assert!(crate::web::open_command(p, "editor", None, Some(&code)).is_err(), "{rel}");
    }
    // Without VS Code the editor falls back to Explorer on the same checked path.
    let c = crate::web::open_command(&t, "editor", None, None).unwrap();
    assert!(program(&c).to_ascii_lowercase().ends_with("explorer.exe"));
    assert_eq!(args(&c), vec![t.to_string_lossy().to_string()]);
}

#[test]
fn open_path_static_no_cmd_c_and_explorer_only_where_planned() {
    let web = include_str!("../web.rs");
    assert!(!web.contains("\"/c\""), "no cmd /c in web.rs");
    assert!(!web.contains("Command::new(\"cmd"), "no cmd in web.rs");
    // Explorer only through the opener's resolver (one full path, no PATH search).
    assert!(!web.contains("explorer.exe"), "web.rs names no Explorer of its own");
    assert_eq!(web.matches("Command::new(crate::app::explorer_exe()?)").count(), 2, "both Explorer branches use the shared resolver");
}

#[test]
fn open_editor_looks_for_vs_code_only_in_absolute_path_folders() {
    let t = tmp("codepath");
    let (rel_dir, abs_dir) = (t.join("rel"), t.join("abs"));
    for d in [&rel_dir, &abs_dir] {
        std::fs::create_dir_all(d).unwrap();
        file_in(d, "code.cmd");
    }
    // `rel_dir` written relative to the current folder (same drive), so it would resolve.
    let cwd = std::env::current_dir().unwrap();
    let ups = cwd.components().skip(1).filter(|c| matches!(c, std::path::Component::Normal(_))).count();
    let rel = PathBuf::from(r"..\".repeat(ups)).join(rel_dir.strip_prefix(rel_dir.ancestors().last().unwrap()).unwrap());
    assert!(rel.is_relative() && rel.join("code.cmd").is_file(), "the relative folder resolves from here: {rel:?}");
    let path = |ds: &[&Path]| Some(std::env::join_paths(ds).unwrap());
    assert_eq!(crate::web::find_code(path(&[&rel])), None, "a relative PATH folder is skipped");
    assert_eq!(crate::web::find_code(path(&[&rel, &abs_dir])), Some(abs_dir.join("code.cmd")));
    assert_eq!(crate::web::find_code(None), None);
}

// ---- P28 open folder, P29 report: a test app over a scratch workspace ----

/// A test app whose window workspace is `ws` (the scratch root first: bind it first).
fn setup(tag: &str) -> (crate::pipeline::tests::Tmp, Arc<App>, String) {
    let root = tmp(tag);
    let (data, ws) = (root.join("data"), root.join("ws"));
    std::fs::create_dir_all(&data).unwrap();
    std::fs::create_dir_all(&ws).unwrap();
    let ws = ws.to_string_lossy().to_string();
    let state = json!({"workspace": ws, "open_workspaces": [ws], "projects": {ws.clone(): {"paused": true}}});
    std::fs::write(data.join("state.json"), state.to_string()).unwrap();
    let app = App::new(crate::config::Paths { config_dir: data.clone(), data_dir: data }, "t".repeat(40));
    (root, app, ws)
}

/// Write pipeline `p` to `ws`: stage `s` (output_dir `out`, label `label`) and `items`.
fn write_man(ws: &str, out: Option<&str>, label: &str, items: Value) {
    let v = json!({"schema": crate::pipeline::SCHEMA, "id": "p", "title": "P",
        "stages": [{"id": "s", "label": label, "output_dir": out}], "items": items});
    let dir = Path::new(ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("p.json"), v.to_string()).unwrap();
}

fn seal() -> crate::WindowSeal {
    crate::test_seal()
}

fn opened() -> Vec<PathBuf> {
    OPENED.with(|o| o.borrow().clone())
}

fn open(app: &Arc<App>, item: &str) -> Result<Value, String> {
    app.pipeline_open_folder(&seal(), &json!({"pipeline": "p", "item": item, "stage": "s"}))
}

#[test]
fn open_folder_hands_the_opener_the_checked_dir_without_the_long_prefix() {
    let (_t, app, ws) = setup("open-ok");
    write_man(&ws, Some("out/{item}"), "S", json!([{"id": "ep-1", "title": "One"}]));
    std::fs::create_dir_all(Path::new(&ws).join("out/ep-1")).unwrap();
    open(&app, "ep-1").unwrap();
    let got = opened();
    assert_eq!(got.len(), 1, "opened exactly once: {got:?}");
    let want = Path::new(&ws).join("out/ep-1").canonicalize().unwrap();
    let want = want.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    assert_eq!(got[0].to_string_lossy(), want);
    assert!(!got[0].to_string_lossy().starts_with(r"\\"), "no long-path prefix: {got:?}");
}

#[test]
fn open_folder_refuses_explorer_separators_and_never_calls_the_opener() {
    for (n, out) in ["out,/select,x", "a;b", "a\"b", "x,y"].iter().enumerate() {
        let (_t, app, ws) = setup(&format!("open-sep{n}"));
        write_man(&ws, Some(out), "S", json!([{"id": "ep-1", "title": "One"}]));
        // The folder exists (a quote can't be in a Windows name, so that one never does).
        let _ = std::fs::create_dir_all(Path::new(&ws).join(out.replace('/', r"\")));
        let e = open(&app, "ep-1").unwrap_err();
        assert!(e.starts_with("can't open that folder"), "{out}: {e}");
        assert!(opened().is_empty(), "{out}: the opener must not run: {:?}", opened());
    }
}

#[test]
fn open_folder_refuses_device_names_links_missing_dirs_and_files() {
    let (_t, app, ws) = setup("open-bad");
    let w = Path::new(&ws);
    write_man(&ws, Some("out/{item}"), "S", json!([{"id": "con", "title": "c"}, {"id": "lpt1", "title": "l"},
        {"id": "gone", "title": "g"}, {"id": "file", "title": "f"}, {"id": "jn", "title": "j"}]));
    std::fs::create_dir_all(w.join("out")).unwrap();
    // `con` made through the long form, so the device-name rule (not "missing") refuses it.
    let out = w.join("out").canonicalize().unwrap();
    std::fs::create_dir_all(out.join("con")).unwrap();
    std::fs::create_dir_all(out.join("lpt1")).unwrap();
    std::fs::write(w.join("out/file"), "x").unwrap();
    let elsewhere = w.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    crate::local_setup::tests::junction(&w.join(r"out\jn"), &elsewhere);
    for item in ["con", "lpt1", "gone", "file", "jn"] {
        let e = open(&app, item).unwrap_err();
        assert!(e.starts_with("can't open that folder"), "{item}: {e}");
    }
    // A stage without output_dir, a bad id, an unknown pipeline.
    write_man(&ws, None, "S", json!([{"id": "ep-1", "title": "One"}]));
    assert!(open(&app, "ep-1").is_err());
    assert!(open(&app, "../x").is_err());
    assert!(app.pipeline_open_folder(&seal(), &json!({"pipeline": "nope", "item": "ep-1", "stage": "s"})).is_err());
    assert!(opened().is_empty(), "the opener must never run: {:?}", opened());
}

/// The injection the report must defuse, as agent text in every field it shows.
const EVIL: &str = r"[x](http://evil.example) ![i](y) <script>alert(1)</script> | a | *b* _c_ `d` # e \f ~g~";

/// No markdown or HTML syntax made from agent text: every special character is escaped.
fn assert_inert(md: &str) {
    for (i, c) in md.char_indices() {
        if matches!(c, '[' | ']' | '(' | ')' | '!' | '<' | '>' | '|' | '`' | '*' | '_' | '~') {
            assert!(md[..i].ends_with('\\'), "unescaped {c:?} at {i}: {:?}", &md[i.saturating_sub(30)..(i + 10).min(md.len())]);
        }
    }
    assert!(md.contains(r"\<script\>"), "the tag is there, escaped: {md}");
}

#[test]
fn report_escapes_agent_text_and_keeps_a_title_on_one_line() {
    let (_t, app, ws) = setup("rep-esc");
    write_man(&ws, Some("out"), EVIL, json!([{"id": "ep-1", "title": format!("Evil\r\n===\n- item\n1. {EVIL}"),
        "stages": {"s": {"status": "done", "outputs": [format!("out/{}.txt", EVIL.replace(':', ""))], "check": {"result": "warn"},
        "started": "2026-01-01T10:00:00Z", "finished": "2026-01-01T11:02:03Z"}}}]));
    let p = crate::pipeline::load(Path::new(&ws), "p").unwrap();
    assert!(p.errors.is_empty(), "{:?}", p.errors);
    let r = app.pipeline_report(&seal(), &json!({"pipeline": "p", "item": "ep-1"})).unwrap();
    let md = r["markdown"].as_str().unwrap();
    assert!(r.get("path").is_none(), "no save unless asked");
    let first = md.lines().next().unwrap();
    // Folded mid-line, `===`, `- ` and `1.` are plain text (no underline, list or heading).
    assert!(first.starts_with(r"# Report: Evil === - item 1. \[x\]"), "title folded to one line: {first}");
    assert!(!md.lines().any(|l| l.starts_with('=') || l.starts_with("1.")), "{md}");
    assert!(md.contains(r"\[x\]\(http://evil.example\) \!\[i\]\(y\) \<script\>"), "{md}");
    assert!(md.contains("1h 2m 3s") && md.contains("- Check: warn\n"), "work time from started/finished, check result: {md}");
    assert_inert(md);
}

#[test]
fn esc_folds_control_characters_and_escapes_leading_markers() {
    assert_eq!(esc("a\r\n\t\u{0}b\u{2028}c"), "a b c");
    assert_eq!(esc("- x"), r"\- x");
    assert_eq!(esc("+ x"), r"\+ x");
    assert_eq!(esc("==="), r"\===");
    assert_eq!(esc("12. x"), r"12\. x");
    assert_eq!(esc("v1.2"), "v1.2");
    assert_eq!(esc("![a](b)"), r"\!\[a\]\(b\)");
    assert_eq!(esc("  \n# h"), r"\# h");
}

#[test]
fn report_shows_unknown_for_times_that_are_not_rfc3339_and_lists_trail_and_decisions() {
    let (_t, _app, ws) = setup("rep-time");
    write_man(&ws, Some("out"), "Script", json!([{"id": "ep-1", "title": "One",
        "stages": {"s": {"status": "review", "started": "yesterday at 3", "finished": "2026-01-01T11:00:00Z"}}}]));
    let m = load_clean(&ws, "p").unwrap();
    let d = Decision { verdict: "approved".into(), source: "window".into(), at: 1_767_265_200.0, ..Default::default() };
    let decided = BTreeMap::from([("s".to_string(), d)]);
    let trail = json!([{"at": 1_767_265_000.0, "stage": "s", "status": "working", "agent": "w[1](x)"},
        {"at": 1_767_265_200.0, "stage": "s", "verdict": "approved", "source": "window"}]);
    let md = report_md(&m, "ep-1", &decided, Some(&trail), 1_767_265_300.0).unwrap();
    assert!(md.contains("- Work time: unknown · started unknown, finished 2026-01-01T11:00:00+00:00"), "{md}");
    assert!(!md.contains("yesterday"), "a time that isn't RFC 3339 is never shown: {md}");
    assert!(md.contains("- Decision: approved at "), "{md}");
    assert!(md.contains("## Handoffs") && md.contains(r" s working by w\[1\]\(x\)") && md.contains(" s approved · from the window"), "{md}");
    assert!(report_md(&m, "nope", &decided, None, 0.0).is_err());
}

/// Live-pass P29: an approval of outputs that changed since (the board shows the cell
/// waiting again) is no longer in force, so the report doesn't list it either.
#[test]
fn report_lists_only_a_decision_still_in_force_as_on_the_board() {
    let (_t, app, ws) = setup("rep-stale");
    let v = json!({"schema": crate::pipeline::SCHEMA, "id": "p", "title": "P",
        "stages": [{"id": "s", "label": "Script", "gate": "user"}],
        "items": [{"id": "ep-1", "stages": {"s": {"status": "review", "outputs": ["out/a.txt"]}}},
            {"id": "ep-2", "stages": {"s": {"status": "review", "outputs": ["out/b.txt"]}}}]});
    let dir = Path::new(&ws).join(".orchestrator/pipelines");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(Path::new(&ws).join("out")).unwrap();
    std::fs::write(Path::new(&ws).join("out/a.txt"), "take 1").unwrap();
    std::fs::write(Path::new(&ws).join("out/b.txt"), "other take").unwrap();
    std::fs::write(dir.join("p.json"), v.to_string()).unwrap();
    let cell = |item: &str| app.pipeline_board(&ws, "p", &crate::pipeline::load(Path::new(&ws), "p").unwrap())["cells"][format!("{item}/s")].clone();
    let board = || cell("ep-1");
    // ep-2's own decision (in force) must never show in ep-1's report.
    for (item, verdict) in [("ep-1", "approved"), ("ep-2", "redo")] {
        let fp = cell(item)["fingerprint"].as_str().unwrap().to_string();
        let d = Decision { verdict: verdict.into(), source: "window".into(), fingerprint: fp, at: 1_767_265_200.0, ..Default::default() };
        app.store.lock().unwrap().pipeline_decisions.insert(pd::decision_key(&ws, "p", item, "s"), d);
    }
    assert_eq!(board()["state"], "approved");
    assert_eq!(cell("ep-2")["state"], "redo");
    let md = |app: &Arc<App>| app.pipeline_report(&seal(), &json!({"pipeline": "p", "item": "ep-1"})).unwrap()["markdown"].as_str().unwrap().to_string();
    assert!(md(&app).contains("- Decision: approved at ") && !md(&app).contains("redo"), "{}", md(&app));
    // The agent changes the outputs: the board waits again, and the report has no decision.
    std::fs::write(Path::new(&ws).join("out/a.txt"), "take 2, longer").unwrap();
    assert_eq!(board()["state"], "awaiting");
    assert!(!md(&app).contains("- Decision:"), "{}", md(&app));
}

fn report_path(ws: &str) -> PathBuf {
    Path::new(ws).join(r".orchestrator\pipelines\reports\p\ep-1.md")
}

fn save(app: &Arc<App>, extra: Value) -> Result<Value, String> {
    let mut a = json!({"pipeline": "p", "item": "ep-1", "save": true});
    a.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    app.pipeline_report(&seal(), &a)
}

#[test]
fn report_save_writes_into_the_workspace_and_overwrites_a_plain_file() {
    let (t, app, ws) = setup("rep-save");
    write_man(&ws, Some("out"), "S", json!([{"id": "ep-1", "title": "First"}]));
    // A client path is ignored: the path is built from the checked ids.
    let stray = t.join("stray.md");
    let r = save(&app, json!({"path": stray.to_string_lossy(), "dir": t.to_string_lossy()})).unwrap();
    assert!(!stray.exists());
    let p = report_path(&ws);
    assert_eq!(r["path"].as_str().unwrap(), p.to_string_lossy());
    assert_eq!(std::fs::read_to_string(&p).unwrap(), r["markdown"].as_str().unwrap());
    write_man(&ws, Some("out"), "S", json!([{"id": "ep-1", "title": "Second"}]));
    save(&app, json!({})).unwrap();
    assert!(std::fs::read_to_string(&p).unwrap().starts_with("# Report: Second"));
    let left: Vec<_> = std::fs::read_dir(p.parent().unwrap()).unwrap().flatten().map(|e| e.file_name()).collect();
    assert_eq!(left.len(), 1, "no temp files left: {left:?}");
}

#[test]
fn report_save_refuses_a_junction_on_the_way_and_a_hard_linked_target() {
    let (t, app, ws) = setup("rep-link");
    write_man(&ws, Some("out"), "S", json!([{"id": "ep-1", "title": "One"}]));
    let w = Path::new(&ws);
    let outside = t.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    crate::local_setup::tests::junction(&w.join(r".orchestrator\pipelines\reports"), &outside);
    let e = save(&app, json!({})).unwrap_err();
    assert!(e.contains("link or junction"), "{e}");
    assert!(!outside.join("p").join("ep-1.md").exists(), "no report written through the junction");
    std::fs::remove_dir(w.join(r".orchestrator\pipelines\reports")).unwrap();
    // The target is a second name of a file elsewhere.
    let victim = t.join("victim.txt");
    std::fs::write(&victim, "keep").unwrap();
    std::fs::create_dir_all(w.join(r".orchestrator\pipelines\reports\p")).unwrap();
    std::fs::hard_link(&victim, report_path(&ws)).unwrap();
    let e = save(&app, json!({})).unwrap_err();
    assert!(e.contains("isn't a plain file"), "{e}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep");
}

#[test]
fn report_save_never_makes_a_folder_through_a_junction() {
    let (t, app, ws) = setup("rep-mk");
    write_man(&ws, Some("out"), "S", json!([{"id": "ep-1", "title": "One"}]));
    // `reports` is a junction to a folder outside the workspace: refused before anything
    // (even an empty `<pid>` folder) is made in it.
    let outside = t.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    crate::local_setup::tests::junction(&Path::new(&ws).join(r".orchestrator\pipelines\reports"), &outside);
    let e = save(&app, json!({})).unwrap_err();
    assert!(e.contains("link or junction"), "{e}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "no folder made through the junction");
}

#[test]
fn report_save_refuses_windows_device_names() {
    let t = tmp("rep-dev");
    for (pid, item) in [("con", "ep-1"), ("p", "nul"), ("com1", "x"), ("p", "lpt9"), ("aux", "prn")] {
        let e = save_report(&t, pid, item, "x").unwrap_err();
        assert!(e.contains("reserved"), "{pid}/{item}: {e}");
    }
    assert!(!t.join(".orchestrator").exists(), "refused before any folder is made");
    assert!(save_report(&t, "p", "ep-1", &"x".repeat(REPORT_MAX + 1)).is_err(), "over 1 MB");
}

#[test]
fn export_ui_is_textcontent_only_and_never_uses_api_open() {
    let js = include_str!("../../ui/pipe_export.js");
    for bad in ["innerHTML", "outerHTML", "insertAdjacentHTML", "/api/open", "openPath(", "api(\"/api"] {
        assert!(!js.contains(bad), "pipe_export.js must not use {bad}");
    }
    for op in ["\"pipeline_open_folder\"", "\"pipeline_report\""] {
        assert!(js.contains(&format!("ipcCall({op}")), "pipe_export.js calls {op} over IPC");
    }
}
