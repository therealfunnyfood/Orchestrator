# Prompt and harness audit, 2026-12-10

Read-only audit of `main` at `ca5ffcf`. Nothing in source was changed; this file is the only output.

## Which skills ran

| Skill | Status | How it was checked |
|---|---|---|
| `prompt-audit` | **Ran.** A subcommand of the bundled `claude-api` skill (Claude Code 2.1.316): `/claude-api prompt-audit`, guide `shared/prompt-audit.md`. | `Skill("claude-api", "prompt-audit")` loaded. `Skill("prompt-audit")` on its own returns "Unknown skill". |
| `harness-audit` | **Ran** on Claude Code 2.1.345: `/claude-api harness-audit`, guide `shared/harness-audit.md`. See "Findings (harness-audit)". | On 2.1.316 it did not exist. After the update, `Skill("claude-api", "harness-audit")` loaded. |

## Assumptions (prompt-audit Step 0)

- **Scope:** the prompt text that the app sends to its agents, plus this repo's own agent configuration:
  - prompts: `src/app.rs` (`WORKER_APPEND`, `ORCH_APPEND`, handoff prompts, `BUSINESS_*`, `CONTEXT_NOTE`, housekeeping notes), `src/prompts/command.md`, `src/roles.rs`;
  - tool descriptions: the 54 tools in `src/mcp.rs`;
  - repo docs and hooks: `docs/dev-playbook.md`, `tools/hooks/*`.
- **Not in scope:**
  - There is **no `CLAUDE.md`** in the repo, so it could not be audited.
  - `.claude/settings.json` was not read: the skill says not to read settings or hook definitions because they may hold secrets.
  - The local-model prompts (`src/plan_exec.rs:36`, `src/local_eval.rs:397`) target non-Claude local models, and their exact step scripts fall under keep-list item 3 (fragile execution). No findings there.
- **Target model:** `claude-opus-5-5` for the orchestrator, Command chat and reviewer roles. `claude-sonnet-5-5` and `claude-haiku-5-5` for the roles that default to them (`src/roles.rs`).
- **Format:** the severity below is this report's own rating. Confidence follows the skill's rubric. As the brief asked, each finding has a one-line suggested fix instead of a full unified diff. No fix was applied.

## Summary

The prompts are in good shape for current models. There is almost no pressure language (no `MUST`/`CRITICAL`/`IMPORTANT` in prompts or tool descriptions), no thinking scaffolds and no prefill. Cache hygiene is good: the time, `[context]` and notes updates go in the message and the system prompt stays byte-stable.

The real issues are:
- a stale fact in the playbook about the command hook;
- numeric output clamps in the role texts and the handoff prompt;
- model IDs pinned as prose in several places;
- a builder-model conflict between the playbook and the app's role table;
- a few under-described tool descriptions.

**Counts:** HIGH 1 · MED 8 · LOW 8 (17 total).

