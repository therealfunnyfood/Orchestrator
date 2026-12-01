# Local AI slice 2: capability ladder enforcement (build notes)

Design: docs/local-ai-design.md §5.1, §5.4, §7 (slots), decision 3. Branch `local-s2` (from `local-ai`).

## What it does

- `src/local_ai.rs` (new): the ladder.
  - `level_for`: model level from setting `local_levels` (unlisted = L1, L0 = refused). Then the caps:
    uncensored models (`local_uncensored`) stay at L1 until listed in `local_uncensored_ok`. L2+ needs a task file.
    A read-only turn (handoff summary) runs at L1.
  - `never_local(name)`: thread names with a part like review/reviewer/release/auth/oauth/pairing/signing/crypto/
    security/sec/mutation/vault are refused. This runs at create/configure time (error) and on every turn.
  - `grant(level, configured, allowlist)`: L1 = Read,Glob,Grep, `manual`. L2 = +Edit,Write, `acceptEdits`.
    L3 = +Bash, `acceptEdits`, `--allowedTools Bash(<prefix>:*)` for each `local_bash_allow` entry. A configured
    `manual`/`plan` is kept, because it is stricter; bypass/auto are never used.
  - `local_deny_rules()` (every level): WebSearch, WebFetch, Task, Agent, NotebookEdit, `Bash(git commit:*)`, `Bash(git push:*)`, plus config-path rules (below).
  - `check_own_worktree`: at L2+ the cwd must be a linked git worktree (`.git` is a file, `gitdir: …/worktrees/…`).
  - `writes_outside`: Edit/Write/MultiEdit/NotebookEdit outside the cwd (normalised, case-insensitive, so a sibling with
    the same prefix and `..` paths are caught).
  - `TaskSource` trait + `OpenTasks`: `crate::tasks::load(root, id)` loads (confined, no links), the file's id matches,
    and `tasks::is_open` (open or blocked). 0 = no task, even if a `task-0.md` exists. Used at the single call site in
    `App::thread_turn`.
  - `Slots`: FIFO slot queue, cap re-read on each check (setting `local_slots`). A stopped wait gives up its place.
- `runner::build_command`: for a local turn, `local_grant` (level from `TurnSpec.local_level`, worktree check at L2+)
  sets `--tools`, `--permission-mode`, `--allowedTools`, and adds `local_deny_rules()` to `--disallowedTools`. Whatever the caller
  passed for tools and mode is ignored.
- `App::approve` (approval cards), for local threads: `LOCAL_DENY_TOOLS` and writes outside the worktree are denied
  without a card. "Always allow" is never stored or used, so every off-allowlist Bash command is a card (decision 3).
- `App::thread_turn`: a local turn first waits for a slot (`wait_local_slot`). While it waits, the status reads
  `queued: local 1/1` and a notice gives its place in line. Stop works while it is queued. `all_threads_json` carries
  `local_slots {running, waiting, cap}` for the UI meter.
