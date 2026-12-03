# Review log: runner

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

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
