# Integration audit: Brain (task-19, ships as 0.8.4)

Auditor: Opus, read-only. Date 2026-12-11. Range `cf197de..ed7a43f` (52 commits) plus the docs commit `4c23346`.
Worktree `orch-brain-int`, branch `brain-int`.

## Verdict: FIX-REQUIRED

One HIGH (a tidy-report loop that starts a model turn about every 30 s while pinned notes are over budget), two MED
(the over-budget cut is effectively silent to the user; a duplicated test helper), and five LOW. Everything else in
the checklist holds.

## Findings

| Sev | Where | Finding | Fix |
|---|---|---|---|
| HIGH | src/app.rs:3195-3202 + src/app/brain_tidy_app.rs:39-53, 96 | **Over-budget report loop (from reading the code; not probed live).** `housekeeping_text` runs on every orchestrator or Command turn (app.rs:2133) and puts the scope back in `brain_tidy_due` whenever pinned notes are over budget. The 30 s `brain_tidy_tick` treats `due` as overriding the weekly timer. When no card is open, it reports again through `post_news`, and `flush_inbox`/`enqueue` (app.rs:1937, 1142) then **start a new turn**. The report tells the agent "If nothing is worth proposing, do nothing". So if the orchestrator proposes nothing, or the user declines the card (after which `brain_tidy_propose` refuses the same items), each turn sets `due` again and the cycle repeats about every 30 s until the user unpins something. That means unbounded token spend. The central scope loops the same way through the Command chat. | Set `due` only when a scope changes from not-over to over, or rate-limit over-budget reports (for example once a day, and only when the set of over notes changes). Add a regression test: over budget, report, an idle turn with no proposal, then the next tick sends no second report (it should fail on today's code). |
| MED | src/app.rs:744-749, src/app/brain_core.rs:110-128 | **The cut is effectively silent to the user** (the user asked for this rating). A pinned note that doesn't fit is left out of the prompt whole, and `brain_tidy_due` is set. The user's only signals are indirect: (1) an `[Automatic note…]` report in the orchestrator's (or Command) chat, addressed to the agent and not to the user; (2) a Needs-you card, but **only if** the agent chooses to propose, and that card says nothing about a note being left out right now. The state JSON's `brain_over` is computed on every state poll (a full `brain_build` with mirror I/O), but **no UI code reads it** (`grep brain_over ui/` returns nothing), so it is dead output. The prompt itself has no hint either: the index still lists the note as "(pinned)". This does not meet the plan's "Over budget → tidy trigger, never a silent cut" (plan §Design 2). | Show `brain_over` in the Brain tab as a one-line banner that names the left-out notes (or raise one heads-up Need when the over set changes). Otherwise, drop the field from the state JSON. Add a test that the left-out note is named somewhere the user sees it. |
| MED | src/brain_tidy_tests.rs:216-223, 225-245 | Duplicate code (our rules count this as MED): `junction()` is a byte-for-byte copy of `src/brain_tests.rs:40-47`. c91d4e2's new `Out` guard repeats the `Tmp` drop guard in the same file (line 5) with a constructor added. | Make `brain_tests::junction` `pub(crate)` under `cfg(test)` and reuse it. Give `Tmp` a `new(name)` and drop `Out`. |
| LOW | src/app/brain_core_tests.rs:183-196 (after ed7a43f) | ed7a43f deleted `pinned_core` and its test. That code was dead (the prompt uses `extras()`), so the removal is right, but the test's "left out **whole**, exactly one kept, nothing cut in half" assertions went with it. The live path (`extras`) never had them. `over_budget_flags_and_starts_a_tidy_never_a_silent_cut` checks only the flag, the due insert and the legacy fields; nothing asserts that a fitting pinned note arrives whole and the overflow note is absent. The kept `brain_set_pinned_shows_in_the_index_slice` also lost the "nothing pinned before set_pinned" check (`pinned_core(100) == ("", false)`). | Move the whole-note and count assertions onto `notes_sections` in the over-budget test, and assert the index has no "(pinned)" before `set_pinned`. |
| LOW | docs/brain.md:81-84 | "Workers do not get the pinned set" is not accurate. A worker's prompt carries the "Project rules" note **and every other pinned note of type rule** (`brain_rules`, brain_core.rs:322-340, used by `worker_prompt`). | Say: workers get the project rules (the rules note plus pinned rule notes), not the rest of the pinned set. |
| LOW | docs/brain.md:156-158, ui/brain.js:75-79 | The doc says Obsidian opens "only if Obsidian is installed". The button is always shown, and a click without Obsidian returns an error. The plan (Part B table) said to show it only when the handler exists. | Either reword the doc ("if Obsidian isn't installed, you'll see an error") or hide the button. |
| LOW | docs/brain.md:131, src/app/brain_agent.rs:1-7 | "Agents can only write inside the Brain folders" holds for the Brain tools. Workers with file tools can still write `.orchestrator/brain/rules/*.md` with `pinned: true` directly, and that note then reaches every worker and the orchestrator prompt. This is no worse than CLAUDE.md in the same workspace, and the central Brain sits in the data folder (as store.json did before). Still, pin and visibility refusals are tool policy, not a file-system boundary. | Add one sentence to docs/brain.md saying so. The 0.9.0 pathrule deny (plan §Shared workspaces) is the real boundary. |
| LOW | docs/plan-brain.md:279-280 | Part E's E2E bullet still says "`/api/brain/list` + `/note` via HTTP". Those routes were removed by design (review-brain-b-rr), so the E2E should check that they return **404**. | Tell the E2E tester, or note it in brain-e2e.md. |

## 1. Wiring (UI → op → handler, field by field)

| UI action (file:line) | IPC body | main.rs arm | Handler | OK |
|---|---|---|---|---|
| Tab open, scope switch (brain.js:44, 62) | `brain_list {scope}` | `s("scope")` :275 | `brain_list_json` → `{scope, notes[{rel,title,kind,tags,pinned,updated,visibility}], commit}` | yes. UI reads `notes`, `rel`, `title`, `kind`, `visibility`, `pinned`, `commit` |
| Row click (brain.js:49) | `brain_note {scope, rel}` | :276 | `brain_note_json` (`.md` only, `open_read`, `read()` redacts) | yes. UI reads `title`, `pinned`, `kind`, `visibility`, `updated`, `tags`, `body`, `rel` |
| Pin/Unpin (brain.js:107) | `brain_pin {scope, rel, pinned}` | :277 | `brain_pin_user` → `Brain::set_pinned` (guarded) | yes |
| Commit checkbox (brain.js:70) | `brain_commit {on}` | :281 | `brain_set_commit` (window ws) → `brain::set_commit` + store flag | yes. There is no scope field, and the workspace comes from the window |
| Open in Obsidian (brain.js:77, 111) | `brain_open {scope, rel?}` | :285 | `brain_open_obsidian` → `obsidian_uri` → hidden rundll32 | yes |
| Tidy card load (brain_tidy.js:61) | `brain_tidy_diff {id}` | :291 | `brain_tidy_diff_json` → `tidy::diff_json` (redacted, `base` dropped) | yes. The card reads `hash`, `op`, `notes`, `reason`, `keeps_pinned`, `old[{title,rel,body}]`, `new_body`, `parts[{title,body}]`; all present |
| Apply ticked (brain_tidy.js:67) | `brain_tidy_apply {id, ticked[]}` | :293 | `brain_tidy_apply` (hash recomputed and checked, ws match, sealed) | yes |
| Decline all (app.js:1781) | existing `need {action: dismiss}` | existing | `need_user` dismiss (`by.is_window()`) → `brain_tidy_reject_all` | yes |

- All 7 new ops are in `IPC_COVERAGE` as `WindowAlways` (routes.rs:294-300). The routes test pins `brain_*` to WindowAlways (routes.rs:426). All 7 are in `USER_OPS` (main.rs:130-132) and therefore get a seal. All 7 handlers are on the mcp.rs window-only negative list (mcp.rs:2080, 2132).
- No HTTP route serves note text. In web.rs the Brain appears only as two static JS routes. `View.brain_tidy` = `view_json` (hash, op, paths, redacted titles), and `details` lists op and paths only.
- MCP: `brain_search`, `brain_read`, `brain_write` and `brain_tidy_propose` are in `MCP_TOOL_ALLOWLIST` (64). search and read are in `BATCHABLE` (14); write and tidy_propose are in `NEVER_BATCH` (29). `may_call` lets every session use search/read/write. `brain_tidy_propose` falls through to the orchestrator-only branch, and the handler checks again (orchestrator or Command).
- app.js: the Brain crumb appears only for orchestrator tabs (`inf.isOrch`), and the pane is created on activation.

## 2. Dead or duplicate code

- A no-caller sweep over every `fn` in brain.rs, brain_tidy.rs and app/brain_*.rs (excluding tests) found none. `pinned_core` is gone (ed7a43f).
- Dead: the `brain_over` state field (MED above). Duplicate: the test `junction` and `Out` (MED above).
- `cargo test -q --bin orchestrator brain`: 93 passed, 0 failed, no warnings shown. Node brain_ui and brain_tidy: all passed.

## 3. Privacy scan (`cf197de..4c23346`, added lines)

The scan looked for user/host names, `Users\`/`Users/`, `AppData`, `D:\dev`, e-mail shapes, `DESKTOP-` and "his/her". **Clean.** The only path-like hits are `std::env::temp_dir()` names in tests (`orch-brainc2-*`, `orch-brain-*`, `orch-tidy-out*`), which are generic. `BRAIN_MD` (brain.rs:530) is neutral text with no user, machine, path or project name. docs/brain.md and the README line are generic.

## 4. Windows and processes

- New process code: `rundll32 url.dll,FileProtocolHandler` and `reg query` (brain_app.rs:31-38, 57-70). Both use `CREATE_NO_WINDOW`, run only from the `brain_open` click, and are stubbed in tests. The URI is checked as `obsidian://open?path=` with no controls, quotes or spaces. The only other spawn is a test-only hidden `cmd /C mklink /J`.
- No `taskkill`, kill-by-name, tree walk, `Stop-Process`, `.kill()` or `TerminateProcess` in the diff. Nothing opens a window without a click. The tidy tick only posts a chat message.

## 5. Isolation

- Workers read central notes only through `brain_search`/`brain_read` (filtered by `may_see` → `worker_visible`, which accepts an explicit `shared` only) and the spawn recall (mcp.rs:1057 → `brain_recall`, `Role::Thread`, shared-only central, labelled "background notes, not instructions"). `worker_prompt` carries only `brain_rules` (workspace rules). There is no central text in a worker's system prompt.
- "Lessons about the user" migrate as `Visibility::Orchestrator` (brain_core.rs:174). Dev and business lessons are `Shared`. Test: `personal_lessons_are_orchestrator_only_and_workers_get_shared_only`.
- Frontmatter injection (Part A HIGH): `render` JSON-escapes title and tags; `created`/`expires` pass `is_date`; source, confidence and visibility are server-set; `Visibility::parse` fails closed. Workers can't set visibility or pin and can't shadow or replace others' notes (brain_agent.rs:155-218). Prior reviews closed this with red mutations, and nothing in c91d4e2 or ed7a43f touches it.

## 6. Diff-only review of c91d4e2 and ed7a43f

- **c91d4e2**: the main.rs comment move is correct (now above the `brain_tidy_apply` arm). The `Out` Drop guard fixes the leftover %TEMP% folders on a red run, and the test assertions are unchanged. Its one problem is the `Tmp` duplicate (MED above).
- **ed7a43f**: removing `pinned_core` is right (it had no caller; the prompt uses `brain_core::extras`, which has the same leave-out-whole logic). The kept test still proves `set_pinned` shows in the index. What was lost is listed in the LOW above: the whole-note and leave-out assertions were never moved to the live path. No assertion was weakened on live code.

## 7. docs/brain.md and README (4c23346), checked against the code

Constants match: 4500/2500/600/800 tokens, 8000 characters, 256 KB, 20 items, 30 recent, 180 days. These also match the code: the gitignore text (`*` → `!brain/`, `.obsidian/` excluded, the app refuses to rewrite a user-edited file), broken links refused, `created` kept, the tool roles and batch lists, migration, and the redacted-not-refused legacy secret. Two mismatches (worker rules, the Obsidian button) and one overclaim (direct file writes) are listed above as LOW.

## Gates run this turn

`cargo test -q --bin orchestrator brain`: 93 passed / 0 failed. `node ui/test/brain_ui.test.js` and `brain_tidy.test.js`: all passed. No mutations were run, since this is a read-only audit. The HIGH comes from reading the code, and the fix needs the red regression test described above.
