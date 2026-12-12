use super::*;
use crate::policy::pathrule::tests::{Panics, Root};

fn call(tool: &str, input: Value, cwd: &str) -> Value {
    json!({"hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input, "cwd": cwd})
}

/// Run the whole hook (scope file, closure file, stdin, exit code) on one input.
fn exit_code(scope: &Scope, input: &str) -> (i32, String, String) {
    exit_code_with(scope, Some(&[]), input)
}

/// `exit_code` with an import closure (None = no closure file written).
fn exit_code_with(scope: &Scope, closure: Option<&[PathBuf]>, input: &str) -> (i32, String, String) {
    let dir = std::env::temp_dir().join(format!("orch-s2box-scope-{}", rand::random::<u32>()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("scope.json");
    std::fs::write(&f, serde_json::to_string(scope).unwrap()).unwrap();
    let c = dir.join("closure.json");
    if let Some(list) = closure {
        std::fs::write(&c, serde_json::to_string(list).unwrap()).unwrap();
    }
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = answer(Some(&f), Some(&c), &mut input.as_bytes(), &mut out, &mut err, &pathrule::Os);
    let _ = std::fs::remove_dir_all(&dir);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

#[test]
fn the_hook_refuses_every_write_deny_path() {
    let r = Root::new("hookw");
    std::fs::create_dir_all(r.ws().join("a").join("b")).unwrap();
    std::fs::write(r.ws().join("a").join("b").join(".git"), "gitdir: x").unwrap();
    let s = r.scope();
    let cwd = r.ws().to_string_lossy().into_owned();
    for rel in [
        "a/b/.git", "a/.gitattributes", ".vscode/tasks.json", ".envrc", "x/HEAD", "x/head", "HEAD.", "GIT~1/config", "GIT~1/hooks/pre-commit",
        ".git::$DATA", ".git:x", ".GiT/hooks/x", "NUL.txt",
    ] {
        for tool in ["Edit", "Write", "MultiEdit"] {
            let d = decide(&s, &call(tool, json!({"file_path": r.at(rel)}), &cwd), &pathrule::Os);
            assert!(matches!(d, Decision::Block(_)), "{tool} {rel}: {d:?}");
        }
        let d = decide(&s, &call("NotebookEdit", json!({"notebook_path": r.at(rel)}), &cwd), &pathrule::Os);
        assert!(matches!(d, Decision::Block(_)), "NotebookEdit {rel}: {d:?}");
    }
    assert_eq!(decide(&s, &call("Edit", json!({"file_path": r.at("src/a.rs"), "old_string": "a", "new_string": "b"}), &cwd), &pathrule::Os), Decision::Allow);
    assert_eq!(decide(&s, &call("Read", json!({"file_path": r.at("src/a.rs")}), &cwd), &pathrule::Os), Decision::Allow);
    // Relative or `~` paths are refused: the CLI may read them another way.
    for p in ["src/a.rs", "~/x", "/x", "\\x"] {
        assert!(matches!(decide(&s, &call("Read", json!({"file_path": p}), &cwd), &pathrule::Os), Decision::Block(_)), "{p}");
    }
    // A second path field (ambiguous) is refused.
    let two = json!({"file_path": r.at("src/a.rs"), "notebook_path": r.at(".env")});
    assert!(matches!(decide(&s, &call("Write", two, &cwd), &pathrule::Os), Decision::Block(_)));
}

#[test]
fn glob_and_grep_are_checked_by_path_and_pattern() {
    let r = Root::new("hookg");
    let s = r.scope();
    let cwd = r.ws().to_string_lossy().into_owned();
    let os = &pathrule::Os;
    assert_eq!(decide(&s, &call("Glob", json!({"pattern": "**/*.rs"}), &cwd), os), Decision::Allow);
    assert_eq!(decide(&s, &call("Grep", json!({"pattern": "fn main", "path": r.at("src"), "glob": "*.rs"}), &cwd), os), Decision::Allow);
    assert!(matches!(decide(&s, &call("Glob", json!({"pattern": "**/.env*"}), &cwd), os), Decision::Block(_)));
    assert!(matches!(decide(&s, &call("Glob", json!({"pattern": "*", "path": "C:\\Windows"}), &cwd), os), Decision::Block(_)));
    assert!(matches!(decide(&s, &call("Grep", json!({"pattern": "x", "path": r.at(".env")}), &cwd), os), Decision::Block(_)));
    assert!(matches!(decide(&s, &call("Grep", json!({"pattern": "x", "glob": "../**"}), &cwd), os), Decision::Block(_)));
    // No path and a working folder outside: refused.
    assert!(matches!(decide(&s, &call("Glob", json!({"pattern": "*"}), "C:\\Windows"), os), Decision::Block(_)));
}

#[test]
fn shell_and_web_tools_ask_app_tools_get_no_decision_and_unknown_path_tools_are_blocked() {
    let s = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    for (tool, input) in [
        ("Bash", json!({"command": "cat .env"})), ("PowerShell", json!({"command": "gc .env"})), ("WebFetch", json!({"url": "https://x"})),
        ("WebSearch", json!({"query": "x"})),
    ] {
        assert_eq!(decide(&s, &call(tool, input, "C:\\shared\\ws"), &Panics), Decision::Ask, "{tool}");
    }
    for (tool, input) in [("mcp__app__spawn_thread", json!({"cwd": "C:\\x"})), ("TodoWrite", json!({"todos": []}))] {
        assert_eq!(decide(&s, &call(tool, input, "C:\\shared\\ws"), &Panics), Decision::None, "{tool}");
    }
    for (tool, input) in [("NewTool", json!({"path": "C:\\x"})), ("FileThing", json!({"target_file": "a"})), ("mcp__other__read", json!({"dir": "x"})),
        ("TodoWrite", json!({"todos": [], "file_path": "C:\\x"}))] {
        assert!(matches!(decide(&s, &call(tool, input, "C:\\shared\\ws"), &Panics), Decision::Block(_)), "{tool}");
    }
}

/// A pin: `mcp__app__task_split` never reaches the path rules, whatever `files[]` holds
/// (notes, folders, `..`): the app's own MCP table decides (`hook.rs` APP_MCP early return).
#[test]
fn task_split_with_noted_file_entries_gets_no_hook_decision() {
    let s = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    let input = json!({"task": "task-1", "subtasks": [{"title": "t", "files": ["src/a.rs (parse only)", "src/share/", "C:\\x (read-only)", "../y"]}]});
    assert_eq!(decide(&s, &call("mcp__app__task_split", input, "C:\\shared\\ws"), &Panics), Decision::None);
}

/// I2: the hook is a tool-name allowlist. Every name off the list is blocked, with or without
/// a path field, whatever its letter case; `ToolSearch` (schemas only) is on it.
#[test]
fn unknown_tool_denied() {
    let s = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    for tool in [
        "NewTool", "Agent", "Task", "BashOutput", "KillShell", "ExitPlanMode", "Skill", "SlashCommand", "LS", "NotebookRead", "TaskOutput",
        "Monitor", "mcp__other__x", "mcp__appx__y", "mcp_app__x", "read", "bash", "toolsearch", "", " Read",
    ] {
        let d = decide(&s, &call(tool, json!({"query": "x"}), "C:\\shared\\ws"), &Panics);
        assert!(matches!(d, Decision::Block(_)), "{tool:?}: {d:?}");
    }
    assert_eq!(decide(&s, &call("ToolSearch", json!({"query": "select:mcp__app__approve", "max_results": 5}), "C:\\shared\\ws"), &Panics), Decision::None);
    // Through the whole hook: ToolSearch exits 0 with no output, an unknown name exits 2.
    let ok = call("ToolSearch", json!({"query": "x"}), "C:\\shared\\ws").to_string();
    assert_eq!(exit_code(&s, &ok), (0, String::new(), String::new()));
    let bad = call("Agent", json!({"prompt": "x"}), "C:\\shared\\ws").to_string();
    let (code, out, err) = exit_code(&s, &bad);
    assert_eq!((code, out.as_str()), (2, ""), "{err}");
    // Ask through the whole hook: an explicit ask on stdout.
    let (code, out, _) = exit_code(&s, &call("Bash", json!({"command": "ls"}), "C:\\shared\\ws").to_string());
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "ask");
}

/// I20: CLAUDE.md and CLAUDE.local.md are never written by a shared session, at any depth, in
/// any letter case, by any write tool; reading them is fine.
#[test]
fn shared_writes_to_claude_md_denied() {
    let r = Root::new("claudemd");
    let s = r.scope();
    let cwd = r.ws().to_string_lossy().into_owned();
    for rel in ["CLAUDE.md", "claude.md", "sub/claude.local.md", "a/b/CLAUDE.LOCAL.MD", "Claude.Md", "docs/CLAUDE.md"] {
        for tool in ["Edit", "Write", "MultiEdit"] {
            let d = decide(&s, &call(tool, json!({"file_path": r.at(rel)}), &cwd), &pathrule::Os);
            assert!(matches!(d, Decision::Block(_)), "{tool} {rel}: {d:?}");
        }
        let d = decide(&s, &call("NotebookEdit", json!({"notebook_path": r.at(rel)}), &cwd), &pathrule::Os);
        assert!(matches!(d, Decision::Block(_)), "NotebookEdit {rel}: {d:?}");
        assert_eq!(decide(&s, &call("Read", json!({"file_path": r.at(rel)}), &cwd), &pathrule::Os), Decision::Allow, "read {rel}");
    }
    for rel in ["CLAUDE.md.bak", "notes/claude.mdx", "MY-CLAUDE.md"] {
        assert_eq!(decide(&s, &call("Write", json!({"file_path": r.at(rel)}), &cwd), &pathrule::Os), Decision::Allow, "{rel}");
    }
}

#[test]
fn every_error_exits_2_and_never_allows() {
    let r = Root::new("hooke");
    let s = r.scope();
    let cwd = r.ws().to_string_lossy().into_owned();
    // Reading .ENV: blocked with exit 2 (1 would be a non-blocking error to the CLI).
    let env_read = call("Read", json!({"file_path": r.at(".ENV")}), &cwd).to_string();
    let (code, out, err) = exit_code(&s, &env_read);
    assert_eq!((code, out.as_str()), (2, ""), "{err}");
    for bad in ["", "not json", "{}", r#"{"tool_name": "Read"}"#, r#"{"tool_name": "Read", "tool_input": "x"}"#, r#"{"tool_name": "Read", "tool_input": {}}"#,
        r#"{"tool_name": "Read", "tool_input": {"file_path": 7}}"#, r#"{"tool_name": "Edit", "tool_input": {"file_path": null}}"#] {
        let (code, out, _) = exit_code(&s, bad);
        assert_eq!((code, out.as_str()), (2, ""), "{bad}");
    }
    // No or unreadable scope file: 2.
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let ok_read = call("Read", json!({"file_path": r.at("src/a.rs")}), &cwd).to_string();
    assert_eq!(answer(None, None, &mut ok_read.as_bytes(), &mut o, &mut e, &pathrule::Os), 2);
    assert_eq!(answer(Some(Path::new("C:\\no\\such\\scope.json")), None, &mut ok_read.as_bytes(), &mut o, &mut e, &pathrule::Os), 2);
    assert!(o.is_empty());
    // The good one allows, explicitly.
    let (code, out, _) = exit_code(&s, &ok_read);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["hookSpecificOutput"]["permissionDecision"], "allow");
}

#[test]
fn watchdog_denies() {
    // A hang: blocked on a channel nobody sends on until the test ends.
    let (hold, rx) = std::sync::mpsc::channel::<()>();
    let t = std::time::Instant::now();
    assert_eq!(with_watchdog(Duration::from_millis(200), move || {
        let _ = rx.recv();
        0
    }), 2);
    assert!(t.elapsed() < Duration::from_secs(2));
    drop(hold);
    assert_eq!(with_watchdog(Duration::from_secs(2), || panic!("boom")), 2);
    assert_eq!(with_watchdog(Duration::from_secs(2), || 1), 2, "only 0 or 2 leave the hook");
    assert_eq!(with_watchdog(Duration::from_secs(2), || 0), 0);
    assert!(WATCHDOG < Duration::from_secs(HOOK_TIMEOUT_S), "the watchdog fires before the CLI's timeout");
}

#[test]
fn the_settings_file_has_the_floor_the_hook_and_the_deny_rules() {
    let scope = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![PathBuf::from("C:\\other ws"), PathBuf::from("C:\\Users\\u\\.ssh")] };
    let cmd = hook_command(Path::new("C:\\Program Files\\App\\orchestrator.exe"), Path::new("C:\\data\\share\\turn-1.json"), Path::new("C:\\data\\share\\turn-2.json"));
    assert_eq!(cmd, "\"C:/Program Files/App/orchestrator.exe\" --policy-hook \"C:/data/share/turn-1.json\" \"C:/data/share/turn-2.json\"");
    let v: Value = serde_json::from_str(&settings_json(json!({"A": "b"}), &scope, &cmd)).unwrap();
    assert_eq!(v["env"], json!({"A": "b"}));
    let p = &v["permissions"];
    assert_eq!(p["allow"], json!([]));
    assert_eq!(p["disableBypassPermissionsMode"], "disable");
    // The ask floor: every built-in file tool prompts unless the hook allows it.
    let ask: Vec<&str> = p["ask"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    for t in ["Read", "Edit", "Write", "MultiEdit", "NotebookEdit", "Glob", "Grep"] {
        assert!(ask.contains(&t), "no ask rule for {t}");
    }
    let h = &v["hooks"]["PreToolUse"][0];
    assert_eq!(h["matcher"], "*");
    assert_eq!(h["hooks"][0]["command"], cmd);
    assert_eq!(h["hooks"][0]["onFailure"], "block");
    assert_eq!(h["hooks"][0]["timeout"], HOOK_TIMEOUT_S);
    let deny: Vec<&str> = p["deny"].as_array().unwrap().iter().map(|x| x.as_str().unwrap()).collect();
    for t in ["Read", "Grep", "Glob"] {
        for r in ["**/.env*", "**/*.pem", "**/*.key", "**/*.p12", "**/*.pfx", "**/id_rsa*", "**/id_ed25519*", "**/*.kdbx", "**/.npmrc", "**/.netrc",
            "**/.git-credentials", "**/credentials*", "**/secrets.*", "**/*.keystore", "**/service-account*.json", "//c/other ws/**", "//c/Users/u/.ssh/**"] {
            assert!(deny.contains(&format!("{t}({r})").as_str()), "missing {t}({r})");
        }
    }
    for t in ["Edit", "Write", "MultiEdit", "NotebookEdit"] {
        for r in ["**/.*", "**/.*/**", "**/HEAD", "**/*.code-workspace", "**/*.sublime-project", "**/.env*", "**/CLAUDE.md", "**/CLAUDE.local.md"] {
            assert!(deny.contains(&format!("{t}({r})").as_str()), "missing {t}({r})");
        }
    }
}

/// I20 / M3': every file of the import closure is write-denied (not only the CLAUDE.md names):
/// one import away and two imports deep; reads still pass, and a file outside the closure is
/// writable.
#[test]
fn shared_writes_to_imported_file_denied() {
    let r = Root::new("closure");
    std::fs::create_dir_all(r.ws().join("docs").join("deep")).unwrap();
    std::fs::write(r.ws().join("CLAUDE.md"), "@docs/notes.md\n").unwrap();
    std::fs::write(r.ws().join("docs").join("notes.md"), "@deep/two.md\n").unwrap();
    std::fs::write(r.ws().join("docs").join("deep").join("two.md"), "two\n").unwrap();
    std::fs::write(r.ws().join("docs").join("free.md"), "free\n").unwrap();
    let s = r.scope();
    let closure = crate::policy::imports::scan(&s, None, &pathrule::Os).unwrap().files;
    let cwd = r.at("");
    for rel in ["docs/notes.md", "DOCS/Deep/TWO.md"] {
        for tool in ["Edit", "Write", "MultiEdit"] {
            let input = call(tool, json!({"file_path": r.at(rel)}), &cwd).to_string();
            let (code, _, err) = exit_code_with(&s, Some(&closure), &input);
            assert_eq!(code, 2, "{tool} {rel}: {err}");
            assert!(err.contains("import closure"), "{err}");
        }
        let input = call("NotebookEdit", json!({"notebook_path": r.at(rel)}), &cwd).to_string();
        assert_eq!(exit_code_with(&s, Some(&closure), &input).0, 2, "NotebookEdit {rel}");
        let read = call("Read", json!({"file_path": r.at(rel)}), &cwd).to_string();
        assert_eq!(exit_code_with(&s, Some(&closure), &read).0, 0, "read {rel}");
    }
    let free = call("Write", json!({"file_path": r.at("docs/free.md")}), &cwd).to_string();
    assert_eq!(exit_code_with(&s, Some(&closure), &free).0, 0);
}

/// rev 5: no closure file, or one that isn't a list, blocks every call (never read as empty).
#[test]
fn hook_denies_when_closure_file_missing() {
    let r = Root::new("noclosure");
    let s = r.scope();
    let cwd = r.at("");
    for input in [call("Read", json!({"file_path": r.at("src/a.rs")}), &cwd), call("TodoWrite", json!({"todos": []}), &cwd)] {
        let (code, out, err) = exit_code_with(&s, None, &input.to_string());
        assert_eq!((code, out.as_str()), (2, ""), "{err}");
        assert!(err.contains("closure"), "{err}");
    }
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let dir = std::env::temp_dir().join(format!("orch-s2box-badclosure-{}", rand::random::<u32>()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("scope.json"), serde_json::to_string(&s).unwrap()).unwrap();
    std::fs::write(dir.join("closure.json"), "{\"not\": \"a list\"}").unwrap();
    let read = call("Read", json!({"file_path": r.at("src/a.rs")}), &cwd).to_string();
    assert_eq!(answer(Some(&dir.join("scope.json")), Some(&dir.join("closure.json")), &mut read.as_bytes(), &mut o, &mut e, &pathrule::Os), 2);
    // A scope file but no closure file named at all (the hook started without it): 2.
    assert_eq!(answer(Some(&dir.join("scope.json")), None, &mut read.as_bytes(), &mut o, &mut e, &pathrule::Os), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A3 gap: a shared session can't make a link (symlink, junction, hard link) to a network or
/// device path; other link commands and network paths in other commands still go to a prompt.
#[test]
fn shared_session_cannot_link_to_network_path() {
    let s = Scope { root: PathBuf::from("C:\\shared\\ws"), read_deny: vec![] };
    let blocked = [
        ("Bash", r"cmd /c mklink /D C:\shared\ws\l \\host\share"),
        ("Bash", r"cmd /c mklink l.txt \\?\C:\x"),
        ("Bash", "ln -s //host/share/x link"),
        ("PowerShell", r"New-Item -ItemType SymbolicLink -Path l -Target \\host\share"),
        ("PowerShell", r"New-Item -ItemType Junction -Path l -Value '\\.\C:\x'"),
        ("PowerShell", r#"New-Item -Path l -ItemType HardLink -Target "\\host\s\f""#),
        ("PowerShell", r"[IO.File]::CreateSymbolicLink('l','\\host\s')"),
        ("Bash", r"fsutil hardlink create l \\host\s\f"),
    ];
    for (tool, cmd) in blocked {
        let d = decide(&s, &call(tool, json!({"command": cmd}), "C:\\shared\\ws"), &Panics);
        assert!(matches!(&d, Decision::Block(w) if w.contains("network")), "{tool}: {cmd}: {d:?}");
    }
    for (tool, cmd) in [("Bash", r"cmd /c mklink /J l C:\shared\ws\src"), ("Bash", r"dir \\host\share"), ("PowerShell", "New-Item -ItemType Directory x")] {
        assert_eq!(decide(&s, &call(tool, json!({"command": cmd}), "C:\\shared\\ws"), &Panics), Decision::Ask, "{cmd}");
    }
}

/// review-sw2-b1 LOW b: an imported in-root file that doesn't exist yet is in the closure too,
/// so a shared session can't create it with an outside import in it.
#[test]
fn shared_create_of_missing_imported_file_denied() {
    let r = Root::new("closuremissing");
    std::fs::write(r.ws().join("CLAUDE.md"), "@docs/later.md\n").unwrap();
    let s = r.scope();
    let closure = crate::policy::imports::scan(&s, None, &pathrule::Os).unwrap().files;
    let cwd = r.at("");
    for tool in ["Write", "Edit"] {
        let input = call(tool, json!({"file_path": r.at("docs/later.md")}), &cwd).to_string();
        assert_eq!(exit_code_with(&s, Some(&closure), &input).0, 2, "{tool}");
    }
    let other = call("Write", json!({"file_path": r.at("docs/other.md")}), &cwd).to_string();
    assert_eq!(exit_code_with(&s, Some(&closure), &other).0, 0);
}
