# ICM evaluation: what to adopt, what to skip

Sources read in full: icm-architect README, SKILL.md, templates, core.md, scripts/links.py, index.py, quotes.py, viz.py,
references/forms.md; arXiv 2603.16021 v2 HTML, abstract through §7 (reference list 30-54 only summarised). Not read:
icm-architect references/system-map.md and bundle-from-sources.md. Code cited is as of main 40751ec.
Reading and a plan only: nothing was built or run.

## TL;DR (plain English)

The app already does most of what ICM teaches: task and subtask files from a fixed template, state in markdown, handoffs that
point at those files, per-stage gates in pipelines, and verify commands per step. ICM adds little beyond that. Three small things are worth taking.

- **Adopt: a "walk lint" on task files** (S, before reset). The app refuses nothing today when a task has no Status or a subtask has no goal, steps or tests. A cheap check at `task_create`, `task_split` and handoff time catches that.
- **Adopt: a handoff link check** (S, before reset). After a handoff is written, check that each `.orchestrator/` path and each file it names exists, and warn if not. This is ICM's "do all followed links resolve", and it is the automated form of the walk test.
- **Adopt: "Do NOT load" and a missing-input stop line in the subtask brief** (S, before reset). The subtask already lists files; add the two ICM lines to its rendering. It's text only.
- **Adopt later: a `check` result for build threads** (M, after reset). ICM's `check.md` (first line `pass` or `fail: why`) is what pipelines already do (`check.result`). Do the same for builder subtasks so the orchestrator gets a machine-readable pass or fail before a reviewer is spent.
- **Skip: renaming sections to Reads / Does / Writes / Check.** The task_split template already has all four ideas under better names. Renaming only churns files and tests.
- **Skip: numbered stage folders, per-stage AGENTS.md or CONTEXT.md files, `_shared/` layers.** Our workspaces are not linear pipelines; threads run in parallel. The paper itself says ICM is sequential by design.
- **Skip: a small-model checker on every step.** Verify commands plus a fresh Opus reviewer already gate; a third gate adds usage and one more thing to wait on.
- **Skip: the paper's token-savings numbers.** It has no measured baseline (its own limitation).

## 1. Walk test (fresh thread can resume from files alone)

- **ICM:** SKILL.md walk test, run cold. Can an agent answer "where am I, where do I go" within the entry file plus two reads? Does each contract name exact inputs, job, output, check? Is status stated from files only? No fact stored twice? Do links resolve? One contract plus inputs under about 8k tokens?
- **App today:** the design already matches. The orchestrator handoff is capped at 15 lines and ends "Read .orchestrator/queue.md and the open task files" (`src/app.rs:133`); the thread handoff is a free-form full summary (`src/app.rs:135`). Task files are written from a fixed template with State, Status, Log, Goal, Decisions, Subtasks, Steps (`src/tasks.rs:139`). A queue and log are kept by the app (`tasks.rs:303`, `:657`). Open tasks are in the cached context (`src/app/cache_tests.rs:179`).
- **Gap:** nothing checks the result. `task_create` accepts an empty status (`tasks.rs:657` prints "(not set)"), and the schema requires only `title` (`src/mcp.rs:705`). `task_split` requires `title` and `files` only (`mcp.rs:736`), so a subtask can have no goal, tests or steps. A handoff can name a path that doesn't exist, or tell the next session to rely on chat.
- **Proposal (S, Sonnet medium):**
  1. In `tasks.rs`, a pure `lint_task(&Task) -> Vec<String>` and `lint_subtask(&SubtaskFile)`: Status set once state is `open`, goal set, files non-empty, tests or a step with a verify command, declared files exist, using ICM links.py's rule: a file the subtask only reads must exist; one it may create passes if its parent folder exists (ranges in bounds for existing files). `mcp.rs` appends the warnings to the tool result (never refuses, matching `overlap_warning`, `app.rs:5340`).
  2. After `finish_handoff` (`app.rs:1325`), a `handoff_links(text, ws)` that pulls backticked or bare relative paths and `task-N` names and reports unresolved ones to the thread or log as a warning. Pure function, unit-testable with a temp dir.
  3. Full cold-agent walk (actually spawn a model) stays out: it costs a turn per handoff.
