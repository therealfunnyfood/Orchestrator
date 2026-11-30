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

/// An orchestrator's automatic handoff that hasn't finished. Cleared when a handoff
/// finishes (finish_handoff), so the fresh session may hand off by itself again.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum AutoHandoff {
    /// Queued (or its turn is running, or waiting out a usage limit).
    Pending,
    /// Its turn ended without a handoff: no more automatic ones in this session.
    Failed,
}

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
    /// An automatic handoff is pending or has failed in this session.
    pub held: bool,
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
        && !c.held
}

/// After a handoff turn: an automatic handoff that is still pending didn't finish
/// (finish_handoff clears it). Unless a usage-limit continuation will finish it, it failed.
/// Returns true when it just failed (the caller tells the user once).
fn handoff_turn_ended(state: Option<AutoHandoff>, continues: bool) -> (Option<AutoHandoff>, bool) {
    match state {
        Some(AutoHandoff::Pending) if !continues => (Some(AutoHandoff::Failed), true),
        s => (s, false),
    }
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
            held: self.auto_handoffs.lock().unwrap().contains_key(key),
            context: r.context_tokens,
            threshold: self.settings().auto_handoff_at,
        };
        if !should_auto_handoff(&check) {
            return;
        }
        // handoff() refuses a second one while one is queued, so this can't stack up.
        if self.handoff(key).is_ok() {
            self.auto_handoffs.lock().unwrap().insert(key.to_string(), AutoHandoff::Pending);
            self.hub.emit(key, json!({"kind": "notice", "text": format!(
                "Context reached {} tokens; handing off to a fresh session automatically.", thousands(r.context_tokens)
            )}));
        }
    }

    /// A usage-limit continuation was dropped (stop, kill switch, another turn ran first): an
    /// automatic handoff waiting on it will never finish, so it must not hold the setting off.
    /// A failed one stays (that back-off is deliberate).
    pub(super) fn drop_pending_auto_handoff(&self, key: &str) {
        let mut m = self.auto_handoffs.lock().unwrap();
        if m.get(key) == Some(&AutoHandoff::Pending) {
            m.remove(key);
        }
    }

    /// A handoff turn on `key` ended (any outcome): back off if it was automatic and failed.
    pub(super) fn auto_handoff_turn_ended(self: &Arc<Self>, key: &str) {
        let continues = self.resumes.lock().unwrap().contains_key(key);
        let failed = {
            let mut m = self.auto_handoffs.lock().unwrap();
            let (next, failed) = handoff_turn_ended(m.get(key).copied(), continues);
            match next {
                Some(s) => m.insert(key.to_string(), s),
                None => m.remove(key),
            };
            failed
        };
        if failed {
            self.hub.emit(key, json!({"kind": "notice", "is_error": true, "text":
                "Auto-handoff failed, so this session won't try again by itself. You can still hand off manually."}));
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
            held: false,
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
    fn a_pending_or_failed_auto_handoff_holds_off_the_next_one() {
        assert!(!should_auto_handoff(&HandoffCheck { held: true, ..base() }));
    }

    #[test]
    fn a_failed_auto_handoff_backs_off_for_the_session() {
        use AutoHandoff::*;
        // Still pending after its turn (finish_handoff didn't clear it): failed, said once.
        assert_eq!(handoff_turn_ended(Some(Pending), false), (Some(Failed), true));
        // Cut off by a usage limit: the continuation may still finish it.
        assert_eq!(handoff_turn_ended(Some(Pending), true), (Some(Pending), false));
        // Already failed: stays failed, not said again.
        assert_eq!(handoff_turn_ended(Some(Failed), false), (Some(Failed), false));
        // A manual handoff, or an automatic one that finished: nothing to do.
        assert_eq!(handoff_turn_ended(None, false), (None, false));
    }

    #[test]
    fn one_validator_for_the_threshold() {
        use crate::config::auto_handoff_at as v;
        assert_eq!(v(0.0), Ok(0), "0 = off");
        assert_eq!(v(1.0), Ok(20_000));
        assert_eq!(v(19_999.0), Ok(20_000));
        assert_eq!(v(60_000.0), Ok(60_000));
        assert_eq!(v(10_000_000.0), Ok(10_000_000));
        assert_eq!(v(99_000_000.0), Ok(10_000_000));
        for bad in [-1.0, 0.5, f64::NAN, f64::INFINITY] {
            assert!(v(bad).is_err(), "{bad}");
        }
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
