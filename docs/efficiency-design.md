# Efficiency design: lessons from a lean multi-agent setup

Design only (2026-12-01). The source is six markdown files from another project's setup (procedure, overseer,
builder, reviewer, researcher, deep-research). We take the patterns, none of that project's details, and keep
only what cuts tokens, review rounds or wasted steps. Everything here is generic. Where a project needs its own
details, an **adapt step** (see A1) generates them.

**TL;DR.** The app already covers about a third of this through prompts (disjoint files, ask with a
recommendation, cheapest model). The big missing pieces are: (1) **roles** with fixed tools, model and prompt
per thread; (2) **task files on disk** as the resume point; (3) **contract docs plus a one-time adapt step**, so
plans start from a map and not from exploring the code; (4) a **plan review before the build** on risky tasks;
(5) **pointer briefs** (file:line, not retelling). Prompt caching stays safe if role text and tool lists are
fixed when a thread is spawned and every live item (queue, statuses) goes in the `[context]` block, never the
system prompt.

## Where the app stands today (evidence)

- Orchestrator system prompt: `orchestrator_prompt` at `src/app.rs:2270`. It is ORCH_APPEND (`src/app.rs:93`) +
  mix + cap + CONTEXT_NOTE (`src/app.rs:3208`) + brief/rules/tuning/lessons. Live data goes in `turn_context`
  (`src/app.rs:2335`) as a `[context]` block, sent only when it changes (`context_for_turn`, commit 44b0821).
- Thread system prompt: `worker_prompt` (`src/app.rs:2464`) = WORKER_APPEND (`src/app.rs:52`) + project rules.
  It is the same for every thread in a workspace, with no role text.
- Tools: the orchestrator gets `Read,Glob,Grep,WebSearch,WebFetch` plus the MCP tools (`src/app.rs:1651`).
  Threads get **every** tool (`tools: None` except for handoff, `src/app.rs:1222`). A global deny list applies to
  all sessions (`src/runner.rs:211`).
- CLI launch: `build_command` (`src/runner.rs:194`) passes `--setting-sources=user,project,local`
  (`src/runner.rs:203`), so a workspace's `.claude/settings.json` is already honored, `enabledPlugins` included.
  `--tools`, `--model`, `--effort`, `--append-system-prompt-file` and `--mcp-config` are per turn.
- spawn_thread (`src/mcp.rs:315`) takes name, task, cwd, model, effort, estimate and kind. It has no role or
  tools parameter.

## Ideas table

Gain is a guess unless noted ("likely"). Effort: S is under 1 day, M is 1–3 slices, L is more.
Cache: ✔ safe, ⚠ needs the stated rule.

