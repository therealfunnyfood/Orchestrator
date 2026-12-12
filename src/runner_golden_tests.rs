//! B1 golden: a private (non-shared) turn's argv and env are byte-identical to what the app
//! built before `SessionPolicy` (captured on 28e745d, the base of sw2-b1).

use super::*;

/// The turn's argv and the env it sets, as one text: the test folder is `<dir>`, a turn file
/// is `<file:its content>` (content with `<dir>` too), and the turn files' own random names
/// are dropped.
fn fingerprint(cmd: &Command, dir: &std::path::Path, app_dir: &std::path::Path) -> String {
    let d = dir.to_string_lossy().into_owned();
    let a = app_dir.to_string_lossy().into_owned();
    let norm = |s: &str| {
        let s = s.replace(&a, "<app>").replace(&a.replace('\\', "/"), "<app>").replace(&a.replace('\\', "\\\\"), "<app>");
        s.replace(&d, "<dir>").replace(&d.replace('\\', "/"), "<dir>").replace(&d.replace('\\', "\\\\"), "<dir>")
    };
    let args = args_of(cmd);
    let mut out = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        out.push(norm(a));
        if ["--settings", "--mcp-config", "--append-system-prompt-file"].contains(&a.as_str()) && i + 1 < args.len() {
            let body = std::fs::read_to_string(&args[i + 1]).unwrap_or_else(|e| format!("unreadable: {e}"));
            out.push(format!("<file:{}>", norm(&body)));
            i += 1;
        }
        i += 1;
    }
    let mut env: Vec<String> = cmd
        .as_std()
        .get_envs()
        .filter_map(|(k, v)| v.map(|v| format!("{}={}", k.to_string_lossy(), norm(&v.to_string_lossy()))))
        .collect();
    env.sort();
    format!("{}\n{}", out.join(" "), env.join(" "))
}

/// The private cases: plan (default mode, resume, everything set), plan with a mode and a
/// branch point, api, local (app-owned settings and the user's), and the local AI setup thread.
fn cases(dir: &std::path::Path, app_dir: &std::path::Path) -> Vec<(&'static str, TurnSpec, &'static str, Option<&'static str>)> {
    let full = |backend: &str, model: &str| TurnSpec {
        mcp_config: Some("{\"mcpServers\":{}}".into()),
        append_system: "sys text".into(),
        tools: Some("Read,Grep".into()),
        disallowed: vec!["Extra".into()],
        effort: "high".into(),
        long_tool_calls: true,
        ..spec(dir, backend, model)
    };
    vec![
        ("plan", full("plan", "opus"), "plan", Some("sid-1")),
        ("plan-mode", TurnSpec { resume_at: Some("u-9".into()), ..with_mode(full("plan", ""), "acceptEdits") }, "plan", Some("sid-2")),
        ("api", with_mode(full("api", "sonnet"), "manual"), "api", None),
        ("local-app", with_local_dir(full("local", "tiny-model"), app_dir), "local", None),
        ("local-user", full("local", "tiny-model"), "local", Some("sid-3")),
        ("setup", with_setup(full("plan", ""), "acceptEdits"), "plan", None),
        ("bare", spec(dir, "plan", ""), "plan", None),
    ]
}

fn with_mode(s: TurnSpec, mode: &str) -> TurnSpec {
    TurnSpec { policy: SessionPolicy { permission_mode: mode.into(), ..s.policy.clone() }, ..s }
}

fn with_local_dir(s: TurnSpec, d: &std::path::Path) -> TurnSpec {
    TurnSpec { policy: SessionPolicy { local_settings_dir: Some(d.to_path_buf()), ..s.policy.clone() }, ..s }
}

fn with_setup(s: TurnSpec, mode: &str) -> TurnSpec {
    let disallowed = crate::local_setup::SETUP_DENY.iter().map(|d| d.to_string()).collect();
    let s = with_mode(s, mode);
    TurnSpec { policy: SessionPolicy { strict_mcp: true, ..s.policy.clone() }, disallowed, ..s }
}

/// Prints the fingerprints (run with --nocapture to refresh GOLDEN on purpose).
fn all(dir: &std::path::Path) -> Vec<(String, String)> {
    let _cfg = scratch_claude_dir("golden");
    crate::local_ai::fake_worktree(dir);
    let app_dir = std::env::temp_dir().join(format!("orch-golden-app-{}", std::process::id()));
    let s = settings(dir, "http://127.0.0.1:8080");
    cases(dir, &app_dir)
        .into_iter()
        .map(|(tag, sp, backend, resume)| {
            let mut tf = TempFile::default();
            let cmd = build_command(&s, &sp, backend, resume, &mut tf).unwrap();
            (tag.to_string(), fingerprint(&cmd, dir, &app_dir))
        })
        .collect()
}

#[test]
fn private_args_unchanged() {
    let dir = fake_cli("golden");
    let got = all(&dir);
    for (tag, fp) in &got {
        println!("=== {tag}\n{fp}");
    }
    let golden: Vec<(String, String)> = serde_json::from_str(GOLDEN).unwrap();
    assert_eq!(got.len(), golden.len());
    for ((t, fp), (gt, gfp)) in got.iter().zip(golden.iter()) {
        assert_eq!(t, gt);
        assert_eq!(fp, gfp, "{t}: a private turn's argv/env changed");
    }
}

/// Captured on 28e745d (before SessionPolicy); never regenerated to make a change pass.
const GOLDEN: &str = include_str!("runner_golden.json");