- Settings (window/IPC only, in `USER_ONLY_SETTINGS` and mcp.rs's protected list): `local_levels` (0-3),
  `local_uncensored`, `local_uncensored_ok`, `local_bash_allow` (plain prefixes; no shell operators or wildcards;
  never git commit/push). `request_setting_change` can't reach them (setreq SPECS is an allowlist).
- `ThreadRow.task_file` (0 = none); `spawn_thread` takes `task_file` (integer).

## Claude Code config is off limits (slice-1 re-review blocker)

A local model that could write `.claude/**` or `.mcp.json` could plant a hook or apiKeyHelper that a later cloud turn
runs with the user's credentials. Three layers:
1. CLI deny rules on every local turn: `Edit|Write|MultiEdit|NotebookEdit` × `.claude/**`, `**/.claude/**`, `.mcp.json`,
   `**/.mcp.json` (`local_deny_rules`).
2. Approval cards (`touches_config`): edits are denied without a card if any path part is `.claude`, or the file is
   `.mcp.json`. The check covers any letter case, trailing dots/spaces, `:stream` suffixes, 8.3 short names (`CLAUDE~1`),
   and `..` or absolute paths. A Bash command that mentions `.claude`, `.mcp.json` or `claude~` is denied too.
3. `ConfigGuard` in `thread_turn`: before every local turn it snapshots the `.claude` tree and `.mcp.json` (any case)
   of the cwd and the workspace root. Afterwards it puts back changed or deleted files and deletes new ones, and the
   turn fails with "the local model changed Claude Code config files; they were put back: …". An end-to-end test runs
   a hidden fake CLI that plants `.claude\settings.local.json`.
Limits: a cloud turn that runs in the same folder *during* the local turn could read a planted file before the
guard restores it (layers 1 and 2 still apply). A legitimate change to `.claude` made by another thread during a local
turn would be reverted. `~/.claude` is not snapshotted; it is outside the cwd, so edits there are denied by layer 2.
The guard reads at most 5000 files.

## Mutation check

Script: `target/mut2.py` (not committed; each mutation runs `cargo test -q -- local http_api_has_no_route`, and a hang is
killed and counted as caught). Each mutation is run against the final code (after the 2ec3386 merge), one per guard family. **14/14 caught:**
uncensored cap, slot cap, CLI deny rules for config paths, config-path case/trailing dots, guard deletes new
files, guard wired into thread_turn, build_command uses the grant, worktree check at L2+, approve: outside
worktree, approve: config, approve: no always-allow for local, thread_turn waits for a slot, USER_ONLY has
local_bash_allow, create_thread refuses never-local names.
On the code before the config fix and the merges (dba4cb1..0fd84c6), these were also caught: the task-file gate, never-local in
level_for, L0, read-only L1, never-loosen mode, allowlist only at L3, Bash allowlist chars and git push, worktree
(main tree and gitdir), writes_outside prefix, task file is a regular file. Defined in the script but not run this
round, to save usage (the reviewer runs its own): FIFO order, stopped wait leaves the queue, `..` resolution, 8.3 names, .mcp.json,
ADS, Bash config check, guard restore of changed files, guard any-case folders, guard fails the turn, runner
deny/tools/allowedTools, approve deny tools, settings Bash check and level range, configure_thread never-local.
(The old `id == 0` survivor is gone: `OpenTasks` is tested with a real `task-0.md`.)

## Not done / open

- The plan's verify commands are not yet merged into the Bash allowlist (slice 6: plan execution).
- UI for the new settings and the slot meter (slice 8). The data is exposed, but nothing renders it yet.
- `configure_thread` can't set `task_file`; only `spawn_thread` can.
- Never-local enforcement in code covers only thread names. The orchestrator prompt still has to cover the rest (§5.1).
- Not covered by an app-level test: the `msg.role() == HANDOFF` read-only flag at the call site, and the
  `row.task_file`/`OpenTasks` wiring at the call site. Both are unit-tested in `level_for`.

## Review fixes (review of 683eae4, log 6d15429): status and handoff

Done in 2e4d207:
- HIGH-1: `.git` counts as config in every spelling. It is covered by CLI deny rules (`.git`, `**/.git`, `.git/**`, `**/.git/**` for every
  edit tool), approval-card denials, and the guard's snapshot of each root's `.git` file (the end-to-end test now also rewrites `.git`).
  `check_own_worktree` requires the gitdir to be `<repo>/.git/worktrees/<name>`, outside the worktree, with a `gitdir` file
  pointing back at this folder's `.git` (that also fixes LOW-5).
- MED-1: L3 is clamped to L2 (`L3_ENABLED = false`) and the thread gets a notice. The grant code stays, unreachable.
  ConfigGuard also watches `~/.claude/settings.json` and `settings.local.json`, except in tests, where the list is empty.
- Mutations on the new guards: see "Mutation check, round 2" below.

Left for the next builder (in this order):
1. MED-2: hook scripts inside the worktree. At turn start, parse the hook commands in the cwd's and workspace's
   `.claude/settings*.json` and the user's. Treat every in-cwd file they name as config: add it to the guard's `extra` list,
   to approve (`touches_config`), and as an extra deny rule. Then test it.
2. Merge main (bdcae20). Then swap `TaskFileExists` for a `TaskSource` impl over `crate::tasks::load(root, id)` +
   `tasks::is_open` (single call site in `App::thread_turn`).
3. Tests that kill the review's surviving mutations: M1 (FIFO: any waiter takes a free slot) and M6 (approve stores
   "Always" for a local thread: assert `always_allow` stays empty after an "Always" answer).