| # | Idea | Already have? | Likely gain | Generic approach | Eff | Cache |
|---|---|---|---|---|---|---|
| 1 | Task files on disk + Status as the resume point; queue file; one-line log | **Partly.** update_plan (live list, not on disk); HANDOFF_PROMPT (`app.rs:91`) rebuilds state from the conversation; set_estimate | Resume after a handoff or restart without re-reading the chat: likely 5–20k tokens per resume, fewer redone steps | **Core**: `.orchestrator/tasks/task-N.md` (Status, decisions, subtasks, log pointers), `queue.md`, `log.md`, written by MCP tools `task_create/task_update` so the format stays fixed. The handoff points to the task file instead of retelling | M | ⚠ the queue/top task goes in `[context]`, never the system prompt |
| 2 | Point to files and lines, don't retell | **No.** ORCH_APPEND says "write each brief so a fresh agent can act on it alone" (`app.rs:~100`), which invites retelling | Briefs and reports likely 30–60% shorter; fewer re-reads by the receiver | **Prompt rule** in ORCH_APPEND + WORKER_APPEND: "cite path:line or a doc §; quote only what the reader can't open" | S | ✔ static text |
| 3 | Contract docs per module (README, endpoints, features), refreshed by a cheap model after each change | **No.** Closest: the project brief (save_project_notes, `app.rs:2291`), which is one blob | Plans start from about 100 lines, not a code crawl: likely 10–40k tokens per plan on mid-size repos | **Adapter**: A1 writes `.orchestrator/map.md` (modules → contract doc paths). **Core**: after a task with feature/setting/endpoint changes, the app suggests a Haiku `docs` role thread to update the named docs | M | ⚠ never inline the doc text in the system prompt; give paths only |
| 4 | Research only for new ground; search order notes → sources → own code → web (≤3 pages); notes ≤150 lines, reused | **No** | Avoids repeat web research; likely 20–50k tokens per avoided research thread | **Core role** `researcher` (no Edit, no spawn) whose role text carries the order and caps. Notes go in `.orchestrator/research/`. The orchestrator rule: "research only for a new library, protocol or integration" | S | ✔ |
| 5 | Fresh reviewer checks the PLAN/task file before the build, only for risky or cross-module tasks | **Not in core.** This repo's playbook §3 stage 0 has a plan but no plan review | Catches wrong assumptions before code: likely 1–2 code fix rounds saved per risky task (today: 3 rounds) | **Core role** `plan-reviewer` (read-only, ≤15-line report). An ORCH_APPEND rule says when (spans modules, or touches data, schema, auth, live or security). The project sets the risk list via A1 | S | ✔ |
| 6 | All questions in one numbered message with a recommendation each; if unanswered, decide and record | **Mostly.** ask_user + "tldr, one recommendation and a why" + "if ask_user times out, go ahead with the recommended option" (ORCH_APPEND "Talking to the user") | Fewer interruptions; smaller gain in tokens | **Prompt**: "batch questions per task into one ask_user call; record the answer or your call in the task file" | S | ✔ |
| 7 | Subtask files with exact files, line ranges, signatures and tests; builders default to Sonnet (Haiku for mechanical work) | **Partly.** Model guidance exists, but Opus is "the default" (ORCH_APPEND "Model and effort") | Biggest per-task win: builders don't explore (likely 30–60% fewer builder tokens) and Sonnet costs less than Opus | **Core**: role `builder` defaults to Sonnet medium; `task_split` writes `task-N-S.md` from a fixed template. **Prompt**: Opus only for planning, review, security or ambiguous work | M | ✔ |
| 8 | Parallel builders only on disjoint files and skipping tests; one test run on the changed files; full suite at the end | **Partly.** "Never let two threads edit the same files at once" (ORCH_APPEND) | N parallel test runs become 1, which also spares the box; likely minutes and 2–10k tokens per batch | **Adapter**: A1 records `test_cmd` and `test_changed_cmd` (template using `{files}`). **Core**: subtask files declare their file sets; the app warns on overlap at spawn (a `(read-only)` note or a folder entry `dir/` counts; free-text entries don't) | M | ✔ |
| 9 | On a failure, read the builder's log before escalating the model or effort | **Partly.** "upgrade it with configure_thread" (ORCH_APPEND); playbook rule 15 is this repo only | Avoids blind Opus reruns; likely 1 wasted rerun per failure | **Prompt** + the builder log (#10) | S | ✔ |
| 10 | Builder log (Issue, Files, Steps, Lessons, Tests); final report = status, files, one line, log path | **Partly.** WORKER_APPEND asks for "a short summary of what you did, what changed" | The orchestrator's context grows far less per report (likely 1–3k tokens per report); the logs feed #9 and the tuning notes | **Core role text** for `builder`; logs go in `.orchestrator/tasks/task-N/`. read_thread keeps working | S | ✔ |
| 11 | Drift check: built code vs the task file before commit | **No** | Catches scope misses before the code review: likely 0.5 review rounds per task | **Core role** `drift-check` (Haiku/Sonnet, read-only): diff vs the subtask "done" lines → a list of misses. Run it before review on tasks marked risky | S | ✔ |
| 12 | Restricted tools per role | **Partly.** The orchestrator is restricted (`app.rs:1651`); threads are not (`app.rs:1222`) | Behavior: a reviewer can't "fix" and a builder can't fan out. Tokens: smaller tool lists, likely 1–4k per turn (cached, so mostly the cost of the cache write) | **Core**: the role sets `--tools` / `--disallowedTools` at spawn, fixed for the thread's life | S | ⚠ changing a thread's role mid-life rewrites its cache once; forbid it (spawn a new thread instead) |
| 13 | Deep research: map ≤6 areas → user approves the cuts → ≤6 researchers → synthesis → fresh verify | **No** | Big tasks only; mostly better quality, and the caps stop runaway fan-out | **Core recipe** (an orchestrator prompt section, triggered only when the user asks), built on #4 and #5 | M | ✔ |

### A1. One-time "adapt to this project" step (the per-project adapter)

A button and an MCP tool `adapt_project`. It starts one Sonnet thread (read-only, except `.orchestrator/` and docs)
that:
1. Maps modules: writes `.orchestrator/map.md`, one line per module with its path, language, test command, and
   contract doc paths. It creates missing contract docs (README, endpoints/API, feature list), each at most ~80
   lines.
2. Writes `.orchestrator/project.toml`: `test_cmd`, `test_changed_cmd`, risk keywords for #5, protected paths,
   a UI rules doc if any, and per-role model/effort overrides.
3. Proposes project rules (the existing `save_project_notes` rules) through the Needs-you list. Nothing changes
   without the user's OK.
It re-runs on request, or when the orchestrator notices a missing module.

### Cache rules (must hold for every slice)

- System prompts change only on a user action (as today). Role text is a fixed constant per role, appended at
  spawn. A thread's role and tool list never change during its life.
- Queue, task Status, the open-task list and contract-doc freshness go in the `[context]` block (`turn_context`),
  sent only when they change.
- Never paste a file's contents into a system prompt; name its path.
- Plugins: a plugin's UserPromptSubmit hook that injects text on every turn adds tokens to every message but does
  not break the system-prompt cache (hook text lands in the message, per the docs; see the plugin section).
  SessionStart text that varies per session is fine for threads; per turn it is not.

## Plugins

Checked 2026-12-01 by reading each repo's manifest, hooks and README (not installed). The plugin facts come from a
fetch agent; the CLI facts are from code.claude.com docs.

| Plugin | Repo / version / maintainer | Hooks and per-turn cost | Supply chain | Verdict |
|---|---|---|---|---|
| ponytail 5 | github.com/DietrichGebert/ponytail, **v5.3.3** (2026-10-29), one maintainer, very popular | SessionStart (also on resume and compact): node injects the ruleset (~800 tok) + a `git ls-files` map (≤~500 tok), **once per session**; SubagentStart re-injects into each subagent; UserPromptSubmit is silent unless `/ponytail…` is typed. No per-turn text, so **cache-safe**. The "band" writes a CSV/HTML ledger to `~/.config/ponytail/band/` every turn. SessionStart may copy a statusline script and prompt the model to edit settings | Node scripts run locally; no network unless a band `webhookUrl` is set (it would then POST task names). Not read: `ponytail-runtime.js`, `-config.js`, `-band-import.js` | **Adopt per workspace, builder threads only, pinned.** Fits "smallest change" (fewer review findings). Turn the band off. Project style and tests win over its rules (as the friend's builder says) |
| elephant-goldfish (EGM) | github.com/google/elephant-goldfish-model, **v0.1.1** (2026-11-06), Google LLC, Apache-2.0 | **No hooks.** Ships 10 agents and 8 skills; review and drift are user-invoked only | Low: no install scripts; external URLs need the user's OK. `scripts/` not read | **Copy the pattern; don't make it a dependency.** Optional per workspace for big design docs |
| unslop | github.com/0design/unslop-skill (others share the name; this is the UI one), **v1.0.3**, one designer, 34 stars | No hooks. One `audit` skill (`scripts/detect.mjs`, 37 local checks) writes fix plans to `plans/`; edits only via `execute` in a worktree | **Medium:** `.mcp.json` points to a remote MCP (`oleg.design/unslop/mcp`) whose rule text changes without a reinstall, i.e. prompt content from a third-party server; may ask to `npm ci` | **Not by default.** UI workspaces only, on the user's OK, with the remote MCP turned off or the canon pinned locally |

**(d) EGM vs our process.** Our reviews (playbook §3) are *code* reviews by one fresh Opus. EGM reviews *design
docs* in stages 5–9 (zoom-out, comprehension with only the doc, design/style loop, implementation readiness), with
parallel fresh subagents that inherit the session model (Opus here, so costly). It also has a resolve step that
edits the doc. Its drift report is *doc → code*: the main agent greps the named files and symbols and lists the
gaps, writing to `<date>_DRIFT_REPORT.md`. Patterns worth copying into roles #5/#11: (1) a comprehension pass
that sees only the document, which catches plans that aren't self-contained; (2) agents with `tools: Read, Grep,
Glob` and `omitClaudeMd: true`, i.e. truly fresh and cheap; (3) the drift output being "divergences only". Adopting
EGM itself would add 4–6 Opus subagents per review, more than the one plan-reviewer we need for most tasks.

**(c) Per-workspace enabling (no global change).** `build_command` already passes
`--setting-sources=user,project,local` (`src/runner.rs:203`). Options, best first:
1. **`--plugin-dir <pinned copy>`**, repeatable and session-only (cli-reference). The app keeps a vetted copy per
   plugin at a pinned commit under its data dir and passes it only for workspaces/roles with that plugin on.
   Nothing global, nothing in the repo, no silent updates. Unverified: that `--plugin-dir` works with `-p`
   (docs say installed plugins do load in `-p`). Test in a scratch `HOME`.
2. `--settings <file>` with `enabledPlugins` (session-only, merged above project/local). It needs the plugin
   installed at user scope and disabled there; the docs don't state that `--settings` carries `enabledPlugins`.
3. Project scope: `claude plugin install X --scope project` / `.claude/settings.local.json`. This writes into the
   user's repo, and the enable becomes visible to their own Claude sessions in that folder.
Plugin choice must be fixed per thread for its life (cache rule). Ponytail's SessionStart text is fine; switching
it on mid-thread would add text mid-conversation, not break the prefix, but keep it fixed anyway.

**Bonus (from the docs):** `--exclude-dynamic-system-prompt-sections` moves per-user dynamic parts of Claude Code's
own system prompt into the first message "to improve prompt-cache reuse". Worth a measured trial on threads.
`--agents` JSON (with tools/disallowedTools) is how a thread could get read-only sub-reviewers without plugins.

## Build waves

Each slice should take a builder about 100 steps or fewer. The reviewer model follows the rules
(Opus medium; Sonnet for prompt-only slices).

**Wave 1: prompt-only (no code risk, immediate gain)**
- W1a. ORCH_APPEND + WORKER_APPEND: pointer rule (#2), batched numbered questions + record the call (#6), read
  the log before escalating (#9), research only for new ground (#4 rule), Sonnet as the default builder (#7
  prompt part). Update the `system_prompts_stay_byte_identical` test (`app.rs:6084`) to match. S.

**Wave 2: roles (core)**
- W2a. A `Role` table in code: builder, reviewer, plan-reviewer, researcher, drift-check, docs. Each has a
  default model, effort, tools/disallowed list and a role-text constant. `spawn_thread` gains `role`; the role
  text is appended to `worker_prompt`; `TurnSpec.tools`/disallowed come from the role. Test: prompts stay
  byte-identical across turns for each role; a reviewer's command line has no Edit/Write. M.
- W2b. Role texts: builder (scope, log file, 4-line report), reviewer and plan-reviewer (read-only, ≤15 lines,
  file:line), researcher (search order, caps, note template), drift-check, docs. ORCH_APPEND: when to use each
  (#5 risky-only, #11 before review). S.
  Decide here: reviewers must write docs/review-log-*.md but W2a's reviewer has no Write/Edit (Bash only,
  which §5 rule 16 forbids for such files): allow Write for reviewers, or have the app append the log line.

**Wave 3: task files (core)**
- W3a. `.orchestrator/` layout + MCP tools `task_create`, `task_update` (Status, decisions, subtask list) and
  queue/log upkeep. Fixed templates; the app writes them, so the format can't drift. M.
- W3b. `[context]` gains "Open tasks: task-N (Status)"; the handoff prompt points to the task file; resuming
  reads the queue. Cache test: context changes only when a Status changes. S.
- W3c. `task_split` writes subtask files from a template (goal, files + line ranges, signatures, tests,
  out of scope, depends on). The app warns at spawn when two running builders' file sets overlap (#8). M.

**Wave 4: adapter**
- W4a. `adapt_project` tool + button; adapter role text; `.orchestrator/map.md` and `project.toml` schema; role
  overrides read from `project.toml` at spawn. M.
- W4b. After a resolved task whose files touch a mapped module, `[context]` nudges: "contract docs may be stale:
  <paths>; a docs-role thread can update them". S.

**Wave 5: research and plugins**
- W5a. Deep-research recipe in ORCH_APPEND (triggered only by the user), using the researcher and plan-reviewer
  roles, with caps of 6 areas, 6 researchers, 3 pages and 150 lines. S.
- W5b. Per-workspace plugins (see the plugin section): a Settings toggle per workspace that writes
  `enabledPlugins` to the workspace's `.claude/settings.local.json`. No install by the app. S–M.

Order: W1 → W2 → W3 → W4 → W5. W1 ships alone. W2a blocks W2b, W3c and W4a.

## Open questions for the user

1. **Where do task files, logs and research notes live?** Recommend `.orchestrator/` inside the workspace,
   added to `.gitignore` by the adapt step, so they survive restarts and other tools can read them. Alternative:
   the app's data dir (invisible to the repo).
2. **Contract docs: committed in the repo?** Recommend yes. The adapt step proposes paths (e.g. each module's
   README and `docs/features.md`) and the user approves before anything is written.
3. **Default builder model Sonnet medium, Opus only for planning, review, security and ambiguous work?** Recommend
   yes; `rate_thread` data will show whether it holds.
4. **Plan review: risky or cross-module tasks only?** Recommend yes (always would cost a reviewer per small fix).
   Risk words come from the adapt step and are editable.
5. **Plugins: pinned `--plugin-dir` copies the app manages (rec), or the user installs them and the app only
   toggles them per workspace?** Recommend pinned copies: no global effect, no silent updates.
6. **Which plugins?** Recommend ponytail on in development workspaces for builder threads (band off), EGM's
   pattern copied (not installed), unslop off until a UI-heavy project asks for it, and then without its remote MCP.
7. **Unanswered questions:** should the orchestrator decide and record its call after the ask_user timeout, as
   today? Recommend yes, recorded in the task file.
