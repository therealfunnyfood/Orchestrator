//! B1: what a shared session's CLI gets (argv, env, the app-owned files), and W6's no
//! implicit bypass at the runner.

use super::*;
use crate::policy::pathrule::Scope;
use crate::policy::session::SharedSession;

fn shared(dir: &std::path::Path) -> SessionPolicy {
    SessionPolicy {
        permission_mode: "manual".into(),
        // false: the shared part alone must turn --strict-mcp-config on.
        strict_mcp: false,
        local_settings_dir: None,
        shared: Some(SharedSession {
            scope: Scope { root: dir.to_path_buf(), read_deny: vec![dir.join("cli-config")] },
            closure: vec![dir.join("CLAUDE.md")],
            context: "--- CLAUDE.md ---\nfolder-rules-text".into(),
            epoch: 1,
        }),
    }
}

/// The shared spec: a thread asking for bypass, a resume, business secrets that try to turn
/// CLAUDE.md and memory back on or move the config dir.
fn shared_spec(dir: &std::path::Path, backend: &str, model: &str) -> TurnSpec {
    let mut sp = TurnSpec { mcp_config: Some("{\"mcpServers\":{}}".into()), append_system: "app prompt".into(), policy: shared(dir), ..spec(dir, backend, model) };
    sp.env.extend([("CLAUDE_CODE_DISABLE_AUTO_MEMORY", "0"), ("claude_code_disable_claude_mds", "0"), ("CLAUDE_CONFIG_DIR", "C:\\elsewhere")].map(|(k, v)| (k.to_string(), v.to_string())));
    sp
}

fn file_after(args: &[String], f: &str) -> String {
    let i = args.iter().position(|a| a == f).unwrap_or_else(|| panic!("no {f}: {args:?}"));
    std::fs::read_to_string(&args[i + 1]).unwrap()
}

/// W7/H3: every shared session (plan, api, local) asks (manual + approve cards), loads no
/// user/project/local settings and only the app's MCP server, and its one settings file has
/// the hook (scope + closure files) with onFailure block, the deny rules and the ask floor;
/// the folder's CLAUDE.md text is in the appended prompt; the files are byte-checked.
#[test]
fn shared_session_args_are_contained() {
    let dir = fake_cli("sharedargs");
    crate::local_ai::fake_worktree(&dir);
    let s = settings(&dir, "http://127.0.0.1:8080");
    for (backend, model) in [("plan", ""), ("api", "sonnet"), ("local", "tiny-model")] {
        let mut sp = shared_spec(&dir, backend, model);
        sp.policy.permission_mode = "bypassPermissions".into();
        let mut tf = TempFile::default();
        let cmd = build_command(&s, &sp, backend, None, &mut tf).unwrap();
        let a = args_of(&cmd);
        assert_eq!(flag(&a, "--permission-mode"), Some("manual"), "{backend}");
        assert_eq!(flag(&a, "--permission-prompt-tool"), Some("mcp__app__approve"), "{backend}");
        assert!(a.contains(&"--setting-sources=".to_string()) && !a.iter().any(|x| x.starts_with("--setting-sources=u")), "{backend}: {a:?}");
        assert!(a.contains(&"--strict-mcp-config".to_string()), "{backend}");
        assert_eq!(a.iter().filter(|x| *x == "--settings").count(), 1);
        let v: Value = serde_json::from_str(&file_after(&a, "--settings")).unwrap();
        let h = &v["hooks"]["PreToolUse"][0]["hooks"][0];
        assert_eq!(h["onFailure"], "block");
        let hook = h["command"].as_str().unwrap();
        assert!(hook.contains(crate::policy::hook::HOOK_ARG), "{hook}");
        let files: Vec<&str> = hook.split('"').filter(|p| p.ends_with(".json")).collect();
        assert_eq!(files.len(), 2, "scope and closure files: {hook}");
        let scope: Scope = serde_json::from_str(&std::fs::read_to_string(files[0]).unwrap()).unwrap();
        assert_eq!(scope.root, dir);
        let closure: Vec<PathBuf> = serde_json::from_str(&std::fs::read_to_string(files[1]).unwrap()).unwrap();
        assert_eq!(closure, vec![dir.join("CLAUDE.md")]);
        assert_eq!(v["permissions"]["disableBypassPermissionsMode"], "disable");
        assert!(v["permissions"]["deny"].as_array().unwrap().iter().any(|d| d.as_str().unwrap().contains("cli-config")), "read-deny rule");
        assert!(v["env"]["ANTHROPIC_BASE_URL"].is_string(), "the pinned routing stays");
        let sys = file_after(&a, "--append-system-prompt-file");
        assert!(sys.starts_with("app prompt") && sys.contains("folder-rules-text"), "{sys}");
        assert_eq!(tf.1.len(), 3, "{backend}: the three app-owned files are checked before the start");
    }
}

