//! Thread roles (docs/efficiency-design.md Wave 2, W2a): each role fixes a thread's default
//! model and effort, its built-in tools and its role text for the thread's whole life.
//! The texts here are short placeholders; the full texts are W2b.
//!
//! A role only ever narrows what a thread may do. A local thread's tools still come from its
//! capability level alone (`local_ai::grant`); the role's deny list is added on top, so a role
//! can never give a local thread more than its level. Roles whose name `local_ai::never_local`
//! refuses (reviewer, plan-reviewer) never run locally.

use crate::config::{MODEL_HAIKU, MODEL_OPUS, MODEL_SONNET};

/// One role: its defaults, tools and text.
#[derive(Debug, PartialEq)]
pub struct Role {
    pub name: &'static str,
    /// Default model when spawn_thread gives none.
    pub model: &'static str,
    /// Default effort when spawn_thread gives none.
    pub effort: &'static str,
    /// `--tools` (built-in tool allowlist) for cloud turns; None = all.
    pub tools: Option<&'static str>,
    /// Added to `--disallowedTools` on every turn, cloud and local.
    pub disallowed: &'static [&'static str],
    /// Appended to the thread's system prompt.
    pub text: &'static str,
    /// A slim role is read-and-report work: its turns carry the smallest prompt and tool list
    /// that does the job (docs/plan-agent-savings.md slices B, S1, D).
    pub slim: bool,
}

/// Built-in tools that change files.
const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "NotebookEdit", "MultiEdit"];

pub const ROLES: [Role; 6] = [
    Role {
        name: "builder",
        model: MODEL_SONNET,
        effort: "medium",
        tools: None,
        // A builder doesn't fan out into subagents.
        disallowed: &["Agent"],
        text: "Build exactly the task you were given, inside its scope. Keep a short log of what you did in the task's \
log (the Log: line of its task file, .orchestrator/tasks/task-N/log.md). Before coding, note there the files, edge cases \
and verify commands. Make the smallest clean change. \
For a bug, write a failing repro test first. Never cheat to green: no weakened assertion, skipped or ignored test, \
#[allow] on a lint, hardcoded expected value or loosened gate; fix the root cause. \
Report only from commands run this turn: what ran, what passed, what wasn't done. \
End with a report: status, files, what changed, log path.",
        slim: false,
    },
    Role {
        name: "reviewer",
        model: MODEL_OPUS,
        effort: "medium",
        tools: Some("Read,Glob,Grep,Bash"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[1], EDIT_TOOLS[2], EDIT_TOOLS[3], "Agent"],
        text: "Reads: the diff, the files it touches, and whatever you need to check them. \
Does: review only; run cargo or other checks with Bash, mutations in a detached throwaway worktree. \
Writes: no files (you can't edit them); with a review packet, your verdict goes through review_verdict only, once: you are single-turn. \
Check: end with a verdict of at most 12 lines: PASS, PASS-WITH-NITS or FIX-REQUIRED, then one finding per line (file:line, severity, fix), then what you didn't review. \
A weakened assertion, skipped or ignored test, #[allow] on a lint, hardcoded expected value or loosened gate is FIX-REQUIRED.",
        slim: true,
    },
    Role {
        name: "plan-reviewer",
        model: MODEL_OPUS,
        effort: "medium",
        tools: Some("Read,Glob,Grep"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[1], EDIT_TOOLS[2], EDIT_TOOLS[3], "Bash", "Agent"],
        text: "Reads: the plan or task file, and the code it names. \
Does: review the plan only, read-only. \
Writes: no files; with a review packet, your verdict goes through review_verdict only, once: you are single-turn. \
Check: end with a report of at most 15 lines: wrong assumptions and gaps, each with file:line.",
        slim: true,
    },
    Role {
        name: "researcher",
        model: MODEL_SONNET,
        effort: "medium",
        tools: Some("Read,Glob,Grep,Write,WebSearch,WebFetch"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[2], EDIT_TOOLS[3], "Agent"],
        text: "Research only new ground. Check existing notes and the code before the web; write a note covering only \
what's new.",
        slim: false,
    },
    Role {
        name: "drift-check",
        model: MODEL_HAIKU,
        effort: "medium",
        tools: Some("Read,Glob,Grep,Bash"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[1], EDIT_TOOLS[2], EDIT_TOOLS[3], "Agent"],
        text: "Reads: the built diff and the task file's done lines. \
Does: compare them, read-only. \
Writes: nothing. \
Check: end with the misses as a list, one line each; if none, say so in one line.",
        slim: true,
    },
    Role {
        name: "docs",
        model: MODEL_HAIKU,
        effort: "medium",
        tools: Some("Read,Glob,Grep,Edit,Write"),
        disallowed: &["Bash", "NotebookEdit", "Agent"],
        text: "Reads: the docs you were named and the code they describe. \
Does: update only those docs, to match the code. \
Writes: only the named docs; never code. \
Check: end with the files changed, one line each.",
        slim: true,
    },
];

