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

### W3 fixes re-review fc370bb..cd5bb92 (4721fd0, merges f7e59d9/23862db, cd5bb92): FIX-REQUIRED, 0 HIGH, 1 MED, 1 LOW

Reviewer: Opus 5.5 (fresh, own detached worktree at cd5bb92). Read: playbook §5, previous entry, the diff.

Evidence: `cargo build` ok; `cargo test -q` 389 passed, 0 failed, 8 ignored. No live run.

Previous findings: MED-1 fixed (task_tools_are_orchestrator_only; M1 kills it). MED-2 fixed (MAX_LINE 200 in
create/update with no write on refusal; 15 tasks then "+N more in .orchestrator/queue.md"). LOW-1 fixed (no_links on
read, write, all(); mklink /J test with CREATE_NO_WINDOW, junctions removed without touching the target). LOW-2 fixed
(resume_tasks_note + test). LOW-3 fixed: the turn_context conflict (resolved in f7e59d9) keeps main's coarse
`about N%`/rough_usd mix and adds `{tasks}`; it matches main's turn_context plus the tasks line. The test sits in
cache_tests.rs and uses prompt_for_turn. 23862db was a clean merge (only release/changelog files). LOW-4, LOW-5, LOW-6 fixed.
Handoff split: THREAD_HANDOFF_PROMPT is byte-identical to the pre-W3 HANDOFF_PROMPT (bbfcf45, checked with diff);
ORCH_HANDOFF_PROMPT says at most 15 lines, only what isn't in .orchestrator/, and points to queue.md and the task files.
Both are static constants, chosen by handoff_prompt(key) on the role.

Mutations (each alone, then restored):
- M1 add task_create to the worker allow-list (mcp.rs:1139): killed (task_tools_are_orchestrator_only).
- M2 drop `{tasks}` from turn_context (app.rs:2416): killed (open_tasks_change_the_context_only_when_a_status_changes).
- M3 handoff_prompt always returns ORCH_HANDOFF_PROMPT: killed (orchestrators_get_the_small_handoff_and_threads_the_full_one).
- M4 handoff_as queues THREAD_HANDOFF_PROMPT instead of handoff_prompt(key) (app.rs:1077): SURVIVED all 110 app tests (see MED-1).
- M5 no_links never sees a link: killed (links_inside_the_folder_are_refused).
- M6 no 15-task cap in context_lines: killed (context_lists_at_most_the_cap_then_points_to_the_queue).
- M7 resume_tasks_note skips the role check: killed (an_orchestrator_resume_names_open_tasks...).

Findings:
- MED-1 src/app.rs:1077: the main handoff path (handoff_as: manual, phone and auto handoff) isn't tested for the role
  split. Only the selector is tested, plus the limit-retry text at app.rs:822 (resume_tests:131). Fix: in an existing
  handoff test, check that an orchestrator's queued handoff text equals ORCH_HANDOFF_PROMPT and a thread's equals
  THREAD_HANDOFF_PROMPT. Then confirm M4 fails.
- LOW-1 src/tasks.rs:211-214: `.orchestrator/.gitignore` isn't checked by no_links. If a repo ships it as a dangling
  link, `exists()` is false and the write follows the link, creating a file that holds `*` outside the workspace.
  Fix: no_links(root, &ignore) before the check (or symlink_metadata instead of exists()).

Not done by this review: no live run.

### W3 re-review fixes cd5bb92..605ed3a: PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

Reviewer: Opus 5.5 (fresh, diff-only, in the eff worktree at 605ed3a). Read: playbook §5, previous entry, the diff.

Evidence: `cargo build` ok; `cargo test -q` 391 passed, 0 failed, 8 ignored. No live run.

Previous findings: MED-1 fixed (resume_tests.rs:186 the_queued_handoff_text_depends_on_the_role: paused business
workspace, handoff for the orchestrator and a thread, checks the queued HANDOFF text of each and that no turn ran).
LOW-1 fixed (tasks.rs:210-224: symlink_metadata refuses any link, junctions included, before anything else is
written; otherwise create_new, so a link or file appearing between the check and the open is never followed or
overwritten: CREATE_NEW/O_EXCL fail on an existing name and AlreadyExists is treated as done. A race there is
harmless and the link source is repo content, not a concurrent attacker).

