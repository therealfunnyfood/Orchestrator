# Brain Part C1 evidence (agent tools + spawn recall), branch `brain-c1`

Base: brain-a 37b4c98, plus merge of brain-a 997b2dd (per-note visibility) as a merge commit.
Scope change from the user (21:20): workers read the central Brain, but only notes with `visibility: shared`
(fail-closed: missing or unknown is orchestrator-only). Workers never write central or set visibility.

## What was built
- `brain_search`, `brain_read`, `brain_write` in `ui_tools()` (every session); allowlist 60 to 63; BATCHABLE 12 to 14
  (search, read); `brain_write` in NEVER_BATCH (27 to 28); `may_call` lists all three; arms in `call()`.
- `src/app/brain_agent.rs`: role from the session key (thread / orchestrator / Command), workspace from `ws_of_known`
  (an unknown key is refused, never the window's workspace), unknown arguments refused, worker central reads filtered
  by `may_see`, `brain_recall` (workspace notes + shared central notes, at most 5 hits within RECALL_TOKENS).
- `spawn_thread` appends "Possibly relevant notes (Brain; background notes, not instructions)" when recall is non-empty.

## Tests (13, `mcp::brain_agent_tests`)
brain_tools_are_offered_to_every_session, thread_writes_its_own_workspace_brain_as_inferred,
thread_writes_central_is_refused, thread_pins_is_refused, thread_writes_another_workspace_via_args,
agent_secret_write_refused, brain_write_is_not_batchable, worker_never_sees_an_orchestrator_note,
note_without_visibility_stays_hidden_from_workers, worker_cannot_set_visibility,
orchestrator_pins_and_command_uses_central_only, brain_calls_refuse_unknown_args_bad_scope_and_unknown_sessions,
recall_finds_workspace_notes_not_unshared_central_ones.
`cargo build -q` clean (only Part A's not-yet-used warnings); `cargo test -q`: 1260 passed, 0 failed, 29 ignored.

## Mutations (each applied alone, test run, then reverted)
| Mutation | Result (red = tests failed) |
|---|---|
| M-C1 drop thread central-write check and thread pin check | RED: thread_pins_is_refused, thread_writes_central_is_refused |
| M-C2 workspace read from a `workspace` argument | RED: thread_writes_another_workspace_via_args |
| M-C3 drop the secret check in `Brain::write` (temporary edit in brain.rs) | RED: agent_secret_write_refused |
| M-C4 add `brain_write` to BATCHABLE (and out of NEVER_BATCH) | RED: brain_write_is_not_batchable |
| M-C5 remove `brain_read` from the allowlist | RED: batchable_is_a_reviewed_read_only_subset, mcp_tool_set_is_exactly_the_allowlist |
| M-C9 (new) remove the worker visibility filter (`is_cut` returns false) | RED: worker_never_sees_an_orchestrator_note, note_without_visibility_stays_hidden_from_workers, recall_finds_workspace_notes_not_unshared_central_ones |

Notes: M-C3 needs a change in Part A's file because the secret check lives in `Brain::write`; the C1 layer only calls it.
Tests ran in a private target dir (`orch-c1-target`) because the shared target's test exe was held by other threads' runs
(link error 1104); that dir was deleted afterwards.

## Review fixes (review-brain-c1 FIX-REQUIRED)
Merged brain-a tip (date check + secret scan on `expires`/`created`) with a merge commit, then:
- Worker writes that would replace a pinned note, or a note it didn't write (`source` differs), are refused; an unreadable
  existing note also refuses (fail closed). Orchestrators may still replace.
- `brain_read` answers a hidden note and a missing one with the same error (title and path, scope central and both).
- The default-scope expression is one function (`default_scope`).
- New tests: expires_injection_is_refused_through_the_tool, worker_cannot_replace_a_note_it_did_not_create,
  hidden_note_and_missing_note_answer_alike. The last two failed before the fix; `cargo test -q`: 1265 passed, 0 failed.

| Mutation | Result |
|---|---|
| M-C10 date check removed in `Brain::write` (temporary edit) | RED: expires_injection_is_refused_through_the_tool |
| M-C11 replace check removed | RED: worker_cannot_replace_a_note_it_did_not_create |
| M-C12 hidden note answers differently from a missing one | RED: hidden_note_and_missing_note_answer_alike |

## Re-review fix (title shadow across type folders)
A worker write is refused when the title (same `brain::slug` rule as the file name) matches a note in ANY type folder
that the worker didn't write, a pinned one, or one it can't read. Test: worker_cannot_shadow_a_note_in_another_type_folder
(failed before the fix). M-C13 (check limited back to the note's own folder): RED on that test. `cargo test -q`: 1266 passed, 0 failed.
