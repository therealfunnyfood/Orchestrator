//! Thread roles (docs/efficiency-design.md Wave 2, W2a): each role fixes a thread's default
//! model and effort, its built-in tools and its role text for the thread's whole life.
//! The texts here are short placeholders; the full texts are W2b.
//!
//! A role only ever narrows what a thread may do. A local thread's tools still come from its
//! capability level alone (`local_ai::grant`); the role's deny list is added on top, so a role
//! can never give a local thread more than its level. Roles whose name `local_ai::never_local`
//! refuses (reviewer, plan-reviewer) never run locally.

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
}

/// Built-in tools that change files.
const EDIT_TOOLS: [&str; 4] = ["Edit", "Write", "NotebookEdit", "MultiEdit"];

pub const ROLES: [Role; 6] = [
    Role {
        name: "builder",
        model: "claude-sonnet-5-5",
        effort: "medium",
        tools: None,
        // A builder doesn't fan out into subagents.
        disallowed: &["Agent"],
        text: "Build exactly the task you were given, inside its scope. Keep a short log of what you did. \
End with a 4-line report: status, files, one line on what changed, log path.",
    },
    Role {
        name: "reviewer",
        model: "claude-opus-5-5",
        effort: "medium",
        tools: Some("Read,Glob,Grep,Bash"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[1], EDIT_TOOLS[2], EDIT_TOOLS[3], "Agent"],
        text: "Review only: you can't edit files. Report at most 15 lines, each finding with file:line and a severity.",
    },
    Role {
        name: "plan-reviewer",
        model: "claude-opus-5-5",
        effort: "medium",
        tools: Some("Read,Glob,Grep"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[1], EDIT_TOOLS[2], EDIT_TOOLS[3], "Bash", "Agent"],
        text: "Review the plan or task file only, read-only. Report at most 15 lines: wrong assumptions and gaps, with file:line.",
    },
    Role {
        name: "researcher",
        model: "claude-sonnet-5-5",
        effort: "medium",
        tools: Some("Read,Glob,Grep,Write,WebSearch,WebFetch"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[2], EDIT_TOOLS[3], "Agent"],
        text: "Research only new ground. Look in existing notes first, then sources, then this code, then the web \
(at most 3 pages). Write a note of at most 150 lines.",
    },
    Role {
        name: "drift-check",
        model: "claude-haiku-5-5",
        effort: "medium",
        tools: Some("Read,Glob,Grep,Bash"),
        disallowed: &[EDIT_TOOLS[0], EDIT_TOOLS[1], EDIT_TOOLS[2], EDIT_TOOLS[3], "Agent"],
        text: "Compare the built diff with the task file's done lines, read-only. Report the misses as a list.",
    },
    Role {
        name: "docs",
        model: "claude-haiku-5-5",
        effort: "medium",
        tools: Some("Read,Glob,Grep,Edit,Write"),
        disallowed: &["Bash", "NotebookEdit", "Agent"],
        text: "Update only the docs you were named, to match the code. Don't change code.",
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

impl Role {
    /// The block appended to the thread's system prompt (fixed per role, so the prompt stays
    /// byte-identical across turns).
    pub fn prompt_block(&self) -> String {
        format!("\n\n# Your role: {}\n{}", self.name, self.text)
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
        let r = Some("claude-opus-5-5");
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
    fn review_roles_never_run_locally() {
        assert!(lookup("reviewer").unwrap().never_local().is_some());
        assert!(lookup("plan-reviewer").unwrap().never_local().is_some());
        assert!(lookup("builder").unwrap().never_local().is_none());
    }
}
