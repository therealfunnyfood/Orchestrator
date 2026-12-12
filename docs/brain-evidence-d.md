# Brain part D (tidy): evidence

Tests: `cargo test -q` 1316 passed, 29 ignored (before: 1287; D adds 12 pure + 9 app + 1 mcp tests); `node ui/test/*.test.js` 3 files all passed (brain_tidy: 6 tests); `node --check ui/*.js` clean. Built on brain-int 34fbfd1.

## Wiring (UI action -> route/op -> handler -> fields)
| UI action | Route / op | Handler | Fields |
|---|---|---|---|
| Weekly / flagged trigger | 30 s loop in main.rs | `App::brain_tidy_tick` -> `brain_tidy_report` -> `post_news` (orchestrator, or Command for central) | store `brain_tidy_last`, `brain_tidy_due` |
| Orchestrator proposes | MCP `brain_tidy_propose` (orchestrators + Command only; NEVER_BATCH) | `App::brain_tidy_propose` -> `need_add(kind brain_tidy)` | `{scope, items:[{op, notes, new_body, parts, reason}]}`; stored `Need.brain_tidy` with hash, base, old |
| Card opens (diff) | IPC `brain_tidy_diff` (USER_OPS, `WindowAlways`, window seal, read only) | `App::brain_tidy_diff_json` -> `brain_tidy::diff_json` (every text through `vault::redact_clip`) | `id` -> `{items:[{hash, op, notes, reason, new_body, parts, old, keeps_pinned}]}` |
| Tick + "Apply ticked" | IPC `brain_tidy_apply` (USER_OPS, `WindowAlways`, window seal) | `App::brain_tidy_apply` -> `brain_tidy::apply_item` -> `Brain::write/set_pinned/archive` | `id`, `ticked: [item hash]` |
| "Decline all" | IPC `need` action `dismiss` | `need_user` (window only) -> `brain_tidy_reject_all` | all item hashes -> `brain_tidy_rejected` |
| Phone / HTTP | `need_user` answer/done, `need_answer`, v1 need checks, agent `dismiss_need` | all refuse brain_tidy ("decide on the desktop") | - |

## Mutations (each alone, then reverted)
- M-D1 `need_user` done applies all items -> `the_need_routes_never_apply_a_tidy` RED.
- M-D2 apply inside propose -> `nothing_changes_until_approve` (+5 more) RED.
- M-D3 skip rejected-hash filter -> `a_rejected_item_is_not_proposed_again` RED.
- M-D4 tool offered to every session -> `brain_tidy_propose_is_for_orchestrators_only_and_never_batched` RED.

## Deviations from the plan
- "Stale + unread": the Brain has no read tracking, so stale = unpinned and not updated for 180 days.
- `Brain::archive` added to brain.rs (write cannot move a note to archive/); `today`, `names_note`, `wikilinks` made `pub(crate)`; `check_args`/`text` in brain_agent.rs made `pub(super)`.
- `Need`/`View` gained a `brain_tidy` field (needs.rs); v1_app.rs and v1_intents_app.rs refuse brain_tidy for the phone.
- Split items carry `parts [{title, body}]` (included in the item hash); apply also refuses a note changed since the proposal and an archive that would leave a link broken.
- First sight of a scope starts the weekly cycle without a report (no flood on install).
- The Needs-you list/state (`View.brain_tidy`) carries only hash, op, paths and titles (`brain_tidy::view_json`); note text is served only by the window op `brain_tidy_diff`, redacted (review fix).
- Shared target dir was clobbered by other worktrees; used a private target dir (removed after).

## Review-fix mutations (each alone, reverted)
- M-D5 put the stored body back in `View` -> `lists_and_state_carry_no_note_text_only_the_window_op_serves_the_diff` RED.
- M-D6 drop both link checks in `Brain::archive` -> `archive_refuses_a_junction_at_the_source_folder_or_the_archive_folder` RED (each check alone is covered by the other).
- M-D7 drop brain_tidy from the v1 intent refusal -> `a_signing_phone_cannot_answer_dismiss_or_finish_a_tidy` RED.
- M-D8 dismiss check back to `by.name() != "user"` -> same test RED.
- Redaction of every diff text: `the_diff_redacts_a_saved_secret_in_every_text` (saved vault value).
- `retain` with a counter stays in `brain_tidy_remember`: the redaction cut-scan flags `drain(..n)` / range slices as free-text cuts.
