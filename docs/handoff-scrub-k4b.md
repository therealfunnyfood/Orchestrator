# Handoff: scrub-sink K4b (branch scrub-k, worktree orch-scrub-k)

State: merge main d8b728e; K3 107133f, K3 review fixes 401f0c5 (review-scrub-k3 PASS-WITH-NITS, LOW 2
accepted); K4a e6c3981 (not reviewed yet). Tree clean. Full suite 1494 passed, 0 failed, 29 ignored.
`git rm` this file in the K4b commit.

## K4b scope (docs/plan-scrub-sink.md §2.3, §3 K4 row, §4 K4 tests, §5 M8/M9; K4 notes at the end)
- Move the cut scan from `src/vault.rs` `cut_scan_tests` (~:600-900; re-grep) into the scrub tests
  (e.g. `src/scrub/guard_tests.rs` or a new `src/scrub/cut_scan_tests.rs`). Keep its stale-entry check. K4a
  imports `rs_files`/`code_lines` from `crate::vault::cut_scan_tests`, so re-point that import.
  `only_app_keys_rs_can_build_a_key_writer` in that module is about vault keys: leave it in vault.rs.
- New cut-scan rules (§2.3): precision `:.*}`, `:.name$}`, precision >= 5; `skip(`/`skip_while(`/
  `take_while(`/`rev().take(` on a chars/char_indices/bytes chain not ending in count()/all(/any(
  (2 new rows expected: local_eval.rs ~:688, test_scan.rs ~:23); one-line `#[cfg(test)]` items are already
  skipped by `code_lines` (check); allowlist entries match the exact trimmed line, not a substring
  (today they're substrings: converting ~90 entries is the bulk of the work).
- `text_writers_go_through_scrub`: `append(true)`, `File::create(`, `fs::write(`, `writeln!(`, `write!(`,
  `.write_all(` on non-test lines; each hit an exact listed line + reason (~40 rows). Text logs must call
  `scrub::append_text` (the K3 writers already do; `local_supervisor.rs` server.log `File::create` is out).
- `shape_before_redact` (0 hits expected).
- Tests: a planted-violation self-test per scan, every idiom in §4 K4 (`{t:.40}`, `{t:.*}`, `chars().skip(`,
  `take_while(` without `count()`, a split chain, a one-line cfg(test), a shape-before-redact call).
- Mutations: M8 (plant `OpenOptions…append(true)` + `writeln!` in tasks.rs), M9 (each gap idiom).

## Done in K4a (mutations run, each failed its guard)
M11 (4th audit_append caller), M12 (redact removed from App::audit: `audit_append_callers` and
`audit_line_redacts` fail), M13 (pub tx), M14 (SSE site in web.rs), M14b (`Message::Text` send in web.rs),
plus a planted `mcp_secrets` name. M11 was run before the one-line-fn fix in `audit_callers`; the self-test
covers that case now.

## Open follow-ups (not K4)
- tasks.rs `update` one-lines `status` before it reaches the log (`what.push(format!("status: {}",
  one_line(&s)))`) and `normalize` flattens title/status before the task file is written: a vault value
  holding a run of whitespace isn't matched there. Fix: redact before `one_line` at those points.
- The 5 legacy /api gaps in docs/scrub-legacy-audit.md.
- Clippy `-D warnings` fails on ~90 existing lints across main's code (none in K3/K4a lines).

Build: one cargo at a time, CARGO_TARGET_DIR = shared target dir, `cargo test -q -j4 --bin orchestrator`.
