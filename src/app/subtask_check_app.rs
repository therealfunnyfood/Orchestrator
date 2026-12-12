//! A builder's CHECK line: the first line of a builder's report says `CHECK: pass` or
//! `CHECK: fail: <why>`. After a clean turn the app reads it, adds it to the turn-end notice
//! for the orchestrator and logs it in the task log as the builder's own claim. It gates
//! nothing; the reviewer still decides.

use super::*;
use crate::runner::{TurnError, TurnResult};

/// The report text of a turn that ended cleanly: `Ok` and not an error result. A stopped
/// turn's partial text (`TurnError::Stopped` carries it), a failed turn and an errored result
/// never count, and neither does `last_result` (stale after a stop).
pub(super) fn check_text(result: &Result<TurnResult, TurnError>) -> Option<&str> {
    match result {
        Ok(r) if !r.is_error => Some(&r.text),
        _ => None,
    }
}

impl App {
    /// The check note for a builder's finished turn, and a line in the task log; None unless
    /// `row` is a builder with a subtask.
    pub(super) fn subtask_check_note(&self, row: &ThreadRow, text: &str) -> Option<String> {
        if row.role != "builder" || row.subtask.is_empty() {
            return None;
        }
        let (task, _) = crate::tasks::parse_sub_name(&row.subtask).ok()?;
        let check = crate::tasks::parse_check(text);
        let line = crate::tasks::check_log_line(&row.subtask, &check, &row.name);
        let _ = crate::tasks::append_task_log(Path::new(&row.workspace), task, &[line]);
        Some(crate::tasks::check_notice(&check))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(text: &str, is_error: bool) -> Result<TurnResult, TurnError> {
        // `TurnResult` is `#[derive(Default)]` (runner.rs:83).
        Ok(TurnResult { text: text.into(), is_error, ..Default::default() })
    }

    #[test]
    fn only_a_clean_turns_text_counts() {
        assert_eq!(check_text(&ok("CHECK: pass", false)), Some("CHECK: pass"));
        assert_eq!(check_text(&ok("CHECK: pass", true)), None);
        let stopped = Err(TurnError::Stopped(Box::new(TurnResult { text: "CHECK: pass".into(), ..Default::default() })));
        assert_eq!(check_text(&stopped), None);
        assert_eq!(check_text(&Err(TurnError::Failed("boom".into()))), None);
    }
}
