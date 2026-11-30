//! Automatic handoff for orchestrator sessions (usage fix, slice 2).
//!
//! Every turn of a long orchestrator session re-reads its whole context, so a big one
//! costs plan usage on every message. When a turn ends with the context over the
//! `auto_handoff_at` setting, the app runs the same handoff the user can trigger
//! (`App::handoff`): the agent writes a handoff and a fresh session starts from it.
//! Threads never hand off by themselves this way.

use super::{App, HANDOFF, ORCHESTRATOR};
use crate::runner::TurnResult;
use serde_json::json;
use std::sync::Arc;

/// The sender of the first turn of the fresh session a handoff starts (finish_handoff).
pub(super) const HANDOFF_RESUME: &str = "handoff-resume";

/// What the decision looks at, gathered when an orchestrator turn ends.
#[derive(Clone, Debug)]
pub(super) struct HandoffCheck<'a> {
    /// The session's key (orchestrators start with ORCHESTRATOR; anything else is a thread).
    pub key: &'a str,
    /// The role of the message the turn ran (Queued::role).
    pub role: &'a str,
    /// The turn returned a result that isn't an error.
    pub clean: bool,
    /// The turn hit a usage limit, or a continuation after one is waiting.
    pub limited: bool,
    /// The workspace's kill switch is on (business workspaces).
    pub paused: bool,
    /// A message from the user (the window, or a client app) is queued for this session.
    pub user_waiting: bool,
    /// Context at the turn's last API call.
    pub context: u64,
    /// The setting: hand off above this many tokens; 0 = off.
    pub threshold: u64,
}

/// Hand off now? Only after a clean orchestrator turn over the threshold, never from the
/// handoff turn itself or the fresh session's first turn (no loops), and not while the
/// workspace is paused, a usage limit is in play or the user is waiting for a reply.
pub(super) fn should_auto_handoff(c: &HandoffCheck) -> bool {
    c.threshold > 0
        && c.context > c.threshold
        && c.key.starts_with(ORCHESTRATOR)
        && c.role != HANDOFF
        && c.role != HANDOFF_RESUME
        && c.clean
        && !c.limited
        && !c.paused
        && !c.user_waiting
}

impl App {
    /// After an orchestrator turn: hand off to a fresh session if its context grew too big.
    pub(super) fn maybe_auto_handoff(self: &Arc<Self>, key: &str, role: &str, r: &TurnResult) {
        let ws = self.ws_of(key);
        let check = HandoffCheck {
            key,
            role,
            clean: !r.is_error,
            limited: r.limited || self.resumes.lock().unwrap().contains_key(key),
            paused: self.is_paused(&ws),
            user_waiting: self.queues.lock().unwrap().get(key).is_some_and(|q| q.iter().any(|m| m.sender == "you" || m.sender.starts_with("client:"))),
            context: r.context_tokens,
            threshold: self.settings().auto_handoff_at,
        };
        if !should_auto_handoff(&check) {
            return;
        }
        // handoff() refuses a second one while one is queued, so this can't stack up.
        if self.handoff(key).is_ok() {
            self.hub.emit(key, json!({"kind": "notice", "text": format!(
                "Context reached {} tokens; handing off to a fresh session automatically.", thousands(r.context_tokens)
            )}));
        }
    }
}

/// 72000 -> "72,000".
fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> HandoffCheck<'static> {
        HandoffCheck {
            key: "orchestrator:C:/work/demo",
            role: "you",
            clean: true,
            limited: false,
            paused: false,
            user_waiting: false,
            context: 70_000,
            threshold: 60_000,
        }
    }

    #[test]
    fn over_the_threshold_hands_off_and_under_it_does_not() {
        assert!(should_auto_handoff(&base()));
        assert!(!should_auto_handoff(&HandoffCheck { context: 59_999, ..base() }));
        assert!(!should_auto_handoff(&HandoffCheck { context: 60_000, ..base() }), "at the threshold is not over it");
        assert!(should_auto_handoff(&HandoffCheck { context: 60_001, ..base() }));
        // Whatever sent the message (threads, a schedule, the orchestrator's own wake-ups).
        for role in ["threads", "schedule", "app", "orchestrator"] {
            assert!(should_auto_handoff(&HandoffCheck { role, ..base() }), "{role}");
        }
    }

    #[test]
    fn zero_turns_it_off() {
        assert!(!should_auto_handoff(&HandoffCheck { threshold: 0, context: 5_000_000, ..base() }));
    }

    #[test]
    fn no_loop_from_the_handoff_turn_or_the_fresh_sessions_first_turn() {
        assert!(!should_auto_handoff(&HandoffCheck { role: HANDOFF, ..base() }));
        assert!(!should_auto_handoff(&HandoffCheck { role: HANDOFF_RESUME, ..base() }));
        assert_eq!(HANDOFF, "handoff");
        assert_eq!(HANDOFF_RESUME, "handoff-resume");
    }

    #[test]
    fn threads_never_hand_off_by_themselves() {
        assert!(!should_auto_handoff(&HandoffCheck { key: "fix-login", ..base() }));
        assert!(!should_auto_handoff(&HandoffCheck { key: "", ..base() }));
    }

    #[test]
    fn paused_limited_unclean_or_user_waiting_turns_do_not_hand_off() {
        assert!(!should_auto_handoff(&HandoffCheck { paused: true, ..base() }));
        assert!(!should_auto_handoff(&HandoffCheck { limited: true, ..base() }));
        assert!(!should_auto_handoff(&HandoffCheck { clean: false, ..base() }));
        assert!(!should_auto_handoff(&HandoffCheck { user_waiting: true, ..base() }));
    }

    #[test]
    fn the_notice_number_reads_plainly() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(60_000), "60,000");
        assert_eq!(thousands(1_234_567), "1,234,567");
    }

    #[test]
    fn context_is_read_from_the_main_agents_last_call() {
        use crate::runner::context_tokens;
        let a = json!({"type": "assistant", "parent_tool_use_id": null, "message": {"usage": {
            "input_tokens": 3, "cache_read_input_tokens": 50_000, "cache_creation_input_tokens": 2_000, "output_tokens": 900}}});
        assert_eq!(context_tokens(&a), Some(52_003), "output tokens aren't context yet");
        let sub = json!({"type": "assistant", "parent_tool_use_id": "toolu_1", "message": {"usage": {"input_tokens": 99_000}}});
        assert_eq!(context_tokens(&sub), None, "a subagent's context isn't the session's");
        assert_eq!(context_tokens(&json!({"type": "result", "usage": {"input_tokens": 5}})), None, "the result sums the turn");
    }
}
