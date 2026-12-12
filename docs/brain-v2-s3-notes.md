# Brain v2 S3 (agent-facing): build notes

Branch `brain-s3`, off main 277df20. Plan: docs/plan-brain-v2.md (S3 row, §7 deviations).

## What changed
- **src/app/brain_policy.rs (new, D11):** `visible(note, audience)` (worker cut to shared central notes;
  central lessons by workspace type and `lesson_scope`; the Command chat sees all), `hidden_tools(command)`
  (save_project_notes, save_tuning_notes for the Command chat), `recall_for_new_task`, `recall_for_send`
  (recall unless the message goes into a running turn), `shared_rules`, `SHARED_RULE_TOKENS`.
- **src/app/brain_agent.rs:** search/read/recall filter through `visible` (orchestrators now get the lesson
  filter too, central only); brain_write runs the D17 guard for lesson-tagged notes (same title or
  `supersedes` → update in place, old body to `archive/`, restored if the new write is refused; close match →
  refused naming the note); a lesson write by an orchestrator/Command clears `owes_lesson` (D9); a write to
  the brief/rules/tuning title goes through `write_whole` (D3).
- **src/mcp.rs:** one-line calls (spawn recall, send recall, hidden tools in tools/list and the call gate);
  wait gate names brain_write; descriptions: save_lessons "legacy: prefer brain_write, one note per
  lesson", save_project_notes/save_tuning_notes say they're Brain notes (limit 8000, the real check),
  brain_write explains lesson tags, the guard and `supersedes`.
- **src/app.rs (outside the fence):** WORKER_APPEND +2 lines; both handoff prompts start "First save each
  durable decision, rule or gotcha with brain_write"; ORCH "Learning" and "Project memory" teach
  brain_write; BUSINESS_MODE project lesson via brain_write; both nudges name brain_write; import step 5
  writes one rule note per topic, pins the core ones, no cap (D14).
- **src/app/brain_core.rs:** lesson headings name `brain_write tag lesson-*`; `brain_rules` appends every
  shared central rule in full; `brain_over_check` raises one heads-up past 800 tokens.
- **src/prompts/command.md:** a Brain line (central Brain, lesson tags, briefs belong to orchestrators).

## D13 check: brain_write in the read-only handoff turn
`roles::turn_tools(_, true)` gives `--tools Read,Glob,Grep`, which limits built-in tools only. The runner
still passes `--mcp-config` and adds no `mcp__app__*` entry to `--disallowedTools` (runner.rs build_command),
and mcp.rs has no handoff-specific gate, so brain_write is callable in the handoff turn. Not run live.

## Open points
- Workspace pinned rule notes still go through `brain::budget(.., CORE_TOKENS_WS)` in `brain_rules` and can
  be left out past the budget (S1 behaviour, heads-up raised). With D14's import pinning more rule notes this
  is more likely, and it conflicts with the user's "every rule always in full" rule. Not changed here (S1's
  code, outside S3); needs a decision.
- Orchestrator prompts still show central pinned notes (including shared rules) through the central budget
  (S1, unchanged).

## Mutation check (builder, 12-12; each RED with its guard removed)
- M1 skip the duplicate guard: RED [brain_write_lesson_dedupe_near, brain_write_lesson_dedupe_exact]
- M3 no owed-lesson clear: RED [brain_write_lesson_clears_owed_gate]
- M4 clear on any write: RED [non_lesson_write_keeps_gate]
- M5 drop dev-lesson filter: RED [business_worker_never_recalls_dev_lessons]
- M6 drop business-lesson filter: RED [dev_worker_never_recalls_business_lessons]
- M7 drop lesson_scope none: RED [lesson_scope_none_hides_central_lessons_in_search]
- M8 filter only workers (old brain_hits): RED [business_worker_never_recalls_dev_lessons]
- M9 worker cut dropped: RED [worker_never_sees_an_orchestrator_note]
- M10 no recall on send: RED [send_new_task_gets_recall]
- M11 Command offered save_project_notes: RED [command_chat_has_no_save_project_notes]
- M12 Command may call save_project_notes: RED [command_chat_has_no_save_project_notes]
- M13 shared_rules ignores visibility: RED [shared_central_rule_reaches_worker_rules]
- M14 shared rules not in thread rules: RED [shared_central_rule_reaches_worker_rules]
- M15 no rollback on refused update: RED [refused_lesson_update_keeps_the_old_note]
- M16 Whole title not via write_whole: RED [brain_write_whole_title_keeps_field_copy]
- M17 Command filtered like orchestrator: RED [command_chat_sees_every_central_lesson]
- M2 close match not refused (rerun with a compiling mutation): RED [brain_write_lesson_dedupe_near]
- After moving the tests to sync + own runtime (clippy await_holding_lock), M1 and M10 re-run: RED.
