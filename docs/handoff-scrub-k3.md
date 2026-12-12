# Handoff: scrub-sink K3 (branch scrub-k, worktree orch-scrub-k)

State: K1 f9ba89c, K2 c33cbed, K2 fixes 7269b27 (rereview PASS-WITH-NITS; the clippy
`await_holding_lock` LOW in the v1_events.rs test is accepted, leave it). Tree clean.

## K3 scope (docs/plan-scrub-sink.md)
- §2.1 rows 10, 14-17 and the `append_text` contract (~:110-125; per-writer format table ~:118-124).
- §3 K3 row (~:232): config.rs:451-457 `log_line`, tasks.rs:318-355, brain.rs:669-678,
  notify.rs:44-48, app.rs:4195-4201 (ledger). Line numbers are from the plan base; re-grep.
- Legacy /api audit (~:235-239): 2 h timebox, no per-route code changes, findings in
  docs/scrub-legacy-audit.md; bypasses get filed as follow-up tasks.
- Tests (~:293): `log_line_redacts`, `task_log_redacts_each_line`, `brain_log_redacts`,
  `ledger_redacts`, ... (read the full list there). Mutation M7 (~:309): remove redaction
  inside `append_text`, and every K3 leak test must fail.

## Things to know
- `append_text` does not exist yet. K1 deviation 1 moved it to K3 with its callers.
  `append_text_writers_golden` (src/scrub/tests.rs:299) pins today's bytes of the 6 writers.
  Keep it green and switch it to the new path.
- Use `Secrets::global_vault_only()` or the app's `hub.secrets()` set, as the plan says per
  writer. `vault::max_len` is gone. Tests that touch the global vault hold
  `vault::tests::SERIAL` and `add_secret` (the list only grows; use a unique value per test, and
  avoid the substring "secret" in values because it matches the `[secret:` tag).
- Task writers: redact each line, then `one_line`. Ledger: the caller keeps `needs_newline`.
- Brain S3 also edits app.rs (not near 4195). If main moves, merge main in (no rebase).
- Build: one cargo at a time machine-wide, CARGO_TARGET_DIR = the shared target dir from the brief,
  `cargo test -q -j4 --bin orchestrator`. PowerShell `*>` output is UTF-16, so read it with iconv.
- Baseline: full suite 1365 passed, 0 failed, 29 ignored at 7269b27. Clippy is clean in
  scrub/events/vault/v1_events.
