# Review log: cache

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-12-01 | release-bookkeeping 0.7.2-3 | 107b857+f5e0939+be36fc6+68713e5 | PASS | Manual line for the cache-fix2 chain: 107b857 FIX-REQUIRED, fixed by f5e0939 (re-review PASS-WITH-NITS) and be36fc6 (re-review PASS); 68713e5 is the merge of the branch reviewed PASS at 241591c. No new code in the merge.
- 2026-12-01 | release-review 0.7.2-3 | 0831748 | PASS | One-line .gitignore add of `.orchestrator/` (local pinned plugin copies). Nothing under it is tracked (`git ls-files .orchestrator` empty), no other pattern changed. Fresh reviewer, Opus 5.5.
- 2026-12-01 | release-review 0.7.2-3 prep | b6c7fc0 | FIX-REQUIRED | 2 MED, 1 LOW, details in the section below. Release commit itself needs no PASS line; this is the release-prep check.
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

## Re-review f5e0939 (diff only, parent 966d41e) — PASS-WITH-NITS

Reviewer: Opus 5.5, diff-only, worktree ../orch-rerev3 (detached at f5e0939).

- MED dead/dup `orchestrator_prompt`: deleted; all 6 test call sites use `prompt_for_turn(ws, None, false).0`. `cargo build`: no warnings. Fixed.
- MED failed-turn test: `a_failed_turn_keeps_the_notes_update_waiting` (cache_tests.rs:114) uses a `fail.flag` to make turn 2 return `is_error`, then asserts turn 3's real message still has the block and turn 4's does not. Fixed.
- LOW turn-2 message check: fake CLI now saves stdin line to `msg<N>.txt`; cache_tests.rs:90-92 asserts turn 2 has the block and turn 1 doesn't. Fixed.
- LOW prune: `forget_session` (app.rs:1586) is called from `finish_handoff` (app.rs:1084) and `reset_orchestrator` (app.rs:1595). One helper, no dup. Worker rows (app.rs:1089) don't need it: only orchestrator turns write `last_context`/`session_notes` (app.rs:1742-1744). Fixed.

Tests: `cargo test -q` 374 passed, 0 failed, 8 ignored.

Mutations (each reverted with `git checkout src/app.rs`, status clean after):
- (a) notes and context recorded on `is_error` turns (`false && r.is_error`): killed, cache_tests.rs:130 "a failed turn must not count as delivered".
- (b1) prune removed from `reset_orchestrator`: killed, cache_tests.rs:137.
- (b2) prune removed from `finish_handoff`: SURVIVED, 374/374 pass.

Findings (nits, none block merge):
- LOW untested prune: no test covers the `finish_handoff` prune (app.rs:1084), see b2. Fix: in `the_cache_prefix_stays_the_same_through_saves_stats_and_a_handoff`, after the handoff, assert `session_notes`/`last_context` no longer hold the old session id.
- LOW one replace path skips the prune: when a turn reports a new session id (rewind/fork with `resume_at`/`msg.fork`, or a resume the CLI turned into a fresh session), app.rs:1705-1706 overwrites `o.session_id` and the old entries stay. Small in-memory leak only; the old id is not resumed. Fix: there, `if let Some(old) = o.session_id.replace(sid.into()) { app.forget_session(&old) }` (watch lock order: store lock is held, `forget_session` takes the other two, which is fine since no one nests them the other way).

## 2026-12-01: cache-fix2 be36fc6 diff-only re-review (Opus 5.5): PASS

Scope: be36fc6 vs f18a3cc (src/app.rs +4, src/app/cache_tests.rs). Worktree ../orch-rerev4 (detached, removed after).
Evidence: `cargo build` clean, no warnings; `cargo test -q` 375 passed, 0 failed, 8 ignored.
Mutations (run by reviewer, cache_tests):
- (m1) `finish_handoff` prune removed (app.rs:1085): KILLED, `the_cache_prefix_..._and_a_handoff` fails at cache_tests.rs:115.
- (m2) new-session-id prune removed (app.rs:1708): KILLED, `a_turn_that_returns_a_new_session_id_prunes_the_old_one` fails at cache_tests.rs:135.
Both earlier LOW nits fixed as proposed. Lock order unchanged (store -> session_notes/last_context, same as finish_handoff/reset_orchestrator). After a handoff `session_id` is None, so the next turn's `replace` forgets nothing (no double prune of the fresh session).
Fake CLI change (fixed `sA` -> `s<N>` fresh / `--resume=` id / optional sid.txt override): does not weaken the other tests. Handoff test now pins `--resume=s1` and the new session `s4`; failed-turn test still resumes s1 and the failing turn reports s1 (same session), so it tests the same path as before.
Findings: none.


## 2026-12-01: release 0.7.2-3 prep review (Opus 5.5, fresh reviewer): FIX-REQUIRED

Scope: v0.7.2-2..b6c7fc0. Graph: 68713e5 is a true two-parent merge of cache-fix2 (no rebase, no force). Docs-only commits
(4268fb5, 80328f6, 5e35c04, 2d417cb, 94cdcc2, bbfcf45) skimmed for privacy only. Code chain 107b857/f5e0939/be36fc6 already PASS above.
Evidence: `cargo build` clean; `cargo test -q` 375 passed, 0 failed, 8 ignored. Privacy scan of the whole range diff (`+` lines,
HANDOFF pattern plus emails/user paths/tokens): no hits; the only `api-key` hits are `<per-launch>` placeholders. HANDOFF.md not in the range.
Findings:
- MED installer/Cargo.lock:`orchestrator-setup` still 0.7.2-2. Cargo.toml and installer/Cargo.toml say 0.7.2-3; the 0.7.2-2 release
  (b06255c) bumped this lock too. release.ps1 builds the installer, which rewrites the lock and leaves the tree dirty. Fix: bump it.
- MED CHANGELOG.md:7 (and dist/release-notes-0.7.2-3.md): "turns that carry a `[context]` block no longer break the prompt cache" is
  wrong; 107b857 measured that `[context]` was not the cause. The real fixes are missing: orchestrator handoff turns now use the
  same tool list, and the notes part of the prompt is frozen per session (changes arrive once as a `[notes updated]` block). Fix:
  replace the bullet with those two, e.g. "**Fixed:** a handoff turn, or saving lessons or project notes, no longer changes the
  orchestrator's prompt, so the cache is reused. Note changes reach the running conversation once, in the next message."
- LOW process: the PASS bookkeeping line on line 9 was added inside the release commit by the release author, not by a reviewer.
  It is accurate (chain checked above), but next time put it in a reviewer's log commit, as for 0.7.2-2 (40850fd).