- **Risk:** low. Warnings only, no gate. False positives on path-like text; keep the match to `.orchestrator/` paths and paths that exist in the repo tree.

## 2. Stage contracts (Reads / Does / Writes / Check)

- **ICM:** each CONTEXT.md has Inputs (exact backticked paths, working versus reference, "Do NOT load"), Process (step 1: "if an input is missing or empty, stop and say which"), Outputs, and exactly one Check done by a person, script or small model.
- **App today:** the subtask template is the same contract: goal, files with line ranges, signatures, tests, out_of_scope, depends_on, steps each with acceptance and verify (`src/mcp.rs:723-738`, `tasks.rs:522`). It is stricter than ICM (line ranges, exact signatures, a verify command that must exit 0, `plan_exec.rs:253`). `out_of_scope` is the "Do NOT load" idea.
- **Gap:** only two small things are missing: the "stop and name the missing input" instruction, and an explicit Writes list (which files the builder may change, as opposed to read). Today `files` mixes read and write; the overlap warning (`app.rs:5340`) treats every file as a write, so two builders that only read the same file get a false warning.
- **Proposal:** (a) add one fixed line to the subtask rendering (`tasks.rs:522`): "If a listed file or dependency is missing, stop and say which." (S, Sonnet). (b) Optional `writes` split of `files`: M, touches the schema, `tasks.rs` parse and render, `overlap_warning`, tests. Do it only if false overlap warnings are actually seen; check `.orchestrator` logs first. Skip renaming sections.
- **Risk:** (a) none. (b) changes the file format; old task files must still parse (default writes = files).

## 3. Per-step check gate

- **ICM:** every step ends at one check; a non-human check writes `check.md` whose first line is `pass` or `fail: <why>`, and a fail stops the run.
- **App today:** pipelines have it: `gate` user / check / auto, passing only when `check.result` is exactly `pass`, with a gate floor that can only tighten (`docs/content-pipeline-protocol.md:56,110`, `src/pipeline.rs:492,536`). Local-executor plans run their read-only verify commands in the app and defer the rest to the reviewer (`plan_exec.rs:253`). Builders get a fresh Opus reviewer (dev-playbook §3, §5 rule 8).
- **Gap:** for ordinary builder threads (not local executors), nothing records a machine-readable result. The orchestrator reads free text, which costs a `read_thread` and a judgment each time.
- **Proposal (M, Opus medium, after reset):** a builder subtask finishes with a `check` file (`.orchestrator/tasks/task-N-S/check.md`, first line `pass` or `fail: why`) written by running its steps' verify commands through the existing `plan_exec::verify`. The queue line shows pass or fail. The reviewer still decides; this only saves the orchestrator a read and makes the status visible at a glance. Reuse the pipeline `check.result` parsing rather than a second format.
- **Skip the small-model check.** Another model turn per step adds usage (weekly limit is the constraint) and a third opinion we don't act on.
- **Risk:** medium. Running verify in a builder's worktree executes worktree code: keep `plan_exec`'s rule (the app runs only read-only commands; `cargo` stays deferred). So the check file would often say "deferred", which limits the value. Hence defer this until the walk lint shows whether it's wanted.

## 4. Context scoping

- **ICM:** the folder hierarchy plus an Inputs table decide what a stage loads; layers 0-2 about 1.3-1.6k tokens, a stage 2-8k. The paper gives no measured saving.
- **App today:** a thread given `subtask=` gets a file list with line ranges and out_of_scope (`mcp.rs:946`, `app.rs:5323`). Orchestrators keep a small cached prefix; threads get the full handoff (`cache_tests.rs:208`, `app.rs:133,135`). Threads run in their own worktree with their own folder.
- **Gap:** scoping is advice in the brief, not enforced, and that is right: a coding agent that cannot read a neighbouring file fails in confusing ways. Nothing measures how many tokens a thread spends reading outside its listed files.
- **Proposal:** none to enforce. Optional (S, Haiku or Sonnet): in the thread stats, count reads of paths outside the subtask's `files`, so the orchestrator can see when briefs are too thin. Only if the stream parser already sees tool paths; grep before committing to it.
- **Risk of enforcing:** high friction. Skip.

