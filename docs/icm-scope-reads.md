# Out-of-scope reads by builder threads (ICM plan, item R)

**Result: close the item.** The median builder thread read nothing outside its subtask's declared files (0%), so thin
briefs aren't a visible cost in this data and an in-app counter isn't worth building yet. Decision rule from the plan:
a median out-of-scope share of 30% or more means plan better briefs or an in-app counter; below that, close.

## What was measured

`tools/savings/scope_reads.py` (tests: `tools/savings/test_scope_reads.py`) reads Claude Code transcripts, read-only:

1. finds `spawn_thread` calls carrying a `subtask` and a `task` brief;
2. matches the thread session whose first user message starts with that brief;
3. counts the thread's own `Read`/`Grep`/`Glob` calls (not sub-agents') and the size of their results (~tokens =
   characters / 4);
4. calls a path in scope when a `## Files` entry of the subtask file covers it (notes, `:lines` ranges and
   folder entries understood, copying plan W's parse rules), or it is under `.orchestrator/`. A Grep/Glob aimed at a
   folder is in scope when the folder covers or contains a declared file.

    python -I tools/savings/scope_reads.py PROJECTS_DIR WORKSPACE_ROOT [--days N] [--json]

## The run (2026-12-12, this repo's orchestrator workspace, all transcripts available)

| subtask | declared files | in-scope calls | out-of-scope calls | in ~tokens | out ~tokens | out share |
|---|---|---|---|---|---|---|
| task-13-1 | 17 | 5 | 0 | 17548 | 0 | 0% |
| task-13-2 | 5 | 1 | 0 | 441 | 0 | 0% |
| task-13-3 | 19 | 12 | 0 | 22953 | 0 | 0% |
| task-13-4 (thread 1) | 16 | 1 | 0 | 2302 | 0 | 0% |
| task-13-4 (thread 2) | 16 | 9 | 0 | 10720 | 0 | 0% |
| task-15-1 | 11 | 18 | 30 | 6245 | 6773 | 52% |
| task-15-3 | 7 | 1 | 0 | 218 | 0 | 0% |
| task-15-4 | 10 | 1 | 0 | 93 | 0 | 0% |
| task-15-6 | 11 | 3 | 0 | 1372 | 0 | 0% |
| task-15-7 | 17 | 4 | 0 | 14699 | 0 | 0% |
| task-15-8 | 8 | 1 | 0 | 2020 | 0 | 0% |

11 threads; median out-of-scope share **0%**, pooled **8%**, median out-of-scope ~tokens 0.

## Reading it

- Only task-15-1 strays: it read tests and neighbours (`share/*_tests.rs`, `api/auth.rs`, `ui/app.js`) that its
  file list didn't name. One thread in eleven.
- The sample is small, and the threads make few Read/Grep/Glob calls (many do their searching through shell
  commands, which this script doesn't see). So "0%" says the declared lists were enough for the file reads that were
  made, not that no thread explored.
- A thread is judged against the subtask file as it is now; a list edited after the spawn would skew a row.
- Absolute paths are made relative with the workspace root, the spawn `cwd` and the paths named in the brief
  (worktrees); a worktree not named in the brief would count as out of scope.

Re-run it after more subtask spawns accumulate; reopen the item only if the median reaches 30%.
