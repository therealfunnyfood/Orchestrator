# Handoff: ws-redact (2026-11-29, builder ws-redact-1)

State: FIX-REQUIRED (review-wsredact round 2, logged at 60c1f97 on main). Round 3 is not started.
HEAD is this handoff commit on branch `ws-redact`, rebased onto main 8758005 (0.7.2
released). Code commits on the branch: db53691, 1adf368, 937fe49 (rebased from 17be7fd,
7af684b, 36ef6b8; same patches; the only conflicts were in CHANGELOG.md and
docs/dev-playbook.md, resolved by keeping both sides, and the CHANGELOG entries now sit in
a new "Unreleased" section).
Worktree: `..\orch-wsredact`, with CARGO_TARGET_DIR=`..\orch-wsredact\target`. No scratch
left. Tests green after the rebase: yes (full non-ignored suite, after
`cargo clean -p orchestrator`: 274 passed, 0 failed, 7 ignored).

## 1. What this area is
- `src/events.rs`: `TurnScrub`, one stateful scrubber per live feed (hold back
  longest secret - 1 bytes; fail closed on a gap in n, a lag, eviction past 64 turns, or a
  mid-turn join; draft reset and saved text turn the held text into context only).
  `clip()` redacts, then cuts.
- `src/web.rs`: `ws_lines` adapts hub lines for /ws; `pump` keeps a TurnScrub per connection.
- `src/web/ws_tests.rs`: end-to-end tests through the real /ws and /mcp/{key} routes, using
  a small WebSocket client. `vault::tests::{add_secret, leak}` are the shared test helpers.

## 2. What is live
Nothing. All three code commits are on the branch only (not merged, not released). The
user's installed app runs 0.7.2 without them.

## 3. How to run it safely
- `cd ..\orch-wsredact`, then `cargo test -j4 --bin orchestrator -- ws_tests scrub_tests cut_tests`,
  then the full `cargo test -j4 -- --test-threads=4`.
- Nothing opens a window. The /ws tests run on the single-threaded tokio test runtime
  (the lag test depends on that).
- Mutations: in a `git archive` export under %TEMP%\orch-scratch\<run>\, with ITS OWN
  CARGO_TARGET_DIR (a shared target made cargo run the export's binary once; see the §16
  row). Run `cargo clean -p orchestrator` before the run you report.

## 4. In progress: round 3 (all at L0, nothing written yet)
The review's text, as relayed by the orchestrator (2026-11-29):