## 5. Other ICM ideas

- **Stage contracts for reviews:** built as review packets (docs/review-packet-protocol.md): a CONTEXT.md with
  Reads / Does / Writes / Check per review, and a verdict the app records.

- **Entry file under 60 lines that only routes** (AGENTS.md "Route by what just happened"): the app's queue.md and dev-playbook §5 (one screen, 17 rules) do this. Skip. Note: §5 is now 17 rules over a screen; trim only if usage requires.
- **One home per fact:** a good lint idea, but it needs fuzzy text matching. Skip.
- **Generated indexes never hand-edited:** already true for queue.md and log.md (app-written, `tasks.rs:303`).
- **Never delete when restructuring; copy, verify, then remove:** matches disk-hygiene rules already. Skip.
- **Case-folded collisions on Windows** (a rename can overwrite `context.md`): `FileRange` already compares paths case-insensitively (`tasks.rs:458`). No work.
- **Git commit after each stage:** already the workflow (one reviewed commit per builder).
- **U-shaped editing (humans edit first and last stages most):** in the paper this is anecdotal (self-reported, 33 users). Not a basis for change.
- **Token budget per contract (about 8k):** a cheap lint (S): warn when a subtask file plus its listed file ranges is much larger than a size we pick. It would help the Sonnet/local builders. Not before there's data; put in with item 1's lint as a later tweak.

## Build order (value per cost)

| # | Change | Size | Model | When |
|---|---|---|---|---|
| 1 | `lint_task` / `lint_subtask` warnings on create, split, update (`tasks.rs`, `mcp.rs`) | S | Sonnet medium | before Mon Dec 7 11:00 reset |
| 2 | `handoff_links` warning after a handoff (`app.rs:1325`) | S | Sonnet medium | before reset (needs a fresh Opus reviewer, which is the real cost) |
| 3 | "Stop and name the missing input" line in subtask rendering (`tasks.rs:522`) | S | Sonnet | bundle with 1 |
| 4 | Optional `writes` split to cut false overlap warnings | M | Opus medium | after reset, only if the warnings are seen |
| 5 | `check.md` for builder subtasks | M | Opus medium | built as a CHECK line in the builder report, not a file: docs/plan-icm-medium.md item K |
| 6 | Reads-outside-scope counter | S | Haiku/Sonnet | after reset, if the parser has the data |

Because every code change needs a fresh Opus reviewer and weekly usage is 91%, build 1+3 as one commit, and 2 as a second; if the
budget is tight, only 1+3 before the reset.

## Findings from the second read (paper §4.2-7, scripts, forms.md)

- **No call changed.** The paper has no "check gate" or "walk test"; those are SKILL.md terms. Its only gate is a human review at each stage boundary (§4.2, §5.3), so ICM gives no more support for a model check than before.
- **Refinement to item 1:** links.py treats "Inputs" paths as strict only when marked reference; others pass if the parent folder exists, because this run may create them. Our lint must do the same or it will warn on every new file a subtask creates. Folded into item 1 above.
- **Candidate 3 support:** paper §6.2 proposes a "Verify section" in each contract but says it is not implemented. We already have per-step verify, so we are ahead of the paper.
- **Considered and skipped:** quotes.py (quote-against-source and negation-in-cut checks; we don't quote sources), index.py and viz.py (queue.md is already generated; the graph needs a browser and internet), stub files so links resolve early (our subtask `depends_on` already names not-yet-built work), a closed type set and `access_tier` (no use case), and the paper's token numbers (2-8k per stage; unmeasured by its own §4.6).
- **Paper §6.3 idea:** if the same output edit recurs three runs in a row, surface it. Not implemented in the paper; the app's analogue is repeated review findings. Not a candidate now.

## What was not verified

- Nothing was run; no code was built. Nothing here is tested.
