# Prompt and harness audit, 2026-12-10

Read-only audit of `main` at `ca5ffcf`. Nothing in source was changed; this file is the only output.

## Which skills ran

| Skill | Status | How it was checked |
|---|---|---|
| `prompt-audit` | **Ran.** A subcommand of the bundled `claude-api` skill (Claude Code 2.1.316): `/claude-api prompt-audit`, guide `shared/prompt-audit.md`. | `Skill("claude-api", "prompt-audit")` loaded. `Skill("prompt-audit")` on its own returns "Unknown skill". |
| `harness-audit` | **Not run: waiting on a CLI update.** The user confirmed it ships in Claude Code 2.1.335+, and this install is 2.1.316. | `Skill("harness-audit")` returns "Unknown skill". The `claude-api` Subcommands tables have no such entry, and a grep of every bundled `claude-api` file for "harness-audit" / "harness audit" finds nothing. No hand-made substitute was written. Re-run it after the update. |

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

## Pending

- Run `harness-audit` after Claude Code is updated to 2.1.335+, and add its findings as a separate section here.
