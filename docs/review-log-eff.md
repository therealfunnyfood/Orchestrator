# Review log: efficiency

## Reviews

### W3a+W3b task files de46175 (delta since bbfcf45): FIX-REQUIRED, 0 HIGH, 2 MED, 6 LOW

Reviewer: Opus 5.5 (fresh, own detached worktree). Read: playbook §5, efficiency-design Wave 3,
local-ai-design §5.3, the full diff (src/tasks.rs, src/mcp.rs, src/app.rs, src/main.rs).

Evidence: `cargo build` ok; `cargo test -q` 377 passed, 0 failed, 8 ignored. No live run (none needed
for review; the builder didn't do one either).

Mutation check (each applied alone, tests run, file restored):
- M1 let `..` through `confined` (tasks.rs:162): killed by `paths_stay_inside_the_orchestrator_dir`.
- M2 drop the absolute/root check (tasks.rs:157): SURVIVED. Not a gap: the component loop at :160-164
  also refuses RootDir/Prefix, so the guard is doubled (see LOW-5).
- M3 no `#` stripping in `block` (tasks.rs:53): killed by `hostile_fields_cannot_break_the_template`.
- M4 `one_line` returns its input (tasks.rs:46): killed (same test).
- M5 `context_lines` lists all tasks, not open ones (tasks.rs:313): killed by both context tests.
- M6 keep backticks in verify (tasks.rs:77): killed (hostile test).
- M7 let a worker call `task_create` (mcp.rs:1139 allow list): SURVIVED, see MED-1.

Checked and fine: agent input never reaches a path (ids are u32, `confined` only gets app-built
names); hostile title/status/decisions/steps can't add sections or tasks (one_line + heading strip +
backtick swap; parse is section-scoped); tools are listed only in `thread_tools()` (orchestrator
only) and refused for other keys by the generic gate; [context] and resume note are orchestrator
turns only; system prompts unchanged (asserted); HANDOFF_PROMPT stays static. No dup or dead code found.

Findings:
- MED-1 src/mcp.rs:1138 — no test proves task_create/task_update are orchestrator-only. Removing them
  from the gate (M7: adding "task_create" to the worker list) passes every test. Fix: a test that a
  worker key's tools/list lacks both tools and tools/call task_create returns "only available to the
  orchestrator" and writes no file; mutation-check it.
- MED-2 src/tasks.rs:312-321 (and create/update) — no size limit on title/status or on the number of
  open tasks listed, yet they go into the orchestrator's [context]. one_line collapses newlines, so a
  "status" can be a whole paragraph. The codebase rule for text read every turn is a cap
  (`check_len`, mcp.rs:601). Fix: refuse title/status over ~200 chars in create/update with a
  check_len-style message, and cap the listed tasks (e.g. 15, then "+N more in queue.md").
- LOW-1 src/tasks.rs:179-185, 224-230 — if `.orchestrator` or `.orchestrator/tasks` (or a task file)
  is a symlink/junction, writes follow it out of the workspace. Agree with fixing: before writing,
  refuse when `symlink_metadata(..).file_type().is_symlink()` for `.orchestrator`, `tasks/` and the
  target file (Rust treats junctions as symlinks on Windows). LOW, not higher: file names are fixed,
  content is the app template, and the orchestrator can already write files with the same rights; it
  matters for a repo that ships a hostile `.orchestrator` link. Add a test with a junction/symlink.
- LOW-2 src/app.rs:1097-1102 — resume message naming open tasks is untested. Add one test: an
  orchestrator resume with one open task names it and queue.md; a thread resume doesn't.
- LOW-3 src/app.rs:6211 — the cache test sits in lesson_scope_tests because src/app/cache_tests.rs
  exists only on cache-fix2. Merge risk is small (pure addition at the module end; a conflict only if
  cache-fix2 also appends there). After cache-fix2 lands, move it into cache_tests.rs.
- LOW-4 src/tasks.rs:148 — a goal whose whole text is "(none)" reads back empty (round-trip break).
  Fix: render the placeholder only for an empty goal and parse it as empty only when the section has
  exactly that line and was written as a placeholder, or use a marker that block() can't produce.
- LOW-5 src/tasks.rs:157 — `is_absolute() || has_root()` is redundant with the component loop
  (M2 survives). Keep it as defence in depth, but say so in a comment, or drop it.
- LOW-6 — `.orchestrator/` isn't gitignored or documented as tracked; threads that `git status` will
  see it and may stage it. Decide (orchestrator/design): tracked, or added to .gitignore by the app.

Not done by this review: no live run; LOW-1 junction behaviour not tried on disk.