Mutations (each alone, then restored with git checkout; tree clean after):
- handoff_as queues THREAD_HANDOFF_PROMPT (app.rs:1080): killed (the_queued_handoff_text_depends_on_the_role).
- link arm disabled (`Ok(m) if false && ...`, tasks.rs:213): killed (a_broken_gitignore_link_is_refused, unwrap_err).
- whole fix reverted to the old `exists()` + `fs::write`: killed (the write fails "Access is denied" through the dir
  junction, not "is a link").

Findings:
- LOW-1 src/app/resume_tests.rs:199-200: checks distinguishing substrings, not equality with ORCH_/THREAD_HANDOFF_PROMPT
  as the previous entry asked. It kills the mutation, so optional: assert_eq against the constants would be exact.
- Note (not a finding): the test uses a directory junction (symlinks need privilege), so it can't show a real
  write-through of a dangling file symlink; the symlink_metadata check covers both. Panicked mutation runs leave
  %TEMP%\orch-tasks-link-ignore-<pid> scratch dirs (target already gone; harmless).

Not done by this review: no live run.

## 2026-12-01: release review 0.7.2-4 (Opus 5.5, fresh reviewer): PASS-WITH-NITS

- 2026-12-01 | release-review 0.7.2-4 | 59854c0 | PASS | Test-only: the queued handoff text now equals ORCH_HANDOFF_PROMPT / THREAD_HANDOFF_PROMPT exactly (plus assert_ne). Stronger than the old contains checks.
- 2026-12-01 | release-bookkeeping 0.7.2-4 | de46175+f7e59d9+4721fd0+23862db+cd5bb92+605ed3a | PASS | Manual line for the eff-w3 chain: de46175 and 4721fd0/cd5bb92 FIX-REQUIRED, fixed by 605ed3a (re-review PASS-WITH-NITS, ca01ec2). f7e59d9 merge resolution (src/app.rs turn_context: keeps the coarse mix and adds the tasks lines) checked; 23862db has no conflict hunks.
- 2026-12-01 | release-review 0.7.2-4 | f684be3+d7ff23d | PASS | Merges into main: no conflict hunks (`git show --cc` empty), f684be3 tree equals the eff-w3 tip for src/ and ui/; d7ff23d adds only the dup-reply diff.
- 2026-12-01 | release-review 0.7.2-4 | 8357b4b | PASS-WITH-NITS | Version 0.7.2-4 in Cargo.toml, installer/Cargo.toml, Cargo.lock (orchestrator) and installer/Cargo.lock (orchestrator-setup). Changelog and notes plain, no shas or names. dist/release-notes-0.7.2-4.md untracked again (dist/ is gitignored; release.ps1 and release-check.ps1 don't read it).

Ran: `cargo build` OK; `cargo test -q` 404 passed, 0 failed, 8 ignored; `node --check ui/app.js` OK.
Nits:
- LOW CHANGELOG.md:7 (and the release notes): "files with size limits or links are refused" reads oddly; meant "files over the size limit, or links, are refused". Optional wording fix.

## 2026-12-01: W2a Role table 6a5c54c (delta since 3d32f75): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW

Reviewer: Opus 5.5, fresh. Read §5 of the playbook, efficiency-design W2a, the full diff, and the call sites
(build_command, local_turn_level, thread_backend_for, configure_thread, resume_past_session, approved_effort).

Checked and fine:
- Local ladder: `build_command` takes `--tools` from `local_grant` when backend is local and ignores spec.tools;
  the role only appends to `--disallowedTools` (after the app's and the local deny rules). A role can't widen a level.
- never_local: spawn (create_thread_as), configure_thread (uses stored row.role), and every local turn
  (local_turn_level, the only local-turn site: backend is local only if row.backend == "local"). A persisted role
  survives restart (ThreadRow has struct-level #[serde(default)], so old state files load with role ""). 
  resume_past_session spawns with no role, so only the name check applies there; no bypass.
- Reviewer command line: `--tools Read,Glob,Grep,Bash` and `--disallowedTools ...,Edit,Write,NotebookEdit,MultiEdit,Agent`
  (correct Claude Code flags). Prompt = worker_prompt + fixed role block: byte-stable turn to turn.
- MCP: unknown role errors; empty/missing role = old path; explicit model/effort win; role effort still goes
  through approved_effort (max_effort cap).

Ran: `cargo build` OK; `cargo test -q` 471 passed, 0 failed, 8 ignored.
Mutations (restored from byte copies, git status clean after): M1 never_local_thread ignores the role -> a_never_local_role
fails; M2 drop the turn-time check in local_turn_level -> same test fails; M3 runner drops role deny entries ->
a_role_narrows fails; M4 thread_prompt drops the role block -> a_threads_role_persists fails; M5 reviewer/drift-check
given Edit -> read_only_roles_never_list_edit_tools fails; M6 local turns use spec.tools over the level grant ->
a_role_narrows fails. All 6 caught.

Nits:
- LOW src/mcp.rs:332: "reviewer/plan-reviewer/drift-check can't edit files" overstates it: reviewer and drift-check
  have Bash. Say "no Edit/Write tools".
- LOW src/roles.rs:44 (for W2b): reviewers must append and commit docs/review-log-*.md (playbook §3), but with
  Write/Edit denied they can only do it through Bash heredocs, which §5 rule 16 forbids for files with
  backslashes/paths. Decide in W2b: allow Write for reviewers, or have the app write the log line.
- LOW src/mcp.rs:736: an empty "effort" string isn't filtered (model is), so `effort: ""` skips the role default and
  then fails check_effort. Filter it like model.
- LOW src/mcp.rs:736-739: a role's model/effort replace the user's thread_model/thread_effort settings (e.g. a user
  who set thread_effort "low" gets medium). Per design, but worth a line in the W2b ORCH_APPEND text.

Not done by this review: no live run (no real claude.exe), so the --tools/--disallowedTools behaviour in the CLI
itself is read, not run.

## 2026-12-01: W2a LOW fixes f6c7851 + W3c task_split 0db80ab (delta since 3d42568): FIX-REQUIRED, 0 HIGH, 1 MED, 4 LOW

Reviewer: Opus 5.5, fresh. Read: full diff of both commits; playbook §5; efficiency-design W3c/#7/#8; local-ai-design §5.3.

Checked OK:
- f6c7851: all four earlier LOWs addressed. roles::pick precedence explicit > user setting (not ""/"default") >
  role default; no role = None (create_thread_as applies the user setting as before); blank effort filtered. Unit test covers it.
- task_split is orchestrator-only: listed only in thread_tools() (orchestrator keys) and handle() refuses it for
  workers; cut_tests asserts a worker gets an error and doesn't see it.
- Confinement: subtask files go through confined() + no_links() (write/prepare, load_subtask); names are built from
  parsed u32s only (parse_sub_name rejects "../1-1", 0, junk). Declared paths (FileRange::parse) reject empty,
  absolute, rooted, drive-relative "C:x", UNC and any ".." component; they're only compared, never opened.
- Numbering: under tasks::LOCK, skips any existing task-N-S.md (incl. unparseable), so no overwrite in-process.
- The overlap warning is computed after the thread is started and returns Option: it can't block a spawn.
  check_subtask runs before create_thread_as, so a bad subtask leaves no half-made thread.
- Template has every W3c + §5.3 field; hostile "## " lines in goal/lists can't add a section (round-trip test).
- Dup code: the refactor removes the Task/Subtask step and list duplication (render_steps, parse_step_line, normalize_*).

Ran: `cargo test -q` 476 passed, 0 failed, 8 ignored.
Mutations (restored with `git checkout -- src`, status clean after): M1 drop `!r.resolved` -> overlapping_builder fails;
M3 drop FileRange::parse component check -> declared_files fails; M4 disable the "skip existing number" loop ->
split_writes fails; M5 drop the builder-role check -> overlapping_builder fails; M2 (own) drop
`r.workspace == me.workspace` -> NO test fails (survives).

Findings:
- MED src/app.rs:4603 (test src/app.rs:6870): the workspace-isolation guard of overlap_warning has no test; removing
  it passes every test, and then another workspace's thread names, subtask ids and file paths would appear in this
  orchestrator's spawn result. Add a second workspace with an overlapping unresolved builder to the test and check
  no warning (mutation M2 must then fail).
- LOW src/mcp.rs:758-760: check_subtask runs after approved_effort, which may ask the user to approve a high effort;
  a mistyped subtask then fails after the user answered. Validate subtask before approved_effort.
- LOW src/mcp.rs:757 (f6c7851): with a role, the user's own thread_effort setting now goes through approved_effort, so
  a user who set thread_effort above max_effort gets an approval prompt for their own setting (no role: no prompt).
  Apply the cap only to explicit/role effort, or accept and note it.
- LOW src/tasks.rs:581/588: number probing uses exists() (false for a dangling link) and files are written one by one
  before the parent is saved; a write refused mid-batch leaves earlier task-N-S.md files orphaned (not on the parent's
  list). Use symlink_metadata for the probe and validate all paths before writing any.
- LOW src/tasks.rs:602: dedup() only drops adjacent duplicates, by raw path: "src/a.rs:1-5, src/b.rs, src/a.rs:90"
  lists src/a.rs twice in the warning. Dedup by key() with a set.

MCP-level test of the spawn_thread subtask wiring: the error path is cheap and should be added with the MED fix:
call(orch, "spawn_thread", {name, task, subtask: "task-9-9"}) fails in check_subtask before any thread is created
(no CLI, no window). The success path (warning text in the result) needs send_to_thread to start a turn, so it isn't
cheap until the test app is back; the app-level test covers the warning logic.

Not done: no live run; the spawn_thread subtask branch is read, not run.

## 2026-12-01: W3c review fixes 8bb84c5 (diff-only since 58754fa): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Reviewer: Opus 5.5, fresh. Read: `git diff 58754fa 8bb84c5`, playbook §5, the findings above.

All five findings fixed:
- MED app.rs:4603 workspace filter: test now adds ws2 with an unresolved builder x1 on src/a.rs and expects no warning.
  Mutation M2 (drop `r.workspace == me.workspace`) -> overlapping_builder_file_sets_warn_at_spawn FAILS (app.rs:6897). Killed.
- LOW subtask: check_subtask now runs before role lookup and approved_effort (mcp.rs:753).
- LOW effort: only an explicit non-blank `effort` arg goes through approved_effort; explicit effort still gets the cap
  (no bypass). User setting / role default are picked without a prompt.
- LOW tasks.rs probe: symlink_metadata; new test with a broken junction. Mutation (back to exists()) -> test FAILS. Killed.
  Mid-batch refusal: written files are pushed to the parent and saved, error names them; unwritten ones aren't listed.
- LOW overlap dedupe by key with a set; new non-adjacent test. Mutation (drop `seen.insert`) -> test FAILS. Killed.

Ran: `cargo test -q` 477 passed, 0 failed, 8 ignored. Mutations restored with `git checkout -- src`; status clean.

Findings (nits, no fix required):
- LOW src/mcp.rs:762: a role's default effort now skips the cap too. Role defaults are all "medium", so it only
  matters if the user sets max_effort to "low"; then spawning with a role runs at medium with no prompt. Either run
  the role default through the cap (it never prompts at today's defaults) or note it as intended.
- LOW tests: the effort branch and split's mid-batch path are untested. Effort: cheap if the match is pulled into a
  small pure fn (explicit -> needs approval, else pick), tested without ask_user. Mid-batch: no cheap trigger on
  Windows (numbers skip existing paths, so a refusal needs a race or ACLs); reading it is enough for now.

Not done: no live run.

## Coverage reconciliation (2026-12-02, release 0.7.2-6)

The entries above use headings, which tools/release-check.ps1 does not parse. Mapped by ancestry and diff; a FIX-REQUIRED original shows the verdict of the re-review that closed it.

- 2026-12-02 | Coverage reconciliation (W2a role table) | 6a5c54c | PASS-WITH-NITS | covered by review at review-log-eff.md:135, range 3d32f75..6a5c54c
- 2026-12-02 | Coverage reconciliation (W2a LOWs + W3c task_split) | f6c7851 0db80ab | PASS-WITH-NITS | covered by review at review-log-eff.md:173 (FIX-REQUIRED), range 3d42568..0db80ab; closed at :220 (PASS-WITH-NITS, all five findings fixed)
- 2026-12-02 | Coverage reconciliation (W3c fixes) | 8bb84c5 | PASS-WITH-NITS | covered by review at review-log-eff.md:220, range 58754fa..8bb84c5
