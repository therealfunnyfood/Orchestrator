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

## 2026-12-02: diff-only re-review of fix commit 97f4c7a (fixes eec2fc6 findings)

Commits covered: 97f4c7a. Reviewer: Opus 5.5, fresh (did not write it).

**Verdict: PASS-WITH-NITS** (0 HIGH, 0 MED, 2 LOW).

- HIGH from eec2fc6 (xws_app.rs:308) fixed: the note no longer carries message text. Fields traced:
  `t.session` is a store row name (`valid_name`: `[A-Za-z0-9_-]`, ≤48) or "orchestrator";
  `audit_from` is "Command" (command_app.rs:188) or `{folder_name}/{session_label}`, where the
  folder name comes from a Windows path (control chars 0-31 are not allowed) and the session label
  is app-made; `state` is one of two fixed strings. None of them is sender-controlled text and none
  can hold a newline, so the cleaning is defense in depth. Its missing test is a LOW, not a gap
  that matters. OneLine (`split_whitespace`) also folds U+2028/U+0085; non-whitespace control
  chars (e.g. ESC) would pass, but no field can hold them.
- LOW label fix (command_app.rs:151): "waiting (background)" is exactly 20 chars. OK.
- LOW cost fix (runner.rs:700): matches the suggested fix.
- **LOW src/runner.rs:700**: no test pins `if prior.is_none()`. Removing the guard (M3 below) still
  passes all tests. Fix: add a resumed run_fake case with `prior_cost: Some(x)` where the echo's
  total is greater than x, and assert that the turn cost is final − x.
- **LOW src/app/xws_app.rs:310**: removing `part(..)` (M1) is not caught. The fields can't reach it
  today (see above), so this is optional: a unit test of the note format with a session holding "\n".

Tests: cargo build -q clean; cargo test -q 611 passed, 0 failed, 11 ignored.
Mutations (each restored byte-identical, `git diff --quiet` clean):
  - M1, drop `part()` on session/sender: SURVIVED (LOW above; unreachable today).
  - M2, put `crate::events::clip(message)` back into the note: caught
    (command_messages_skip_approval_and_are_logged_both_sides, command_tests.rs:113).
  - M3, drop `if prior.is_none()`: SURVIVED (LOW above).
  - M4, drop the is_error guard in `is_resume_echo` (runner.rs:862): caught
    (other_results_still_end_the_turn_at_once). The M5 gap from eec2fc6 is closed.
  The new a_stopped_orchestrator_turn_still_counts passes. I did not mutate its guard.

## Diff-only re-review 671b0be (fix-bg-wake): PASS

Commits covered: 671b0be. Reviewer: Claude Opus 5.5 (medium), diff only.

- `owner_note()` (xws_app.rs:421): same `state` strings, same `part` closure
  (redact_clip OneLine, Chars(80)), same format string as the removed inline code at the
  call site. Output byte-identical; the call passes `&t.session, audit_from, paused` as before.
- `a_resumes_empty_result_keeps_a_known_cost_start` (runner.rs:1026): prior 1.0, echo total 0,
  final 1.3, asserts 0.3. Closes the earlier LOW on runner.rs:700.
- `the_owner_note_is_one_clean_line` (xws_app.rs:430): \n, \r\n, U+2028, \t in both parts; exact
  string plus no-control-char check. Closes the earlier LOW on xws_app.rs:310. Covers only
  paused=false; that branch is a constant string, so no finding.

Tests: cargo test -q --bin orchestrator (the 3 a_resumes_empty_result* + the_owner_note*): 4 passed.
Mutations (each restored, `cmp` identical, `git status` clean):
  - M3, runner.rs:700 `if prior.is_none()` -> `if true`: caught (cost 1.3 vs 0.3).
  - M1, owner_note `part(session), part(from)` -> raw: caught.
  - M1b, vault.rs:95 OneLine -> `red.to_string()` (no cleaning): caught.

## Coverage reconciliation (2026-12-02, release 0.7.2-7)

The entries above use headings, which tools/release-check.ps1 does not parse. Mapped by ancestry (fix-bg-wake is linear from main 854fa45: 87dd1c0, 4a1e1dc, eec2fc6, 97f4c7a, 03a4ece, 671b0be, f4b9542) and by each entry's "Commits covered" line.

- 2026-12-02 | Coverage reconciliation (fix-bg-wake) | 87dd1c0 4a1e1dc | PASS | covered by review at review-log-runner.md:3 (FIX-REQUIRED, 1 HIGH 3 LOW); all closed by 97f4c7a at :56 (PASS-WITH-NITS, 2 LOW), those closed by 671b0be at :88 (PASS)
- 2026-12-02 | Coverage reconciliation (fix-bg-wake fixes) | 97f4c7a | PASS | covered by review at review-log-runner.md:56 (PASS-WITH-NITS, 2 LOW); both closed at :88 (PASS)
- 2026-12-02 | Coverage reconciliation (fix-bg-wake tests) | 671b0be | PASS | covered by review at review-log-runner.md:88 (diff-only, 3 mutations caught)
