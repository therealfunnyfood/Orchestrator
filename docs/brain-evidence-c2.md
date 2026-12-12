# Brain part C2 evidence (branch brain-c2)

Base 37b4c98 + merge of brain-a 997b2dd (visibility). Mechanism: `brain_build` feeds `notes_sections` / `project_rules`, so
the 0.8.3 `prompt_for_turn` diff turns a pinned-note change into `[notes updated]` (threads: `[rules updated]`); the system
prompt is never rewritten.

Design notes
- Each old field has one pinned mirror note; `source` = `import:<hash>` / `wrapper:<hash>` (hash of the field text). A field
  changed without the wrappers (hash differs) is re-mirrored before injection; a note that can't be written falls back to the field.
- Old fields are exempt from the token budget (they keep their LIMIT_* caps); the budget covers other pinned notes. Over budget:
  flag, `brain_tidy_due` insert (`ws:<path>` / `central`), never a silent cut.
- Workers: system prompt unchanged (rules only). `brain_worker_central()` returns pinned central notes marked `shared` only
  (fail-closed); not wired into `worker_prompt` (user decision). Personal lessons migrate as `orchestrator`, dev/business as `shared`.
- No `.orchestrator` folder is made for a workspace with no Brain and no old notes (`mcp::cut_tests::task_tools_are_orchestrator_only` caught this).

Results (this turn)
- `cargo build -q` ok; `cargo test -q`: 1256 passed, 0 failed (includes `system_prompts_stay_byte_identical_as_live_stats_change`,
  cache_tests, lesson_scope_tests, command_tests, unmodified).
- New tests (9, `app::brain_core_tests`): migration_is_lossless_one_pinned_note_per_field, migration_is_idempotent,
  wrappers_write_both_the_field_and_the_note, worker_prompt_has_today_s_rules_text_and_nothing_central,
  orchestrator_sections_keep_today_s_headings_and_command_gets_central_only, a_pinned_note_change_arrives_as_a_notes_updated_block,
  secret_pasted_into_a_note_file_is_not_in_the_prompt, over_budget_flags_and_starts_a_tidy_never_a_silent_cut,
  personal_lessons_are_orchestrator_only_and_workers_get_shared_only.

Mutations (each applied alone, targeted test run, then reverted; tree clean after)
| Mutation | Result | Failing test |
|---|---|---|
| M-C6 skip `brain_migrated` check | RED | migration_is_idempotent |
| M-C7 drop redaction on injection (`extras`) | RED | secret_pasted_into_a_note_file_is_not_in_the_prompt |
| M-C8 skip store half of dual-write (`save_notes` rules) | RED | wrappers_write_both_the_field_and_the_note |
| M-C9 drop `shared` filter in `brain_worker_central` | RED | personal_lessons_are_orchestrator_only_and_workers_get_shared_only |
Green baseline: full suite above.

Open: `brain_worker_central` is unused outside tests (dead-code warning until brain-c1 wires recall). Index/tools line names
brain_search/brain_read/brain_write (brain-c1). Review of Part A may add fix commits to merge.

## Review fixes (FIX-REQUIRED round)
- MED: `brain_ws` returns None when the workspace folder is gone; repro test `migration_does_not_recreate_a_deleted_workspace_folder` was red first.
- LOW: wrappers test now checks the note right after `save_notes` / `save_tuning`; M-C10 (save_notes drops its note write) RED.
- LOW: `migration_redacts_a_saved_secret_and_raises_a_heads_up` added.
- LOW: no change for repeated `brain_build`: it already skips writing when the field hash is unchanged; the remaining cost is open + list per call, which needs a cache.
- M-C11 (drop the is_dir check) RED. `cargo test -q`: 1258 passed, 0 failed.
