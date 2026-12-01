# Review log: cache

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-12-01 | review-cache-1 | 107b857 | FIX-REQUIRED | 2 MED, 2 LOW, details below. Built, full cargo test 373 passed / 0 failed / 8 ignored. Mutations run: 3. Two were killed and one survived (it is MED 2).

## review-cache-1 (107b857, Opus 5.5, fresh reviewer, diff only)

Claims checked:
- Orchestrator handoff turns pass the same `--tools` list (src/app.rs:1661). Thread handoffs (~1222) are untouched. resume_tests updated to match. OK.
- The notes part is frozen per session id (`session_notes`, keyed by the CLI session id). An orchestrator key is per workspace folder (`orch_key`), so no notes cross workspaces. A new session (resume None, i.e. a new conversation or handoff) and an app restart (empty map) both rebuild from current notes. A fork or rewind compares against `frozen`, so it gets every change since the session started. OK.
- Can a change be lost or sent twice? `notes_after` is recorded only when the turn returns `Ok` and `!is_error` (app.rs:1730-1735). An error, interrupt or usage limit records nothing, so the block is sent again next turn. A turn that failed after the CLI stored the message can make it a harmless duplicate. Two saves between turns are diffed together against `seen`. A save during a turn is diffed against `seen` from the turn's start, so it arrives next turn. Nothing is lost. OK.
- Security: threads still read project rules live from `worker_prompt` (app.rs:2517). Settings text, `BUSINESS_QUEUE_NOTE` and the business flag are in `orchestrator_head` and stay live. Only the orchestrator's own view of notes, lessons and rules can be one turn stale, and the `[notes updated]` block fixes that on the next turn. No guard reads the frozen copy. OK.
- Locks: `prompt_for_turn` and `notes_sections` take the store and session_notes locks one at a time, not nested and not across an await. No new unwraps beyond the file's existing `lock().unwrap()` pattern.
- [context] rounding: 5% steps and `rough_usd`. Test added for a few cents not re-sending the block. OK.

Findings:
- MED dead and duplicated code: `cargo build` now warns "method `orchestrator_prompt` is never used" (src/app.rs:2281). Only tests call it, and `prompt_for_turn`'s new-session branch (app.rs:2297) repeats its body. Fix: mark `orchestrator_prompt` `#[cfg(test)]`, or have tests use `prompt_for_turn(ws, None, false).0`, so there is one way to build it.
- MED untested guard: no test checks that a failed turn keeps a `[notes updated]` change pending. Mutation M3' recorded `notes_after` for every `Ok(r)` with a session id, ignoring `is_error`, and kept `last_context` gated. Result: 373/373 still pass. The plain mutation (drop `is_error` for both) is killed only by the [context] test `a_failed_turn_does_not_count_as_having_sent_the_context_block`. Fix: add a cache test where turn 2 returns `is_error:true` after a save, then assert turn 3's message (or `prompt_for_turn(..).1`) still holds the block.
- LOW the cache test checks the block by calling `prompt_for_turn` directly (cache_tests.rs:80). It never checks that turn 2's actual message held `[notes updated]`. The fake CLI could log stdin/prompt to cover that.
- LOW `session_notes` grows per session id and is never pruned (same as `last_context`). It is small and in memory, but a cleanup when a conversation is cleared would be tidy.

Mutations run (worktree, reverted with `git checkout -- src/app.rs`, status clean after each):
- M1 handoff tools narrowed back to "Read,Glob,Grep" on HANDOFF: killed (cache_tests.rs:95, args differ).
- M2 session prompt built from live `current` instead of `known.frozen`: killed (cache_tests.rs:93, system prompt changed).
- M3 notes recorded even when `is_error`: the plain form was killed only by the [context] test. The notes-only form M3' survived (MED 2 above).