/// The role named `name` (exact, lower case), or an error listing the roles.
pub fn lookup(name: &str) -> Result<&'static Role, String> {
    ROLES.iter().find(|r| r.name == name).ok_or_else(|| {
        format!("unknown role '{name}': use one of {}", ROLES.iter().map(|r| r.name).collect::<Vec<_>>().join(", "))
    })
}

/// A thread's stored role ("" = none). An unknown stored name counts as none.
pub fn of(stored: &str) -> Option<&'static Role> {
    ROLES.iter().find(|r| r.name == stored)
}

/// A turn's `--tools` (None = all) and extra `--disallowedTools` for a thread with `role`.
/// A read-only turn (a handoff summary) gets Read, Glob and Grep whatever the role.
pub fn turn_tools(role: Option<&Role>, read_only: bool) -> (Option<String>, Vec<String>) {
    let tools = if read_only { Some("Read,Glob,Grep".to_string()) } else { role.and_then(|r| r.tools).map(str::to_string) };
    (tools, role.map_or(vec![], |r| r.disallowed.iter().map(|d| d.to_string()).collect()))
}

/// A spawn's model or effort: the explicit argument, else the user's own thread setting (when
/// set and not "default"), else the role's default. None leaves it to the app's default.
/// Empty or blank strings count as not given.
pub fn pick<'a>(explicit: Option<&'a str>, user: &'a str, role_default: Option<&'a str>) -> Option<&'a str> {
    let given = |v: &str| !v.trim().is_empty();
    if let Some(e) = explicit.filter(|e| given(e)) {
        return Some(e);
    }
    // No role: None, and the app applies the user's setting or its own default as before.
    let role_default = role_default?;
    Some(if given(user) && !user.trim().eq_ignore_ascii_case("default") { user } else { role_default })
}

