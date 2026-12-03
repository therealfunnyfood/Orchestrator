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
