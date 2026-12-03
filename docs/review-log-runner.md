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
## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-12-02 | perf-start-r1 | aecaccc | PASS-WITH-NITS | 0 HIGH, 0 MED, 4 LOW (details below)

### perf-start-r1: aecaccc (perf-jcode-ideas.md §3 #2 startup timing, #4 startup --help precheck): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW

Checked: fail-closed (precheck only ever adds "yes" under the stamp read before `--help`; a timeout or empty output
records nothing; a no is never cached); no UI/first-turn blocking (spawn_blocking, turn never waits on it; at worst a
turn and the precheck run `--help` in parallel, as before); CREATE_NO_WINDOW on run_help (the only new child path);
minute poll is one stat + one map lookup, no spawn unless path/size/mtime changed; races (file changed during the check
caches under the old stamp, so the next lookup misses: safe); same `claude_exe()` key for precheck and turns; old
EffRecords load via `#[serde(default)]`; no dup/dead code (the old inline cache was refactored into the shared helpers);
nothing PC-specific.

Tests: `cargo test -q` 611 passed, 0 failed, 11 ignored (own worktree target; the shared target2 was being rebuilt by
another worktree whose binary has the same file name, so runs there executed foreign `batch_tests`; not this commit).

Mutations: M1 precheck caches yes regardless of `--help` output (runner.rs `if help.contains(flag)` -> `if true`):
caught by both precheck tests. M2 mtime dropped from the stamp (cli_stamp returns size + UNIX_EPOCH): SURVIVED, see L2.
Both restored; `git diff` clean.

- LOW src/runner.rs:205: the stamp is marked checked before `--help` runs, so a failed or timed-out startup precheck
  (cold disk, AV scan) is not retried until the file changes. Still fail-closed; only the speed-up is lost. Consider
  inserting only after a non-empty `--help`.
- LOW src/runner.rs:165 (tests ~1250-1275): no test pins the mtime half of the stamp; every rewrite in the tests also
  changes the size. A same-size update (e.g. a .cmd/npm shim rewrite) is exactly the case mtime guards. Add a same-size
  rewrite + `File::set_modified` case. (Gap predates this commit for supports_flag; now covers two caches.)
- LOW src/runner.rs:865: on the plan->api retry the first process's timing replaces the retry's. If the rate-limited
  process sent no stream_event, first_event_ms is None although the user got an answer. Reasonable rule, but untested:
  the auto-retry test (runner.rs:1536) asserts nothing about timing.
- LOW spec §3 #2: `timing_report` in src/mcp.rs does not show the new fields yet (disclosed in the commit message as a
  follow-up); the data is recorded but not surfaced.
- 2026-12-02 | perf-start-r2 | 4812552 | PASS-WITH-NITS | diff-only re-review of aecaccc..4812552; L1-L3 closed, 1 new LOW (details below)

### perf-start-r2: 4812552 (diff `aecaccc..4812552`, fixes for r1's L1-L3): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

L1 closed: the stamp is marked checked only after a non-empty `--help`; still yes-only, so fail-closed. No loop: the
minute task awaits each pass, a pass runs at most one `--help` (15 s timeout), so a broken CLI costs one hidden
`--help` per minute. L2 closed: the same-size + `set_modified` test pins mtime. L3 closed: `.or()` keeps the first
timing that exists, and the auto-retry test now asserts both are set.

Tests: `cargo test -q` 612 passed, 0 failed, 11 ignored (worktree target). Mutation: `if !help.is_empty()` -> `if true`
(a failed check counts as done) fails a_failed_precheck_keeps_todays_fail_closed_check; restored, `git diff` clean.

- LOW src/runner.rs:870-871 (+ doc at runner.rs:106): after the `.or()` fallback, init_ms can come from the plan
  process and first_event_ms from the api retry. Each is measured from its own process's spawn, so the pair can be
  out of order. The TurnResult doc still says "the turn's first CLI process". Fix: update the doc to say so, or take
  both values from the same process.
- 2026-12-02 | perf-start-r3 | 32c3def | PASS-WITH-NITS | diff-only re-review of 4812552..32c3def; r2's LOW closed, 1 new LOW (details below)

### perf-start-r3: 32c3def (diff `4812552..32c3def`, fix for r2's LOW at runner.rs:870): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

r2's LOW closed: runner.rs:872-874 keeps both values from one run, the plan run's pair if it reached its first
stream_event, else the api retry's pair. This matches the agreed rule, and the doc at runner.rs:106-109 says the same.
The auto-retry test (the_api_retry_keeps_strict_mcp_tools_and_denies) delays the plan run's init by about 2 s and
asserts `init <= first && init < 1500`, so it checks both same-run and ordering. That is stricter than 4812552's
is_some check, so nothing was weakened, skipped or #[allow]ed.

Tests: `cargo test -q` 612 passed, 0 failed, 11 ignored (worktree target). Mutation: restored 4812552's mixing `.or()`
code; the test failed with "pair mixed across runs: init 2144 ms, first event 51 ms". Restored; `git diff` clean; the
test passes again.

- LOW src/runner.rs:872 (test ~1550): only the "else the retry's pair" branch is tested. A mutation that always takes
  the retry's pair (dropping the plan run's own stream_event case) would survive. Add a case where the plan run emits
  a stream_event before its 429 and assert its pair is kept.
- 2026-12-02 | perf-start-r4 | 33048a3 | PASS-WITH-NITS | diff-only re-review of 2b5575b..33048a3 (test only); r3's LOW closed, 1 new LOW (details below)

### perf-start-r4: 33048a3 (diff `2b5575b..33048a3`, test for r3's LOW at runner.rs:872): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

r3's LOW closed: the_api_retry_keeps_the_plan_runs_timing_when_it_streamed has a plan run that streams after about 2 s
and then hits a 429. It asserts `init >= 1500 && init <= first`, so the plan run's pair is kept.

Tests: `cargo test -q` 612 passed, 1 failed (a_file_planted_beside_the_runtime_stops_the_server, a known flaky test
that passes alone), 11 ignored (worktree target). Mutation: plan-pair branch `if result.first_event_ms.is_some()` ->
`if false` (always the retry's pair); the new test failed with "init 38 ms, first event 38 ms". Restored; `git diff`
clean.

- LOW src/runner.rs:1547: the new test was inserted inside an existing doc comment. The orphaned line "A plan turn cut
  off by a usage limit finishes on the API: the retry keeps the turn's" now heads the new test's doc. The old test
  (the_api_retry_keeps_strict_mcp_tools_and_denies) lost the first line of its own doc. Fix: move that line back
  above the strict-mcp test's doc.
- 2026-12-02 | perf-start-r5 | 200b2c0 | PASS | diff-only re-review of 1b399c1..200b2c0 (comment move only); r4's LOW closed, no findings

### perf-start-r5: 200b2c0 (diff `1b399c1..200b2c0`, fix for r4's LOW at runner.rs:1547): PASS, 0 HIGH, 0 MED, 0 LOW

The orphaned doc line is back above the strict-mcp retry test's doc, and both tests' doc comments read whole again.
The commit changes only comment lines (1 insertion, 1 deletion), so I read the diff and didn't build or run tests.