/// H3/I16 with the fake CLI: it records its argv and env. Both documented switches are on
/// whatever the business secrets or D10's "keep memory" say; no CLAUDE_* secret gets through.
#[tokio::test]
async fn shared_session_disables_cli_context() {
    let dir = fake_cli_script("sharedctx", "--settings", &[
        "echo %*>\"%~dp0argv.txt\"".into(),
        "set>\"%~dp0env.txt\"".into(),
        "echo {\"type\":\"result\",\"subtype\":\"success\",\"result\":\"ok\",\"is_error\":false,\"total_cost_usd\":0,\"num_turns\":1,\"duration_ms\":1}".into(),
    ]);
    let s = Settings { keep_claude_memory: true, claude_ai_connectors: true, ..settings(&dir, "http://127.0.0.1:8080") };
    let r = turn(&s, &shared_spec(&dir, "plan", "")).await;
    assert!(r.is_ok(), "{:?}", r.err());
    let env = std::fs::read_to_string(dir.join("env.txt")).unwrap().to_uppercase();
    assert!(env.contains("ENABLE_CLAUDEAI_MCP_SERVERS=FALSE\r\n"), "shared sessions never load claude.ai connectors, even with the setting on: {env}");
    assert!(env.contains("CLAUDE_CODE_DISABLE_CLAUDE_MDS=1\r\n") && !env.contains("CLAUDE_CODE_DISABLE_CLAUDE_MDS=0"), "{env}");
    assert!(env.contains("CLAUDE_CODE_DISABLE_AUTO_MEMORY=1\r\n") && !env.contains("CLAUDE_CODE_DISABLE_AUTO_MEMORY=0"));
    assert!(!env.contains("C:\\ELSEWHERE"), "a business secret moved the config dir");
    let argv = std::fs::read_to_string(dir.join("argv.txt")).unwrap();
    assert!(argv.contains("--setting-sources=") && !argv.contains("--setting-sources=u") && argv.contains("--strict-mcp-config") && argv.contains("--permission-mode manual"), "{argv}");
    // The private turn with the same secrets: they pass as before (the golden covers argv).
    let mut private = shared_spec(&dir, "plan", "");
    private.policy = SessionPolicy::private("bypassPermissions", false, None);
    let r = turn(&s, &private).await;
    assert!(r.is_ok());
    let env = std::fs::read_to_string(dir.join("env.txt")).unwrap().to_uppercase();
    assert!(!env.contains("CLAUDE_CODE_DISABLE_CLAUDE_MDS=1"), "only shared sessions");
}

/// W6: a cloud turn with no permission mode is refused (there is no default to fall into); a
/// local turn's mode comes from its level, so it still runs.
#[test]
fn runner_refuses_empty_mode() {
    let dir = fake_cli("nomode");
    crate::local_ai::fake_worktree(&dir);
    let s = settings(&dir, "http://127.0.0.1:8080");
    for backend in ["plan", "api"] {
        let sp = TurnSpec { policy: SessionPolicy::private("", false, None), ..spec(&dir, backend, "") };
        let e = build_command(&s, &sp, backend, None, &mut TempFile::default()).err().unwrap();
        assert!(e.contains("no permission mode"), "{e}");
    }
    let sp = TurnSpec { policy: SessionPolicy::private("", true, None), ..spec(&dir, "local", "tiny-model") };
    let a = args_of(&build_command(&s, &sp, "local", None, &mut TempFile::default()).unwrap());
    assert_eq!(flag(&a, "--permission-mode"), Some("manual"));
}

/// review-sw2-b1 MED1: an L3 local turn in a shared workspace gets none of the host's
/// pre-approved Bash commands (--allowedTools): every command is asked.
#[test]
fn shared_local_l3_gets_no_preapproved_tools() {
    let dir = fake_cli("sharedl3");
    crate::local_ai::fake_worktree(&dir);
    let s = Settings { local_bash_allow: vec!["git status".into()], ..settings(&dir, "http://127.0.0.1:8080") };
    let private = TurnSpec { local_level: Ok(3), policy: SessionPolicy::private("manual", true, None), ..spec(&dir, "local", "tiny-model") };
    let a = args_of(&build_command(&s, &private, "local", None, &mut TempFile::default()).unwrap());
    assert!(flag(&a, "--allowedTools").is_some(), "a private L3 turn has the allowlist: {a:?}");
    let sp = TurnSpec { local_level: Ok(3), ..shared_spec(&dir, "local", "tiny-model") };
    let a = args_of(&build_command(&s, &sp, "local", None, &mut TempFile::default()).unwrap());
    assert!(!a.iter().any(|x| x.eq_ignore_ascii_case("--allowedTools")), "{a:?}");
}