> review-wsredact round 2 (60c1f97): FIX-REQUIRED. Round 1 is closed, but two more MED cut sites turned up. Round 3 must be FAIL-CLOSED and structural, not another hand sweep.
> 1. First, rebase ws-redact onto main (8758005, 0.7.2 is released). Only CHANGELOG.md and docs/dev-playbook.md conflict: keep both sides. Move your CHANGELOG entries into a new "Unreleased" section, not under 0.7.2.
> 2. Add ONE helper that redacts, then cuts (e.g. `redact_clip(text, n)`, char-boundary safe). Use it at EVERY free-text cut, including:
>    - MED src/app.rs:1386/1395/1434: owe-reason nudges cut at 600 (the user's message at 400) before redaction. The text goes to the orchestrator agent, and after two refusals it's saved as a notice (1456). The reviewer reproduced a 9-byte leak.
>    - MED src/app/needs_app.rs:32 first_line: Needs-you titles are cut at 140 before redaction, and the tldr goes to ntfy/telegram, an outside service.
>    - LOW xws_app.rs:105: the last prompt is cut at 100 with no redaction and handed to another agent.
>    - LOW app.rs:1246/2996/2609/2916: task labels and notes are cut without redaction into store.json and reports.
> 3. Add a source-scan test that fails on `.chars().take(`, `.truncate(`, `[..` byte slices on strings, `.get(..` and similar cut patterns anywhere in src/, outside an explicit allowlist: hashes, ids, slugs, and the helper itself, each with a one-line reason. Mutation: add an unredacted cut somewhere and check the scan fails.
> 4. LOW web.rs:170: the /ws re-scrub at turn end has no end-to-end test. Add one through the real /ws route; a secret added to the vault just before the turn ends works. Mutation-check it.
> 5. End-to-end tests for both MEDs: they must fail on the old code. Then run the full non-ignored test suite.
> Make new commits, with evidence lines in each. Report the shas.

Step 1 is done (this rebase). Line numbers in the review are from 60c1f97's view; re-grep
them on the rebased tree. Next steps, in order:
1. **The helper.** Proposed: `events::redact_clip(s: &str, max_chars: usize) -> (String, bool)`,
   or byte-based to match `clip`. Decide one unit (chars or bytes) and say which. Then make
   `clip`, `runner::stderr_tail` (a TAIL cut: either a `redact_tail` twin or a mode flag),
   `app::final_report`, `mcp::cut_result`, `claude_projects::short`/`short_block` and
   `needs_app::first_line` go through it, so there's one implementation, not seven.
2. **The MED sites:** the owe-reason nudges (app.rs, near the "owes_reply" logic and its
   notice) and `needs_app::first_line` (used by `need_heads_up` and others). Then the LOW
   sites: `xws_app.rs` list_sessions last_prompt, and the efficiency/estimate task labels
   and notes (app.rs; `resolved_note` was also flagged by the earlier audit).
3. **The source-scan test** (like the existing `include_str!` scans in mcp.rs tests): scan
   every `src/**/*.rs` outside `#[cfg(test)]` for the cut patterns. Each allowlisted line
   (file + a substring of the line) carries a one-line reason. Expect many hits: hash and
   rev prefixes (v1_routes.rs, app.rs, v1_intents_app.rs, events.rs epoch, queue.rs),
   ids and slugs (inbox.rs, the queue file slug), and `snippet` in events.rs (its input is
   already redacted on emit). Mutation: add a raw `.chars().take(10)` in a non-test fn and
   see the scan fail.
4. **/ws re-scrub e2e:** turn_start, a delta with a value not yet in the vault (held),
   `app.vault.set` of that value, turn_end. Expect the final delta to carry
   `[secret:NAME]`. Mutation: `end()` without its scrub call.
5. **E2E tests for both MEDs**, seen failing on the old code:
   - Nudges: drive the owe-reply path. Find how `owes_reply` is set and what triggers the
     nudge; the notice is emitted after two refusals.
   - Needs-you: `need_heads_up` through the MCP tool that calls it (tell_user or similar,
     over /mcp/{key}). Check the stored Need's tldr/title, and that the notify path gets
     redacted text (ntfy/telegram are external: use the test app with notify off, and
     assert on the Need and the push text only).
6. Mutations for each new guard, the full suite, commits with the §4 evidence block.

## 5. Requests in flight
- Waiting on: nothing.
- Others waiting on us: the review of round 3.
- api-072e should switch the v1 feed's DeltaScrub to `events::TurnScrub` after this lands
  (the orchestrator's call, recorded 2026-11-29). Note that `end()` now takes a scrub fn.

## 6. Evidence block at the rebased HEAD
```
tests:        cargo test (non-ignored) after cargo clean -p orchestrator, on the rebased tree: 274 passed, 0 failed, 7 ignored.
              Mutations (before the rebase, same patches): 21 of 21 (17be7fd), 3 of 3 (7af684b), 10 of 10 (36ef6b8) killed.
clippy:       not re-run after the rebase (56 repo-wide at 36ef6b8, none on touched lines).
docs:         CHANGELOG (Unreleased), dev-playbook §16 (2 rows), this handoff.
human-check:  L1 only. No live run (the app opens a visible window).
```

## 7. Not verified
- Clippy on the rebased tree: run `cargo clippy --all-targets -- -D warnings`. Main brought new
  code, so the repo-wide count may have changed.
- The custom-title redaction in `claude_projects.rs` index: no test reaches it.
- No live run of the window's streaming with the scrubber in place.

## 8. Gotchas found
- A leak test matched JSON field names (`draft_` in `draft_reset`): pick test secrets that
  share no 6-byte run with frame keys.
- When redacting comes first, text may get short enough not to be cut at all: don't assert
  that every case was cut.
- `"C:\test"` in a Rust string is a tab escape: use `r"C:\test"` (§16 backslash row).
- A shared CARGO_TARGET_DIR between an export and the worktree ran the export's binary
  (§16 row added).

## 9. Shared state left behind
The worktree `..\orch-wsredact` and its target dir. No scratch dirs, processes or ports.

## 2026-11-29: SUBMITTED 17be7fd+7af684b; review-wsredact-1 FIX-REQUIRED; 36ef6b8 fixed round 1.
## 2026-11-29: round 2 FIX-REQUIRED (60c1f97); rebased onto 8758005; handoff written for round 3.