| Group | Findings |
|---|---|
| 1 Dated prompt text | 5 |
| 2 Config files | 6 |
| 3 Tool descriptions | 3 |
| 4 Request config / architecture | 2 (the CLI builds the requests, so most API items don't apply) |
| Flags | 1 |

## Findings (prompt-audit)

| # | Sev | Location | Evidence | Pattern | Why | Conf | Suggested fix |
|---|---|---|---|---|---|---|---|
| 1 | HIGH | `docs/dev-playbook.md:65`, `:70-71` | "Command hook (**proposal, not installed**)… The command hook is not installed yet; until they are, the written rules in §5 are the only protection" | G2 volatile specifics (stale fact) | The PreToolUse hook `docs/guard-proposal/orch_guard.py` is live. It blocked this audit's own Bash calls twice (rule H6). Threads reading the playbook are told the wrong thing about their guard. | High | Rewrite the row and the sentence: "installed as a PreToolUse hook (project settings)". Delete "not installed yet; until they are…". |
| 2 | MED | `docs/dev-playbook.md:14`, `:32` vs `src/roles.rs:32`, `src/app.rs:213-215` | Playbook: "Code is written by Opus at medium". Role table: builder defaults to `claude-sonnet-5-5`. Orch prompt: "claude-sonnet-5-5 for routine coding" | G2 instruction files that contradict | git blame: playbook line from 2026-11-29, roles line from 2026-12-01. The two files cover different scopes (this repo's process vs. the shipped app's defaults), but a `role: builder` spawn here silently gets Sonnet. | Med (flag direction) | Add to playbook §1: "spawn builders with `model: claude-opus-5-5` explicitly; the app's builder role defaults to Sonnet". |
| 3 | MED | `src/roles.rs:50` | reviewer: "Report at most 15 lines, each finding with file:line and a severity" | G1f numeric output ceiling | A cap on a review can cut findings. It also clashes with playbook §3 `:101`, `:116`, which want a mutation list and "what was not reviewed". | Med | "Report every finding, one per line (file:line, severity, fix), then what you didn't review." |
| 4 | MED | `src/roles.rs:37-42` | builder: "write a 5-line plan into the log… End with a 4-line report" | G1f/1c choreography + numeric caps | Fixed line counts were written against models that padded. The "log" it refers to has no location. | Med | "Before coding, note files, edge cases and verify commands in the task log (`.orchestrator/…`); end with status, files, what changed, log path." |
| 5 | MED | `src/roles.rs:67-68` | researcher: "Look in existing notes first, then sources, then this code, then the web (at most 3 pages). Write a note of at most 150 lines." | G1c strategy coaching + G1f caps | The search order is a heuristic the model already follows, and the numeric caps starve hard research. | Med | "Check existing notes and the code before the web; write a note covering only what's new." |
| 6 | MED | `src/app.rs:140` | `ORCH_HANDOFF_PROMPT`: "Write a SHORT handoff for it: at most 15 lines." | G1a caps emphasis + G1f ceiling | The real goal (don't repeat the task files) is already stated. The number and the capitals add pressure but no information. | Med | Drop "SHORT… at most 15 lines" and keep "Write only what is NOT in .orchestrator/". |
| 7 | MED | `src/app.rs:213-215`, `:4274-4281`; `src/mcp.rs:524` | `claude-haiku-5-5 … claude-sonnet-5-5 … claude-opus-5-5` as prose | G2 pinned model names / volatile specifics | Three prose copies plus the `roles.rs` defaults. `BUSINESS_SWAPS` matches the exact text (a test at `app.rs:6867` guards it), so a model bump means four synchronized edits. | Med | Render the model IDs from one constant (e.g. in `config.rs`) with `format!`/`concat!` in the prompt, the swaps and the `spawn_thread` description. |
| 8 | MED | `src/mcp.rs:609-610` | `configure_thread`: "Change a thread's model or effort for its next turns." | G3 under-described | It doesn't mention the effort cap and approval, what happens if the user declines, or how it interacts with a role. The schema has `effort_reason`, but the description gives no context for it. | Med | Add: "Effort above the cap (xhigh/max) needs effort_reason and the user's approval; if declined, high is used. model is a model id or 'default'." |
| 9 | MED | `docs/dev-playbook.md:159` | "the fake CLI (see the live-test memory note)" | G2 path that doesn't resolve | It points to a personal agent-memory file outside the repo. Fresh threads on another machine, or contributors, can't open it (and it's personal setup in an open-source doc). | Med | Point to a repo doc that covers the fake CLI (e.g. a §16 gotcha), or state the two facts inline. |
| 10 | LOW | `src/mcp.rs:599-605` | `list_threads` / `read_thread` are one-line descriptions | G3 under-described | `final_report` (`app.rs:287`) tells the orchestrator "read_thread for the rest", but `read_thread` doesn't say it returns the full result. | Med | Add to `read_thread`: "returns the full last result (thread reports are cut at 1500 chars)". |
| 11 | LOW | `src/app.rs:114-116` | `WORKER_APPEND`: "If you end your turn while a background command (run_in_background) still runs…" | G3 prompt text naming a tool the thread may not have | The docs and plan-reviewer roles (`roles.rs:58`, `:83`) and L1/L2 local threads (`local_ai.rs:138-142`) have no Bash. | Med | Append this paragraph only when the thread's tools include Bash. |
| 12 | LOW | `src/app.rs:212` | "The user wants usage kept low" | G1 identity/context accuracy | The shipped prompt asserts a preference on behalf of every user of an open-source app. | Low | "Keep usage low unless the user's notes say otherwise," or derive it from a setting. |
| 13 | LOW | `src/app.rs:3132`, `:3149`, `:3166` | "[Automatic note from the Orchestrator app, not from the user…]" inside the user message | G4 harness notices in user text | Current models handle harness notices best in a separate system channel. The Claude Code CLI has no mid-conversation system message, so this is a flag only. | Low | flag: revisit if the CLI gains a system-message channel. |
| 14 | LOW | `src/app.rs:4329-4331`, `:3048` | `[context]` carries plan usage %, resets and gates every time it changes | G4 budget gauges in context | Gauges in context can cause early wrap-up. Here it is deliberate: plan limits are real, and it's sent only when it changes. | Low | flag: keep; watch for early wrap-ups near the gates. |
| 15 | LOW | `src/roles.rs:3` | "The texts here are short placeholders; the full texts are W2b." | G2 volatile specifics | The texts now include the W2b items in `docs/efficiency-design.md:129` (4-line report, ≤15 lines). This is a comment, not a prompt. | Low | Update the comment once W2b's status is confirmed. |
| 16 | LOW | `docs/dev-playbook.md:90-91`, `:135`, `:182` | "(the first project: two resubmits crossed with accepts and wiped them)", "the first guess has been wrong often" | G2 history narratives | They work as reasons (keep-list item 1), so no edit is proposed. | Low | flag: no change. |
| 17 | LOW | `src/prompts/command.md:7` | "Treat every brief as the most important thing you write." | G1a emphasis | It is mild, and the previous sentence gives the reason. | Low | flag: optional. Merge it into the reason sentence. |

The keep-list was checked. These stay:
- `approve`'s "Never call it yourself" (`mcp.rs:18`): a contract with a reason.
- The "no cheating to green" lists in builder and reviewer: working redundancy that agrees.
- The varied good/bad brief examples (`command.md:104-126`).
- The `local_eval` and `plan_exec` exact step scripts.

## Other observation (not from a skill)

- LOW, `docs/guard-proposal/orch_guard.py` (H6): the guard blocks a read-only `[ -e docs/guard-proposal/orch_guard.py ]` existence test. That is a false positive on a read-only command. Suggested fix: let H6 match only write, move or delete verbs on the protected paths. This was seen incidentally; it is not a harness-audit result.

## Findings (harness-audit)

Ran on 2026-12-10 with Claude Code 2.1.345: `Skill("claude-api", "harness-audit")`, guide `shared/harness-audit.md`. Read-only: no source edits, nothing run.

**Assumptions (Step 0)**
- Project root: the repo root (`main`, `071aa59`). Scope: the harness the app builds around its agents (`src/app.rs`, `src/roles.rs`, `src/prompts/command.md`, `src/mcp.rs`, `src/runner.rs` CLI arguments, `src/events.rs` stream translation, `src/config.rs` defaults, `src/app/auto_handoff_app.rs`), plus `tools/hooks/*`, `docs/guard-proposal/orch_guard.py` and `docs/dev-playbook.md`. `prompt-audit` (above) covers the prompt text. This section adds only harness mechanics.
- Target: `claude-opus-5-5` (orchestrator, Command, reviewer); `claude-sonnet-5-5` / `claude-haiku-5-5` for the roles that default to them. Per-model facts come from the skill's `model-migration.md` → Migrating to Claude Opus 5.5.
- The app does not call the Messages API. It drives the `claude` CLI (`-p --input-format stream-json`), so request fields such as `thinking`, `tool_choice` and `cache_control` are set by the CLI, not by this code. The findings cover what the app controls: CLI flags, session and system-prompt handling, routing, tool results, injected text, and rendering.
- The local-model routes (`local_ai`, `plan_exec`) are not Claude routes, so they were not audited.
- **Git history skipped.** The project's own PreToolUse guard (`orch_guard.py` H6) blocked the skill's mandated read-only `git log`/`blame` commands because they pass `-c core.hooksPath=/dev/null` (see #H10). Provenance therefore comes from code comments only. Where no comment exists, it is "unknown - lookup skipped".
- No usage logs or transcripts were read (none in scope), so no counts are given.
- Env, credential and key files, coding agents' settings files and MCP server entries were not audited, and any search match in them was discarded, so check any setting or model ID kept only there.

**Inventory (Step 1):** CLI flags per turn (`runner.rs:379-456`: model, effort, tools, deny list, `--resume`, `--system-prompt-snapshot off`); per-turn plan/API routing (`app.rs:2914`); system prompt build (`app.rs:2946`, `:3193-3214`); per-turn message prefix with time, `[context]`, notes and housekeeping (`app.rs:2040-2063`); auto-handoff session rotation (`auto_handoff_app.rs`, default `config.rs:135`); 54 MCP tools with `isError` results and marked truncation (`mcp.rs:895`, `app.rs:286`, `:4485`); `wait_for_threads` gates (`mcp.rs:1018-1075`); role efforts (`roles.rs`); effort cap (`config.rs:131`); the PreToolUse guard; and git hooks (`tools/hooks`, not agent-facing).

**Top issues:**
1. **Per-turn plan/API backend switching.** It splits one conversation across two billing accounts, which costs cache.
2. **The system prompt changes mid-session** for threads and after an app restart. On Opus 5.5 this breaks the prefix that thinking blocks and the cache rely on.
3. **A 60K-token auto-handoff** rotates orchestrator sessions far below the 150K compaction default on a 1M-context model.

**Counts:** HIGH 2 · MED 3 · LOW 5 (10 total). By group: H1 0 · H2 1 · H3 4 · H4 4 · target response-shape 1.

| # | Sev | Location | Pattern (group) | Finding | Tuned for | Conf. | One-line fix |
|---|---|---|---|---|---|---|---|
| H1 | HIGH | `src/app.rs:2914-2926`, used at `:2073` | Cache-breaking: account switched mid-conversation (H4) | `resolve_backend` picks plan or API on **every turn** to hit the mix target. A resumed session can therefore alternate between subscription and API key. Each switch re-pays the whole prefix as a cache write, and Opus 5.5 thinking blocks are bound to the account and conversation that produced them. | unknown - lookup skipped (comment: meet the mix target) | Med | Pick the backend once per session (at start or handoff) and balance the mix across sessions, not turns. |
| H2 | HIGH | `src/runner.rs:443-445`; `src/app.rs:3205-3214`, `:2949-2952`, `:2944-2945` | History edit: system prompt rewritten mid-session (H3) | `--system-prompt-snapshot off` makes each resume send the freshly built prompt. Threads re-read project rules live (`worker_prompt`). The orchestrator's notes freeze is in memory only, so after an app restart a resumed session gets the current notes. Settings text (mix, effort cap) changes the prompt at once. On Opus 5.5 a changed `system` fails the preserved-thinking prefix check, which can drop thinking or return a 400, and it re-bills the cache. | Comment: notes or settings "can change between turns on a user action" | High | Freeze the thread prompt per session the way the orchestrator's notes are, persist `session_notes` across restarts, and deliver later changes as a message block (as `[notes updated]` already does). |
| H3 | MED | `src/config.rs:135`, `:295`; `src/app/auto_handoff_app.rs:53-56` | Client-side summarize-and-rotate trigger below the API's compaction default (H4; H1 context-reset row folded in) | Orchestrator sessions hand off to a fresh session once context passes 60K tokens. The validator floor is 20K. The rationale is plan usage, but no Opus 5.5 measurement is recorded. Each handoff is an extra turn and can drop state the next session needs. On Opus 5.5, cache reads cost 0.05× input. Related: prompt-audit #6 (the handoff prompt's line cap). | Comment: "usage fix, slice 2" (cost, not a model failure) | Med | Re-set the default to 150K (the API's compaction default; old value 60K; not yet measured on Opus 5.5), then measure handoffs per session and cost per completed task. |
| H4 | MED | `src/events.rs:261` (no `thinking` case) | Target response-shape change | On Opus 5.5, notes between tool calls arrive as progress-update `thinking` blocks, empty by default. The stream translator renders only text, so a thread's long turn goes silent in the UI. | n/a (new on target) | High | Render non-empty `thinking` blocks before the next `tool_use`, and turn on the CLI's progress-update thinking display where it offers one. |
| H5 | MED | `src/app.rs:900-937`; `src/runner.rs:430-434` | Model switched mid-conversation (H4) / top-level effort changed mid-conversation (H3) | `configure_thread` changes model or effort for the *next turn of the same session* (`--resume` with a new `--model`/`--effort`). Each change re-bills the cached prefix. Leaving Opus 5.5 drops its thinking blocks, because no other non-Fable model reads them. Related: prompt-audit #8 (the description). | unknown - lookup skipped | Med | Start a fresh session (handoff) on a model change, and say in the description that a model or effort change restarts the cache. |
| H6 | LOW | `src/roles.rs:33`, `:47`, `:56`, `:64`, `:73`, `:81`; `src/config.rs:131` | `effort` set once for every route (H3, class 3) | Every role defaults to `medium` whatever its model, and the cap is `high`. Sonnet 5.5's levels were recalibrated, and Opus 5.5 at the same level thinks more than Opus 5. No sweep is recorded. | unknown - lookup skipped | Low | measure: an effort sweep per role on the target, scored by cost per completed task (no value change). |
| H7 | LOW | `src/mcp.rs:1043-1047`, `:1066-1067`, `:1071-1075` | Harness-written reminders inside `tool_result` (H3) | `wait_for_threads` results append coaching text such as "The user can't see your thinking…" and "(The user sees none of this…)". Text in a tool result carries the tool's trust level and repeats on every call. Same channel issue as prompt-audit #13. The CLI has no mid-conversation system channel. | unknown - lookup skipped | Low | flag: keep the facts, shorten them to one line, and move them to a system channel if the CLI gains one. |
| H8 | LOW | `src/mcp.rs:1049-1059` | Progress-update cadence and a forced lesson step in code (H2) | `wait_for_threads` refuses to wait until the model has told the user something within 20 minutes or saved an owed lesson. These are per-model settings, tuned before Opus 5.5, whose updates are clearer per its section. | unknown - lookup skipped | Low | measure: the gate's hit rate on Opus 5.5 (re-set the 20-min cadence from data; keep the user-facing facts). |
| H9 | LOW | `src/runner.rs`, `src/events.rs` (no `refusal` handling); `src/app.rs:2171` | Empty reply or refusal accepted (H4) | Only handoff turns check for empty final text. A thread turn ending on a classifier refusal (Opus 5.5 adds `bio`) or with no text reads as done. Not seen in logs (none read). | unknown - lookup skipped | Low | flag: record an empty or refusal result as its own status and show it to the user and orchestrator. |
| H10 | LOW | `docs/guard-proposal/orch_guard.py:575-577` | Guard denial wider than its policy (H3; security layer, keep list 2) | H6 matches any `core.hooksPath` in a git command, including read-only `git log`/`blame`, which run no hooks. It blocked this audit's provenance step. Same rule as the "Other observation" above, with a different false positive. | unknown - lookup skipped | Low | flag (guard logic, no edit proposed): limit H6 to `commit`/`push`/`merge`/`rebase`/`am`; keep the denial wording. |

**Keep list checked:** the guard's rules and the tool `deny` list (permission boundaries); `isError` results and the "(cut short)" and "[truncated]" markers (`mcp.rs:895`, `app.rs:286`, `:4485`), which already say what was cut; the per-message time note (`app.rs:2051`, class 4); `wait_for_threads`' "to wait longer, end your turn" (a real completion path, since thread reports start the next turn); the per-commit fresh reviewer in the playbook (a check on finished work, not per step); and the git hooks (deterministic checks).

**Proposed diff:** per the brief, the one-line fixes above replace the unified diff. Behavioral: H1, H2, H3, H4, H5. Measure-only: H6, H8. Flags only: H7, H9, H10.

**Verify (Step 7):** This audit did not run your code or prompts, so it has not measured what any change does on your project. Test each change before you rely on it. Test one finding at a time against real orchestrator and thread tasks, and compare cost per completed task, cache-read share, handoffs per session and the score. No eval exists yet; `/claude-api build-eval` can make one.
