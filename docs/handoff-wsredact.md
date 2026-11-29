# Handoff: ws-redact (2026-11-29, builder ws-redact-2)

State: IN REVIEW (round 3, diff-only re-review of 46c94e9 against review-wsredact round 2,
logged at 60c1f97 on main). No commits on this branch until the verdict.
HEAD is this handoff commit on branch `ws-redact` (base main 8758005, 0.7.2 released).
Code commits on the branch: db53691, 1adf368, 937fe49 (rounds 1-2), 46c94e9 (round 3).
Worktree: `..\orch-wsredact`, with CARGO_TARGET_DIR=`..\orch-wsredact\target`.
Tests green after the last edit: yes (282 passed, 0 failed, 7 ignored, after
`cargo clean -p orchestrator`).

## 1. What this area is
- `src/vault.rs`: `redact`, and `redact_clip(s, Shape, Cut)`, the one place free text is
  cut (redact, then shape, then cut; char-boundary safe), plus `redact_line` (max n chars
  with an ellipsis). `cut_scan_tests` holds the source scan and its `ALLOWED` list.
- `src/events.rs`: `TurnScrub`, one stateful scrubber per live feed; `clip()` (now a
  wrapper of `redact_clip`).
- `src/web.rs`: `ws_lines` adapts hub lines for /ws; `pump` keeps a TurnScrub per connection.
- `src/web/ws_tests.rs`: end-to-end tests through the real /ws and /mcp/{key} routes.
  `serve_paused` gives a paused business workspace (no turn but the user's starts, so no
  CLI runs) with ntfy pushes on; the test build records pushes (`notify::recorded`).

## 2. What is live
Nothing. All four code commits are on the branch only (not merged, not released). The
user's installed app runs 0.7.2 without them.

## 3. How to run it safely
- `cd ..\orch-wsredact`, then
  `cargo test -j4 --bin orchestrator -- ws_tests cut_scan_tests owe_tests scrub_tests cut_tests`,
  then the full `ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4`.
- Nothing opens a window. The /ws tests run on the single-threaded tokio test runtime:
  the feed's pump runs only when the test awaits (see §8).
- Mutations: in a `git archive` export under %TEMP%\orch-scratch\<run>\ with its OWN
  CARGO_TARGET_DIR. The round-3 script applied 15 mutations one at a time (string
  replace, run the named test, restore); it was deleted with the scratch dir.

## 4. Round 3: what was done (all L1)
| Review item | Fix | Test (seen failing on the old code) |
|---|---|---|
| 2. one helper | `vault::redact_clip`; clip, cut_result, stderr_tail, final_report, short, short_block, past-session cuts, summary_line, first_line use it | `redact_clip_cuts_after_redacting_at_every_point` |
| MED owe-reason nudges | `app::clip_chars` at drain_inbox (600, both reasons) and owe_reply (400) | `ws_tests::a_secret_across_the_cut_of_a_nudge_reason_is_redacted` (over /mcp), `app::owe_tests` (owe_reply needs a running turn to be reached from /mcp, so it starts at owe_reply) |
| MED needs_app first_line | `redact_line(FirstLine)`; `need_add` redacts title/tldr/details/why/recommend too (details were saved in clear) | `ws_tests::a_secret_across_the_cut_of_a_needs_you_title_is_redacted` (push, list_needs_you, store.json, feed) |
| LOW xws last_prompt, task labels/notes | redact_clip / clip_chars; also kind_name, run output (12000), push text (300), phone/client names | source scan |
| 3. source scan | `cut_scan_tests::every_cut_in_src_is_redact_clip_or_allowlisted`; allowlist entries carry a reason; stale entries fail | M7, M8, M13-M15 |
| 4. /ws re-scrub at turn end | (code unchanged) | `ws_tests::a_secret_added_to_the_vault_mid_turn_is_redacted_in_the_held_tail` |
| siblings | search_lines redacts before snippet cuts; queue::slug redacts; slug_from picks the line after redacting | `snippets_and_slugs_are_cut_after_redacting` |

Mutations: 15 of 15 killed (M1-M15, listed in the 46c94e9 message). M2-M15 ran on the tree
before the last edit of the M1 test; that edit touched only the re-scrub test.

## 5. Requests in flight
- Waiting on: the diff-only re-review of 46c94e9.
- api-072e should switch the v1 feed's DeltaScrub to `events::TurnScrub` after this lands
  (the orchestrator's call, recorded 2026-11-29). Note that `end()` takes a scrub fn.

## 6. Evidence block at 46c94e9
```
tests:        ORCH_UI_TESTS=hidden cargo test -j4 -- --test-threads=4 after cargo clean -p orchestrator: 282 passed, 0 failed, 7 ignored.
              Mutations: 15 of 15 killed (export with its own target dir).
clippy:       cargo clippy --all-targets -- -D warnings: 56 repo-wide, none on changed lines. cargo fmt not run (no config; repo not fmt-clean).
docs:         CHANGELOG (Unreleased), dev-playbook §16 (2 rows), this handoff.
human-check:  L1 only. No live run (the app opens a visible window).
```

## 7. Not verified
- No live run of the window's streaming, the Needs-you list or a real ntfy push.
- `inbox::slug_from` with a secret split across lines: no test (single-line case only).
- The allowlisted parsing slices in claude_projects.rs extract whole delimited fields;
  a secret that itself contains the delimiter isn't tested.
- The custom-title redaction in `claude_projects.rs` index: no test reaches it.

## 8. Gotchas found
- /ws tests: the pump only reads the broadcast when the test awaits. A test that changes
  the vault between two hub calls must first wait for the pump (send a toast, `until_toast`),
  or the pump sees the line after the change (M1 survived the first version this way).
  The frames before that toast are part of the turn: number-check them together.
- Worktree files are CRLF (`core.autocrlf=true`) though Git Bash grep showed no CRs:
  scripted replaces must match `\r\n` (playbook §16 row).
- A secret's partial prefix under 6 bytes isn't caught by `leak()`: pick cut points
  that leave 6 or more bytes (k >= 7 where the cut adds an ellipsis).
- A leak test matched JSON field names (`draft_` in `draft_reset`): pick test secrets that
  share no 6-byte run with frame keys.

## 9. Shared state left behind
The worktree `..\orch-wsredact` and its target dir. Scratch dir deleted. No processes or ports.

## 2026-11-29: SUBMITTED 17be7fd+7af684b; review-wsredact-1 FIX-REQUIRED; 36ef6b8 fixed round 1.
## 2026-11-29: round 2 FIX-REQUIRED (60c1f97); rebased onto 8758005; handoff written for round 3.
## 2026-11-29: round 3 committed as 46c94e9; SUBMITTED for diff-only re-review.
