# Review log: runner / background-wait

## 2026-12-02: fresh review of fix-bg-wake 87dd1c0 + 4a1e1dc (on main 854fa45)

Commits covered: 87dd1c0, 4a1e1dc. Reviewer: Opus 5.5, fresh (did not write them).

**Verdict: FIX-REQUIRED** (1 HIGH, 3 LOW).

### Findings

- **HIGH src/app/xws_app.rs:308**: the new owner notice puts `crate::events::clip(message)` (up to 8000 bytes of the
  sender's text, newlines kept) into the owner orchestrator's `[thread updates]` block, which the orchestrator reads as
  app notices. That leaks another workspace's message body beyond a short line, and lets it forge app-notice lines
  (a message containing `\nthread X finished: ...`). It breaks the rule in the same function ("another agent's words
  must never look like a notice from the app"). Fix: drop the text; keep only
  `thread {session} got a message from {audit_from} ({state})`, and update the assertion in
  src/app/command_tests.rs:113 to match.
- **LOW src/app/command_app.rs:151**: `env.field(status, 20)` cuts "waiting on a background command" (31 chars) to
  "waiting on a backgro" in workspace_status. Fix: use a label of 20 chars or fewer (e.g. "waiting (background)"),
  or raise the limit to 40.
- **LOW src/runner.rs:700**: the held echo always overwrites `prior` with the echo's `total_cost_usd`. When `prior`
  was already known (from the stopped turn's last result), any spend between that result and the cut is never
  counted. Before this change, that spend was counted as the echo's own turn. Fix: only seed it when unknown
  (`if prior.is_none() { prior = Some(..) }`). This is inferred from the code; I did not check it against a real CLI.
- **LOW tests**: the `is_error != Some(true)` guard in `is_resume_echo` (src/runner.rs:860) has no test: mutation M5
  survived. It is only partly covered by the `subtype == "success"` check. The orchestrator's stop-count path
  (src/app.rs:2097, `count_orch_turn` on Stop) has no test either. Fix: add an is_error/0-turn/empty-text resumed case
  to `other_results_still_end_the_turn_at_once`, and add an orchestrator Stop case.

### Checked, no finding

- runner.rs re-indent (`git diff -w`): the old select arms map 1:1. inject/cancel-not-set now `continue` (the same as
  the old fall-through to the next loop). EOF/Err still `break` unless something is held. linger still breaks. No
  hidden change.
- Hold conditions: resumed only, not a `/` prompt, first result, no assistant message yet, `success`, not is_error,
  `num_turns == 0`, empty text. Usage-limit and auth results have is_error=true (`looks_limited` requires it) and
  text, so they end the turn at once. A Stop while something is held returns Stopped with results=0.
- Grace timer: any parsed line clears `held` and `grace`. Inject and cancel-not-set arms don't, which is correct. EOF
  or 120 s settles the held result, so the hold can't hang the turn (worst case is a 2-min delay).
- (c) Stopped turns with results>0 call `count_turn` + `record_turn_usage` (thread) and `count_orch_turn`
  (orchestrator). `record_turn_usage` notes session_total, so the next resume's prior starts after it: no double count.
  The plan/API split goes through `add_plan_part` for a Stopped auto retry, the same as the Ok path.
- No dup/dead code: `count_orch_turn`, `ThreadRow::count_turn` and `add_plan_part` replace inline copies.

### Evidence

- `cargo build -q` ok. `cargo test -q`: 610 passed, 0 failed, 11 ignored. `node --check ui/app.js` ok.
- Mutations (each restored byte-identical, `git diff --quiet` confirmed):
  - M1, drop `resume.is_some()`: caught (other_results_still_end_the_turn_at_once).
  - M2, drop `num_turns == 0`: caught (the same test).
  - M3, drop `held = None` on the next line: caught (a_resumes_empty_result_does_not_end_the_turn).
  - M4, drop the stopped `row.count_turn`: caught (a_stopped_turn_waiting_on_a_background_command_still_counts).
  - M5, drop the is_error guard: SURVIVED (see the LOW above).
  - M6, drop the stopped `record_turn_usage`: caught (a_stopped_turn_..._still_counts).