4. Cheap LOWs: LOW-1 (hide or relabel "Always allow" on local threads' cards). LOW-4: match model names in
   `local_levels`/`local_uncensored(_ok)` case-insensitively and trimmed, and check them against `local_models`, so a
   variant spelling can't lift the uncensored cap. LOW-7: add `--strict-mcp-config` on local turns. LOW-3: call `on_wait`
   after dropping the slots lock.
5. Defence in depth (review HIGH-1 item): wherever the app or orchestrator runs git in a local worktree, use
   `-c core.fsmonitor= -c core.hooksPath=NUL`. The app itself runs no git there today. The orchestrator commits via its
   own CLI, so this belongs in the orchestrator prompt or role text.
Deferred (document only): LOW-6 (never-local by name parts only), LOW-8 (user/project `permissions.allow` and
`additionalDirectories` still apply to local turns; pin `permissions` in the local `--settings` file), LOW-9 (business
workspaces give a local thread `QUEUE_TOOLS`; make business workspaces never-local or strip those tools for local keys),
slice-1 LOW-2..4 (doc residual, PROVIDER_FLAGS list, setup.rs strip duplication).

## Mutation check, round 2 (fixes in 2e4d207 + the gitdir-shape test)
All 8 caught (`target/mut3.py`): L3 clamp, the `.git` deny rules, `.git` in `is_config_path`, the guard's `.git` file,
gitdir inside the worktree, gitdir back-pointer, gitdir shape (it survived at first; a test was added), and the guard's
user-settings files. Not mutation-tested: the app passes `user_claude_settings()`, which is empty in tests by design.

## Round 3 (builder after 10056c4)

### MED-2: files that Claude Code's settings run (hook scripts)
- `local_ai::command_files(cwd, roots, user)`: reads each root's `.claude/settings*.json` and `.mcp.json` (any case; roots =
  cwd and workspace) and the user's settings files. From the keys Claude Code runs as commands (`hooks`, `statusLine`,
  `apiKeyHelper`, `awsAuthRefresh`, `awsCredentialExport`, `otelHeadersHelper`, `mcpServers`), every word of every string
  (quotes kept, shell operators split, `CLAUDE_PROJECT_DIR` expanded in `${}`/`$`/`%%` form, set to cwd or the root) that
  resolves inside the cwd is protected. A bare word also protects `<word>.exe/.bat/.cmd/.com` in the cwd (cmd looks there
  first). Missing files count (creating one plants it). Folders are skipped. At most 500.
- Three layers, like `.claude`: CLI deny rules for every edit tool (`command_file_rules`, via `TurnSpec.local_protect`);
  approve denies an edit to one in any spelling (`touches_command_file`, trailing dots/`:stream`/case); the `ConfigGuard`
  watches them (extra list) and fails the turn when one changed.
- Limits: a file the script loads in turn (a Python import, `-m pkg`, `node dir`) is not protected. Bash is not checked
  (no local level has it while L3 is off). Settings changed during the turn are read once, at turn start (the guard puts
  settings back anyway).
- Tests: `files_that_settings_run_as_commands_count_as_config` (unit), the approve test (hook spelled `Tools\hook.py.`),
  the e2e plant test (the hidden fake CLI rewrites `tools\hook.py`; the turn fails and the file is put back), and the
  runner ladder test (deny rules from `local_protect`).
- Mutations (`target/mut4.py`, not committed; each runs `cargo test -q -- local_ai local_backend_tests a_local_turns_level`;
  files restored byte for byte): **11/11 caught**. Guard skips the files; runner drops their rules; approve skips the check;
  no `CLAUDE_PROJECT_DIR` expansion; exact-case compare; no `.exe/.bat/.cmd/.com` for bare words; `mcpServers` not read;
  quotes ignored; files outside the cwd kept; `thread_turn` passes no files; the workspace root's settings not read.
- Full `cargo test -q`: 415 passed, 0 failed, 8 ignored.

### Merges and the task source
- Merged main bdcae20 (clean; merge d061b5c, whose default message lacks the Co-Authored-By line) and local-ai 458e129
  (merge 70add91; `docs/review-log-local.md` conflict: both appended sections kept, no markers).
- `TaskFileExists` replaced by `OpenTasks` (see "What it does"). Test `only_an_open_task_file_counts`: open, blocked,
  done, cancelled, missing, a folder, a file carrying another id, not a task file, `task-0.md`. Mutations 3/3 caught
  (task 0 counts, closed task counts, id not checked).

### The review's surviving mutations (LOW-2)
- M1 (any waiter takes a free slot): `a_newcomer_never_jumps_the_line`. A slot frees while one turn waits; a newcomer
  polled once before the waiter runs must not get it. Caught.
- M6 (approve stores "Always" for a local thread): `an_always_answer_is_never_stored_for_a_local_thread` answers a real
  card with "Always allow Write": the local thread's `always_allow` stays empty, the cloud thread's gets `Write`. Caught.

### Cheap LOWs
- LOW-1: a local thread's card offers only Allow / Deny (no "Always allow"). A client that still sends "Always" gets a
  one-time allow, never stored (tested in `an_always_answer_is_never_stored_for_a_local_thread`).
- LOW-3: `Slots::acquire` calls `on_wait` after dropping the lock.
- LOW-4: `local_levels`, `local_uncensored` and `local_uncensored_ok` match model names trimmed and in any letter case
  (`same_model`, `configured_level`; two spellings in `local_levels` give the lower level). Test
  `model_names_match_in_any_case`. Not done: rejecting names that aren't in `local_models` at save time (a user may set
  a model's level before adding it; the case-insensitive match already closes the cap bypass).