/// How a spawn's effort is settled (`spawn_effort`).
#[derive(Debug, PartialEq)]
pub enum Effort<'a> {
    /// The orchestrator asked for it: through the cap check (the user approves above the cap).
    Ask(&'a str),
    /// Use as is, no prompt: the user's own setting, or a role default clamped to the cap.
    Use(&'a str),
    /// Leave it to the app's default (the no-role path, unchanged).
    AppDefault,
}

/// A spawn's effort: an explicit argument goes through the cap check; else, with a role, the
/// user's own thread_effort (set, not "default") is used unprompted; else the role's default,
/// silently lowered to the cap (`max_effort`). Without a role: the app's default.
pub fn spawn_effort<'a>(explicit: Option<&'a str>, user: &'a str, role: Option<&'a Role>, cap: &'a str) -> Effort<'a> {
    if let Some(e) = explicit.filter(|e| !e.trim().is_empty()) {
        return Effort::Ask(e);
    }
    let Some(r) = role else { return Effort::AppDefault };
    if !user.trim().is_empty() && !user.trim().eq_ignore_ascii_case("default") {
        Effort::Use(user)
    } else if crate::config::effort_rank(r.effort) > crate::config::effort_rank(cap) {
        Effort::Use(cap)
    } else {
        Effort::Use(r.effort)
    }
}

impl Role {
    /// The block appended to the thread's system prompt (fixed per role, so the prompt stays
    /// byte-identical across turns).
    pub fn prompt_block(&self) -> String {
        // The plan-reviewer checks plans against the local-executor checklist (§5.3).
        let extra = if self.name == "plan-reviewer" { format!("\n{}", crate::plan_exec::CHECKLIST) } else { String::new() };
        format!("\n\n# Your role: {}\n{}{extra}", self.name, self.text)
    }

    /// Why a thread with this role may not run on a local model, if it may not (§5.1).
    pub fn never_local(&self) -> Option<String> {
        crate::local_ai::never_local(self.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_knows_every_role_and_refuses_others() {
        for r in &ROLES {
            assert_eq!(lookup(r.name).unwrap().name, r.name);
            assert!(crate::config::check_effort(r.effort).is_ok(), "{}", r.name);
        }
        let e = lookup("Reviewer").unwrap_err();
        assert!(e.contains("unknown role") && e.contains("plan-reviewer"), "{e}");
        assert!(lookup("").is_err());
        assert!(of("").is_none() && of("nope").is_none());
    }

    #[test]
    fn read_only_roles_never_list_edit_tools() {
        for name in ["reviewer", "plan-reviewer", "drift-check"] {
            let r = lookup(name).unwrap();
            for t in EDIT_TOOLS {
                assert!(r.disallowed.contains(&t), "{name} must deny {t}");
                assert!(!r.tools.unwrap().split(',').any(|x| x == t), "{name} must not be given {t}");
            }
        }
    }

    /// Slice B: exactly the read-and-report roles are slim; builders and researchers are not.
    #[test]
    fn the_slim_set_is_the_read_and_report_roles() {
        let slim: Vec<_> = ROLES.iter().filter(|r| r.slim).map(|r| r.name).collect();
        assert_eq!(slim, ["reviewer", "plan-reviewer", "drift-check", "docs"]);
    }

    /// The reviewer contract keeps the cheating sentence word for word and has the four parts.
    #[test]
    fn slim_role_texts_are_contracts_and_keep_the_cheating_rule() {
        for name in ["reviewer", "plan-reviewer", "drift-check", "docs"] {
            let t = lookup(name).unwrap().text;
            for part in ["Reads:", "Does:", "Writes:", "Check:"] {
                assert!(t.contains(part), "{name} lacks {part}");
            }
        }
        let r = lookup("reviewer").unwrap().text;
        assert!(r.contains("at most 12 lines"));
        assert!(r.contains("A weakened assertion, skipped or ignored test, #[allow] on a lint, hardcoded expected value or loosened gate is FIX-REQUIRED."));
        assert!(lookup("plan-reviewer").unwrap().text.contains("at most 15 lines"));
    }

    #[test]
    fn no_role_keeps_todays_turn_tools() {
        assert_eq!(turn_tools(None, false), (None, vec![]));
        assert_eq!(turn_tools(None, true), (Some("Read,Glob,Grep".into()), vec![]));
        let (t, d) = turn_tools(Some(lookup("docs").unwrap()), true);
        assert_eq!(t.as_deref(), Some("Read,Glob,Grep"), "a handoff only reads, whatever the role");
        assert!(d.contains(&"Bash".to_string()));
    }

    #[test]
    fn explicit_beats_user_setting_beats_role_default() {
        let r = Some("claude-opus-5-6");
        assert_eq!(pick(Some("haiku"), "sonnet", r), Some("haiku"), "explicit wins");
        assert_eq!(pick(Some(" "), "sonnet", r), Some("sonnet"), "blank explicit counts as none");
        assert_eq!(pick(None, "sonnet", r), Some("sonnet"), "the user's own setting beats the role");
        assert_eq!(pick(None, "default", r), r, "'default' is no setting");
        assert_eq!(pick(None, "", r), r);
        assert_eq!(pick(Some(""), "low", Some("medium")), Some("low"));
        assert_eq!(pick(None, "sonnet", None), None, "no role: the app's own default path, as today");
        assert_eq!(pick(Some(""), "", None), None, "an empty effort is no effort");
    }

    #[test]
    fn spawn_effort_asks_only_for_explicit_and_clamps_role_defaults() {
        let docs = lookup("docs").unwrap(); // medium
        assert_eq!(spawn_effort(Some("max"), "low", Some(docs), "high"), Effort::Ask("max"), "explicit: through the cap check");
        assert_eq!(spawn_effort(Some(" "), "", None, "high"), Effort::AppDefault, "blank explicit is none");
        assert_eq!(spawn_effort(None, "xhigh", Some(docs), "low"), Effort::Use("xhigh"), "the user's own setting, unprompted");
        assert_eq!(spawn_effort(None, "default", Some(docs), "high"), Effort::Use("medium"));
        assert_eq!(spawn_effort(None, "medium", Some(docs), "low"), Effort::Use("medium"), "the user's setting even when it equals the role's");
        assert_eq!(spawn_effort(None, "", Some(docs), "low"), Effort::Use("low"), "a role default is lowered to the cap");
        assert_eq!(spawn_effort(None, "", Some(docs), "medium"), Effort::Use("medium"));
        assert_eq!(spawn_effort(None, "low", None, "high"), Effort::AppDefault, "no role: the app's own path");
    }

    #[test]
    fn review_roles_never_run_locally() {
        assert!(lookup("reviewer").unwrap().never_local().is_some());
        assert!(lookup("plan-reviewer").unwrap().never_local().is_some());
        assert!(lookup("builder").unwrap().never_local().is_none());
    }
}
