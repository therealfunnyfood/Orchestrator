# Handoff: slim-c, task-29 slice C (2026-12-12, worker slim-c)

Branch `slim-c`, worktree `wt-slim-c` (next to the main checkout), HEAD = merge of main 39e199b (see `git log -1`).
Commits: 83b1a01 (feature), e34308b (test tightened for mutation c), 5d44c95 + 8d8cc62 (docs), 2992a54 (merge main).
Not merged to main. Needs a fresh Opus-medium review plus a security pass (plan §2 C).

## Done
- `src/reviews.rs` (new_packet, check_log_path, is_reparse_free, parse_verdict, render, render_verdict, log_line,
  safe_write, safe_append; test hook `BEFORE_OPEN`), `src/app/reviews_app.rs` (review_open, bind, is_review_bound,
  review_role, review_verdict, review_context, closed_review_tip), `Store::reviews` + `review_seq`.
- Tools `review_open` (Orchestrator) and `review_verdict` (new `Audience::ReviewThread`), both PRIVATE, Batch::Never;
  `review_verdict` in SLIM_TOOLS; spawn_thread `review` field binds in the create_thread_as store lock (`Made.review`).
- ORCH_APPEND line, `[context]` from the store, send_to_thread tip, reviewer/plan-reviewer "Writes" text, goldens
  (additions only), scrub WRITERS/ALLOWED entries, docs/review-packet-protocol.md, playbook §3/§7, icm-evaluation §5.
- Tests: 17 in `src/reviews_tests.rs`. Full suite after the merge: 1672 unit + 34 integration pass, 0 fail.
- Mutations (all killed): (a) [context] reads verdict.md, (b) one-verdict from file existence, (c) no reparse check on
  rv-<n>, (d) no final-path check, (e) handler binding, (f) may_call audience, (g) append -> truncate, (h) closed
  packet accepted.

## Left
1. **E2E** (plan §2 C) on an own instance: the debug exe is in `D:\orch-targets\slim-c\debug\orchestrator.exe`
   (keep that dir until E2E is done, then delete it with ORCH_GUARD_ALLOW='S3' and log in .orchestrator/cleanup-log.md).
   No reusable hidden-desktop launcher exists; recipe in docs/live-harness-2026-12-10.md §Setup and memory
   live-test-fake-cli. Checks: review_open -> spawn review=rv-1 -> fake CLI calls review_verdict over its MCP config:
   store, verdict.md, log line and [context] match; a second thread is refused; hand-written verdict.md ignored;
   junction in docs/ or at rv-<n> refused. Write results to docs/live-test-slim-c.md.
2. task-10 pointer to the protocol (task files are app state: orchestrator's task_update).

## Notes for the reviewer
- The verdict is recorded in the store before the copies are written; a refused write is reported in the tool's
  reply (Ok), not as an error. The command chat is offered review_open too (Audience::Orchestrator, as planned).
- A spawn with `review` overrides any `role` given (plan packets -> plan-reviewer).
- Closed packets are capped at 100 (oldest pruned).