- LOW-7: local turns pass `--strict-mcp-config` (only the app's own MCP server). Checked in the runner ladder test; not
  run against a real CLI (none here). The fake CLI ignores it.
- Mutations 4/4 caught: exact name match, highest of two spellings, "Always" offered on a local card, no strict MCP.

### Deferred (not done; for the next builder or a later slice)
- LOW-5 is covered by HIGH-1's own-worktree check (2e4d207).
- LOW-6: never-local matches whole name parts only (misses "codereview", "securityfix"; no "secret", "token",
  "credential", "permission", "guard", "approval", "sign").
- LOW-8: the user's and the project's `permissions.allow` and `additionalDirectories` still apply to local turns. Fix:
  pin `permissions` in the local `--settings` file.
- LOW-9: a local thread in a business workspace gets `QUEUE_TOOLS` (`run_approved`, `report_payment`). Fix: strip them
  for local keys, or make business workspaces never-local.
- Handoff item 5 (defence in depth): run git in local worktrees with `-c core.fsmonitor= -c core.hooksPath=NUL`; belongs
  in the orchestrator prompt/role text (the app runs no git there).
- MED-2 residuals: files a hook script loads in turn (imports, `-m` modules) aren't protected; Bash isn't checked for
  command files (no local level has Bash while L3 is off).
- Slice-1 LOW-2..4 (doc residual, PROVIDER_FLAGS list, setup.rs strip duplication).
- Not app-tested: the `row.task_file` -> `OpenTasks` wiring at the `thread_turn` call site (unit-tested in `level_for`).

## Round 3 fixes (review of 71c1928, log 4a2940c), fail-closed

- MED-2 (a3fe6a6): `local_ai::settings_block_l2` + `App::local_turn_level`. If any settings file Claude Code loads (the cwd's
  and the workspace's `.claude/settings*.json` and `.mcp.json`, the user's `settings*.json` and `~/.claude.json`) defines any
  command (`COMMAND_KEYS` or any `command` entry anywhere), has a `permissions.allow` entry for an edit tool, or can't be
  parsed, an L2 turn runs at L1 with a notice. No runner allowlist/denylist. Design §5.4 records the planned permanent fix
  (limited `--setting-sources` + app-owned `--settings`, also closes LOW-8). Mutations 8/8 caught (B8, the call site,
  survived at first; the e2e plant test now runs L2-eligible and checks the notice).
- MED-1 (fe31577): L2/L3 pass `--permission-mode manual` (the app's name for the CLI's ask mode; the brief said `default`,
  which is the same mode under the app's vocabulary; L1 already used `manual`). `approve` allows an in-cwd Edit/Write/MultiEdit
  with no card after the outside/config/.git/command-file checks; the CLI deny rules stay. Test covers ORCH_GUARD.PY, trailing
  dot/space, `::$DATA`, 8.3, absolute and `a/../` spellings for a hook script and `.git`. Mutations 7/7.
- LOW-1 (142981f): `ConfigGuard::restore` returns (fixed, failed); `restore_or_error` fails the turn with "could not put back: …".
  Mutations 3/3.
- LOW-2 (c442711): the guard also watches nested `.git` (file, or every file under a folder) down to `a/b/.git`, any case,
  links not followed. Deeper ones: CLI `**/.git` rules only (residual). Mutations 4/4.
- LOW-3 (79aa1e4): bare words use PATHEXT plus Windows' default list. Mutations 2/2 (one survived until a `bare_exts("")` check).
- LOW-4 (2bbd934): R1, R2, R10 killed (approve test with a thread below the root, `--x=` hook word; e2e with cwd below the
  root, planting the root's `.claude`). Mutations 5/5. The clamp doesn't make them moot: command files still matter for
  approve and for the guard on clamped L1 turns.
- Merged main db9bd9c (ef2e442). `cargo build` 0 warnings; `cargo test -q`: 460 passed, 0 failed, 8 ignored.
- Mutation script: `target/mut5.py` + `target/m5*.json` (not committed; files restored from byte copies).

Not done / residuals: no real CLI run (that `manual` mode sends every in-cwd edit to the permission prompt tool is
unit-tested via build_command args only). Managed/policy settings are not read by the clamp. The command-file
machinery (`command_files`, rules, approve check) is kept: it protects clamped L1 turns' guard and approve if settings
change mid-turn. LOW-6, LOW-8 (only the edit-tool `permissions.allow` part is covered by the clamp), LOW-9 still deferred.
