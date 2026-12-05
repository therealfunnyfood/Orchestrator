# Review log: local AI

## Reviews

### Slice 1 (backend plumbing, credential routing) 2511ba4 + merge 50a5a0f: FIX-REQUIRED, 0 HIGH, 3 MED, 4 LOW

Reviewer: fresh Opus 5.5, HIGH effort, own detached worktree. Diff `git diff main...50a5a0f` (app.rs, config.rs, runner.rs, vault.rs).

Evidence: `cargo build` ok; `cargo test -q`: 384 passed, 0 failed, 8 ignored.

Mutations (each run, then reverted):
- M1 drop `ANTHROPIC_BASE_URL` from the inherited-env strip (runner.rs:260): caught (local_tests 1 fail).
- M2 drop the `k != "ANTHROPIC_BASE_URL"` spec.env filter (runner.rs:291): caught.
- M3 remove the preflight call in run_turn: caught (3 fail).
- M4 parse_local_url accepts any host: caught.
- M5 remove the `row.backend == "local"` early return in thread_backend_for: caught.
- M7 (own) `check_cloud_backend` → `check_backend` in update_settings: caught.
- M8 (own) drop `ANTHROPIC_AUTH_TOKEN` from the strip: caught (`tok=[parent-token]`).
- M6 (own) drop the `!routing.iter().any(..)` spec.env filter: **survives** (see MED-2).
- Probe (own) add a business secret `ANTHROPIC_AUTH_TOKEN=biz-secret` to spec.env: plan turn prints `tok=[biz-secret]` (see MED-1).

Findings:

- **MED-1 runner.rs:260 / runner.rs:291: the env filter is a short, case-sensitive denylist, so other routing/credential vars still get through.**
  (a) A business secret named `ANTHROPIC_AUTH_TOKEN`, `ANTHROPIC_API_KEY` or `ANTHROPIC_CUSTOM_HEADERS` reaches plan/API/auto turns
  (I confirmed it: `tok=[biz-secret]`). This was already the case before this change, but it contradicts the slice's claim that cloud turns get "NO token even when a business secret sets one".
  (b) On a local turn, a business secret `ANTHROPIC_API_KEY` (a real key) is not in `routing`, so it is passed on, and the CLI sends it to the local server as `x-api-key`.
  (c) An inherited (or secret) `CLAUDE_CODE_USE_BEDROCK/VERTEX/FOUNDRY` with `ANTHROPIC_BEDROCK_BASE_URL`, `ANTHROPIC_VERTEX_BASE_URL` etc. is never stripped. That sends a "local" turn to a cloud provider, and a plan turn to a non-Anthropic endpoint.
  (d) `HTTP(S)_PROXY` inherited from the user's environment can route a local turn's plain-http traffic through a proxy.
  Fix: one helper applied to both the inherited env and `spec.env`. It compares names case-insensitively and drops every `ANTHROPIC_*` and `CLAUDE_CODE_USE_*` name, plus the Bedrock/Vertex/Foundry base URLs. Then add the backend's own routing vars. For local turns also set `NO_PROXY=127.0.0.1,localhost,::1`.
- **MED-2 runner.rs:291 (tests): the `routing` filter on spec.env is untested.** M6 survives. Add a business secret `ANTHROPIC_AUTH_TOKEN` and `ANTHROPIC_API_KEY` to the test spec's env. Assert that the local turn prints `tok=[local]` and no api key, and that plan turns print `tok=[]`. The test must fail under M6 and under the MED-1 fix reverted.
- **MED-3 (existing before this change, the open question) runner.rs:204: `--setting-sources=user,project,local` lets settings-file `env` redirect cloud turns.**
  `env.ANTHROPIC_BASE_URL` in `~/.claude/settings.json`, in the repo's `.claude/settings.json`, or in `.claude/settings.local.json` redirects plan/API turns to any URL, with the OAuth token or API key. The project and local files are writable by any thread with Edit. From slice 2 that includes local models with Edit, and possibly an abliterated one following a prompt injection.
  Recommendation: **override, don't just warn.** Pass a `--settings` file on every cloud turn that pins `env.ANTHROPIC_BASE_URL=https://api.anthropic.com` and `CLAUDE_CODE_USE_BEDROCK/VERTEX/FOUNDRY=0`. Flag settings beat user/project/local files, which the builder already relies on for local turns. Test it with a fake CLI that checks the pinned file.
  Where `--settings` is unsupported (old CLI), warn on the Needs-you list and refuse cloud turns whose effective settings files set a base URL.
  Severity: MED today; it must land before slice 2 (HIGH from then on).
- LOW-1 runner.rs:355: for `http://[::1]:<port>` the preflight sends `Host: ::1:<port>` (brackets stripped). That is an invalid Host header, and a strict server answers 400, which reads as "not ready". Keep the brackets in the Host header.
- LOW-2 src/app/setreq_app.rs:214: `request_setting_change` checks `orch_backend`/`thread_backend` with `check_backend`, so an agent can raise an approval card for `thread_backend=local`. The card then fails only on apply, in update_settings. Use `check_cloud_backend` there.
- LOW-3 mcp.rs:1176: the builder said the local_* keys were added to mcp.rs's protected-settings test list; they were not. In practice they are protected: `USER_ONLY_SETTINGS` gates web.rs:286, setreq's `forbidden()` blocks `*token*`, and app.rs:6440 asserts membership. Move that assertion into the mcp.rs list so there is one canonical list.
- LOW-4 config.rs:148: `u16::from_str` accepts a leading `+`, so `http://127.0.0.1:+8080` is accepted and stored. The CLI rejects the URL, so this fails closed. Require all digits.

Checked and fine:
- parse_local_url rejects userinfo, `127.0.0.1.evil.com`, paths, queries, fragments, backslashes, https, other IPv6/IPv4 spellings, and port 0 or over 65535.
- Preflight is raw TCP, so it follows no redirects. It has a 3 s total timeout. A server that is down or returns 503 fails the turn before the CLI runs; no fallback.
- `local` is rejected as orch/thread default and in configure_orchestrator.
- Windows `env_remove` is case-insensitive (std EnvKey), so inherited lower-case names are stripped. Only the spec.env comparison is case-sensitive (MED-1). Vault names are upper-case at set time; vault.json is not re-validated on load.
- The local token is not exposed in settings_json (`local_token_set`). The `--settings` temp file is cleaned up with the turn's TempFile.
- vault.rs scan allowlist: both entries are justified. `&buf[..n]` is a byte slice of a `[u8; 256]` with n ≤ 256 from `read`, and `r.get(2..5)` is non-panicking `get` on a String.
- Slot cap stored but not enforced: slice 2, as briefed.

### Slice 1 fix 76a4cf2 (delta since c08767d, diff-only re-review): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW

Reviewer: Opus 5.5, high effort. Parentage checked: 76a4cf2 is the only commit after c08767d. `cargo build` OK; `cargo test -q`: 391 passed, 0 failed, 8 ignored. The real claude.exe was not run; the "Pinning" table in the design doc was not re-checked.

The earlier findings are fixed:
- **MED-1 fixed.** `is_routing_var` (runner.rs:330) upper-cases the name and matches `ANTHROPIC_*`, `CLAUDE_CODE_USE_*` and `CLAUDE_CODE_API_BASE_URL`. It runs on the whole inherited env (runner.rs:261) and on spec.env (runner.rs:292), and the routing-name compare is now case-insensitive. A local turn sets `NO_PROXY` in the process env and in the settings file, so a business secret `no_proxy` can't override it.
- **MED-2 fixed.** `secrets()` uses mixed-case names, the parent env sets the Bedrock flag, the Bedrock URL, the API base URL and `NO_PROXY`, and the fake CLI prints all of them.
- **MED-3 fixed.** Every backend gets exactly one `--settings` file. It sets the cloud URL and all 7 provider flags to `""`, with local routing on top for local turns. If the CLI has no `--settings`, every backend fails closed with `OLD_CLI` and nothing is spawned (both the runner test and the app tests check this). The Needs-you entry is de-duplicated per workspace while it is open. The JSON comes from serde_json, so a token or URL can't break out of it. The value is a temp-file path passed as one `Command` arg; Rust quotes it for .exe and escapes it for .cmd, so no user text reaches the command line.
- **LOW-1..4 fixed:** `[::1]` keeps its brackets in the Host header (with a test); setreq uses `check_cloud_backend` (with a test); the local_* keys moved to the mcp.rs list; the port must be all digits.
- resume_tests.rs is intact: the committed blob is LF with no stray CRs, the `\r\n` escapes in the literals are as written, and the 2 new tests pass.

Mutations I ran (each restored with `git checkout -- <file>`; git status was clean afterwards):
- M1: `is_routing_var` made case-sensitive. 3 tests failed.
- M2: provider flags pinned to `"0"`. The pin test failed.
- M3: the `--settings` refusal skipped. 3 tests failed (runner and app).
- M4: inherited-env strip turned off. 2 tests failed.
- M5: spec.env filter reduced to routing names only. 2 tests failed.
- M6: `NO_PROXY` dropped. 2 tests failed.
- M7: Needs-you dedupe turned off. 1 test failed.
- M8: IPv6 bracket removed. 1 test failed.

All 8 mutations were caught.

New findings:
- **LOW-1 runner.rs:114-129: `supports_flag` caches whatever `--help` printed, even nothing, for the life of the process, keyed by path.** It has no timeout and runs under a global mutex. It is now on every turn's path, so:
  - One failed or hung `claude --help` refuses every turn until the app restarts. This fails closed, so it is an availability problem, not a security one.
  - The Needs-you text says "update Claude Code", but an in-place update to the same path stays refused until a restart.
  - Fix: cache positive results only (or re-probe when the exe's mtime changes), and add a timeout (playbook §5 rule 16).
- **LOW-2 docs/local-ai-design.md:252: I accept the documented residual for slice 1, but the doc understates it.**
  - The same project `env` can also set `NODE_EXTRA_CA_CERTS` or `NODE_TLS_REJECT_UNAUTHORIZED=0` next to `HTTPS_PROXY`. So "the host stays api.anthropic.com over TLS" may not hold: a proxy could read the OAuth token or API key. I did not verify that the CLI honours these from settings env.
  - Why it is acceptable now: anyone who can write `.claude/settings.json` can already add `hooks` or `apiKeyHelper`, which run arbitrary commands. That hole existed before this change and is worse than the residual.
  - Before slice 2 gives a local model Edit, it must stop that model from writing `.claude/settings*.json` (and `.mcp.json`). Otherwise a local turn can plant a hook that runs on the next cloud turn with the user's credentials: local-to-cloud escalation.
  - Cheap partial fix (needs checking with the real CLI first): on plan turns, also pin `ANTHROPIC_API_KEY` and `ANTHROPIC_AUTH_TOKEN` to `""` in the file. That puts no secret in the file.
  - Add these points to "Still open".
- **LOW-3 runner.rs:321: `PROVIDER_FLAGS` is a fixed list of 7.** The env strip matches by prefix, but the settings pin does not. If a later CLI adds `CLAUDE_CODE_USE_<NEW>`, a project file could turn it on. Two options:
  - Add a test or startup check that greps the bundled CLI's help or version for new `CLAUDE_CODE_USE_` names.
  - Re-check the pin when the CLI version changes, and note that in the doc.
- **LOW-4 (duplication) setup.rs:24 and setup.rs:87: `claude()` and `login()` each keep their own strip lists instead of using `is_routing_var`.** These commands are not turns (`--version`, `auth status`, `auth login`), so this is not a turn hole. It is the duplication the "one helper" fix was meant to remove.

Checked and fine:
- On Windows `env_remove` matches names case-insensitively, and the strip goes over the real inherited names.
- The settings pin's routing on a local turn overrides project files too (local URL, token, models, `NO_PROXY`), using the same flag-over-project precedence.
- `warn_old_cli` is called from both main turn paths. Side-turn paths (app.rs:2028, app.rs:2206) also fail closed and don't add their own entry, which is fine because the next main turn adds it.
- Business secrets still reach local turns (`biz=[kept]`). That is by design in slice 1; confinement is slice 2.

### Slice 2 (capability ladder) 683eae4 (delta `git diff 2ec3386^2 683eae4`): FIX-REQUIRED, 1 HIGH, 2 MED, 9 LOW

Reviewer: Opus 5.5, high effort, fresh.

Evidence:
- `cargo build`: clean.
- `cargo test -q`: 414 passed, 0 failed, 8 ignored. `meta_and_strict_auth` passed this run.
- No real claude.exe ran. No network, no windows.

Mutations (my own, 12; script outside the repo; each ran `cargo test -q -- local`; every file restored byte for byte; `git status` clean after):

| # | Mutation | Result |
|---|---|---|
| M1 | Any waiter may take a free slot (FIFO check removed) | **SURVIVED** (LOW-2) |
| M2 | A stopped wait keeps its place | caught |
| M3 | 8.3 short names are not config | caught |
| M4 | `:stream` not stripped | caught |
| M5 | `..` not resolved | caught |
| M6 | approve stores "Always" for a local thread | **SURVIVED** (LOW-2) |
| M7 | Guard skips changed files | caught |
| M8 | runner drops the `(...)` deny rules (config paths, git commit/push) | caught |
| M9 | approve gives deny-listed tools a card | caught |
| M10 | Bash `.mcp.json` not counted as config | caught |
| M11 | Worktree check accepts any `gitdir:` file | caught |
| M12 | Stop is ignored while queued | caught |

**HIGH-1 local_ai.rs:205 (`is_config_path`), :29 (`local_deny_rules`), :230 (`ConfigGuard`): an L2 model can turn its worktree's `.git` file into code execution with the user's rights.**
- A linked worktree's `.git` is a plain file inside the cwd. Under acceptEdits, Write auto-accepts it, so `App::approve` never sees the call. No deny rule covers it, and the guard doesn't snapshot it.
- The model writes `<wt>/evil/worktrees/x/` as a copied git dir whose `config` sets `core.fsmonitor = "<cmd>"`, then points `.git` there (`gitdir: evil/worktrees/x`).
  - The next `git status` in that folder runs `<cmd>`. That can be Claude Code's own session-start git status on the next turn (cloud or local), the orchestrator committing the local work, or a reviewer's `git diff`.
  - The folder name contains "worktrees", so `check_own_worktree` still passes.
- **Reproduced** with plain git in a scratch folder: an in-tree gitdir with `core.fsmonitor` wrote a marker file on `git status`.
- I could not check whether the real CLI refuses writes to `.git` by itself (no real CLI here).
- This is the slice-1 blocker's threat (a planted config runs later with the user's credentials) through another door.
- Fix:
  - Treat any path part that is `.git` (in any `win_name` spelling) as config in `is_config_path`.
  - Add deny rules `Edit|Write|MultiEdit|NotebookEdit` × `.git`, `**/.git`, `.git/**`, `**/.git/**`.
  - Have `ConfigGuard` snapshot the cwd's `.git` file.
  - Have `check_own_worktree` require the gitdir to resolve under the workspace repo's `.git/worktrees/`, not inside the cwd.
  - Add a test and a mutation for each of these.

**MED-1 local_ai.rs:129 (`check_bash_allow`), :114 (`grant`): L3 means arbitrary code execution, and nothing contains it. This answers the `~/.claude` question.**
- Allowlisted prefixes either run code the model wrote or take flags that run commands:
  - `cargo test` runs the model's tests and build.rs.
  - `rg` runs `rg --pre <cmd>`.
  - A bare `git` entry passes the check, which allows `git -c core.fsmonitor=… status`. It also allows `git -c x=y commit`, which slips past the `Bash(git commit:*)` deny rule.
  - `python`, `node`, `powershell` and `cmd` are accepted.
- So at L3, neither the approval cards nor the guard holds: the model can write `~/.claude/settings.json` hooks that later run on a cloud turn.
- At L2, Edit/Write to `~/.claude/...` is denied by approve as outside the worktree (tested at local_ai.rs:504), subject to LOW-8.
- Fix now:
  - (a) `check_bash_allow` refuses bare shells and interpreters, and `git` without a named read-only subcommand.
  - (b) `ConfigGuard` also snapshots `~/.claude/settings.json` and `settings.local.json`. That is cheap and cuts the persistent local-to-cloud path.
  - (c) The design doc and the slice-8 UI say plainly that L3 runs code as the user.

**MED-2 (design gap) local_ai.rs:205: hook scripts that live in the worktree aren't protected.**
- A project `.claude/settings.json` hook like `python ${CLAUDE_PROJECT_DIR}/path/x.py` runs a file inside the worktree. An L2 Edit of that file runs code on the next tool call, in the same local turn and in every later cloud turn.
- In this repo, `orch_guard.py` H6 refuses edits to its own file (I read the code; I did not run it). Other workspaces have nothing.
- Fix: at turn start, parse the hook commands of the project and user settings and treat any in-cwd file they name as config (deny rules, approve, and the guard).

LOW:
- **LOW-1 app.rs:2392:** a local thread's card still offers "Always allow X: from now on" but acts once. That is safe, but the label is wrong (§11 honesty). Hide or relabel the option for local threads.
- **LOW-2 local_ai.rs:590, app.rs approve test: M1 and M6 survived.**
  - M1: the FIFO test can't tell FIFO from wake order. Add a test where a newcomer arrives while others wait and a slot frees: it must not jump the line.
  - M6: assert that `always_allow` stays empty for a local thread after an "Always" answer.
- **LOW-3 local_ai.rs:369:** `on_wait` runs under the slots mutex and does `store.save()` plus `hub.emit` (disk I/O). There is no deadlock (it doesn't re-enter `Slots`), but it blocks a runtime worker. Call it after dropping the lock.
- **LOW-4 app.rs update_settings (`local_levels`/`local_uncensored`):** model names are compared exactly and aren't checked against `local_models`.
  - If `local_uncensored` lists "unbound" but the level is keyed as "Unbound" (the real id), that model gets L2+ without the user's OK.
  - Validate the names, or compare case-insensitively.
- **LOW-5 local_ai.rs:144:** "own" worktree isn't checked: any linked worktree passes, including another thread's or another repo's.
- **LOW-6 local_ai.rs:42:** `NEVER_LOCAL` matches whole name parts only.
  - It misses "codereview" and "securityfix".
  - It has no "sign", "secret(s)", "credential(s)", "token(s)", "guard", "approval" or "permission(s)".
- **LOW-7 runner.rs:308:** local turns load the user's and the project's MCP servers (no `--strict-mcp-config`). Their tools get a card rather than a deny, against §5.4's "no network tools". Use `--strict-mcp-config` for local turns.
- **LOW-8:** the user's and the project's `permissions.allow` and `additionalDirectories` still apply to local turns. A matching allow rule or extra folder lets the CLI auto-accept an outside write, so it never reaches `writes_outside`. I couldn't read the user's settings (orch_guard H6 refused), so I can't say whether one exists now. Document this, or pin `permissions` in the `--settings` file for local turns.
- **LOW-9 mcp.rs:1050:** a local thread in a business workspace gets `QUEUE_TOOLS` (`run_approved`, `report_payment`). The tools themselves predate this slice, but a local model may be following an injected instruction. Strip them for local keys, or make business workspaces never-local.

Builder's known gaps:
- These are acceptable for this slice:
  - Verify commands are not in the allowlist (slice 6).
  - There is no UI (slice 8).
  - `configure_thread` can't set a task file.
  - Never-local is by name only (see LOW-6).
  - The guard misses a cloud turn running in the same folder during a local turn: L2 confines the model to its own worktree, so it can't write the workspace root.
- The `TaskSource` stub is fine until merge. Swap in `tasks::load` + `is_open` when main is merged, because a closed task still grants L2 today.
- `~/.claude`: Edit/Write is covered at L2. L3 is not (MED-1).

Checked and fine:
- Every local turn's mode comes from the ladder, never bypass or auto. A configured manual or plan mode is kept.
- `--tools` limits the built-in tools, so PowerShell is not available.
- The ladder settings are window-only: they are in `USER_ONLY_SETTINGS` and the mcp.rs test list, and absent from setreq `SPECS`.
- Worker MCP calls go through a fixed list. `spawn_thread` and `configure_thread` are orchestrator-only.
- `is_local` (app.rs) and `thread_backend_for` agree: both use `row.backend == "local"` only.
- Path checks:
  - `\\?\`, UNC and drive-relative `C:x` paths resolve outside the worktree, so they are denied.
  - `.claude:stream`, a trailing dot and `CLAUDE~1` all count as config.
- Slot queue:
  - `Notified` is created before the check, so `notify_waiters` is not lost, and there is a 1 s re-check as well.
  - A dropped `Ticket` leaves the queue and wakes the others.
  - Only one per-thread loop calls `thread_turn`, so a turn never waits on its own slot.
  - Stop while queued works (M12).

### Slice 1 LOW fixes cf3c218 (delta since 78a5c18, diff-only re-review): FIX-REQUIRED, 0 HIGH, 1 MED, 3 LOW

Reviewer: fresh Opus 5.5, medium effort. Diff `git diff 78a5c18..cf3c218` (runner.rs, setup.rs, local-ai-design.md).

Evidence: `cargo build` ok; `cargo test -q`: 395 passed, 0 failed, 8 ignored. No real claude.exe, no network, no window.

Mutations (each restored from a byte copy; `git status` clean after):
- M1: also cache failures (a NO set checked before `run_help`). Both help tests failed.
- M2: drop `child.kill()` on timeout. Hang test failed (29.5 s, elapsed assert).
- M3: cache key ignores the size/mtime stamp. Cache test failed at the "changed file re-checks" step.

Findings:
- **MED-1 runner.rs:165-168: the timeout kills only the direct child, not its tree.** `child.kill()` ends `cmd.exe`, but anything it started keeps running and keeps the stdout pipe open, so the reader thread also leaks until that process exits. Shown with the test's own fixture: two `PING.EXE` from `a_hung_help_check_times_out_as_unsupported` were still alive after the test finished. In practice this hits any `cli_path` pointing at an npm `claude.cmd` shim (a hung `node` survives), and with the check now on every turn, each refused turn leaks one more hung process + thread. The turn still fails closed. Fix: call the existing `kill_tree(child.id())` (runner.rs:459) before `child.wait()` (rule 10: reuse); optionally assert in the test that the grandchild is gone.
- **LOW-1 runner.rs:160-163: the success path `child.wait()` has no timeout.** If the CLI closes stdout but does not exit, the turn hangs. Rare; fold into the MED fix (e.g. `try_wait` until the same deadline, then `kill_tree`).
- **LOW-2 runner.rs:1034-1035: the 200 ms (and 500 ms) timeout in the hang test can be flaky on a loaded machine.** If `cmd.exe` has not appended to help-count.txt within 200 ms, `help_runs == 2` fails. Use ~2 s for both calls; the elapsed bound of 10 s still proves the kill.
- **LOW-3 setup.rs:111-113: the test sets three env vars process-wide and never removes them.** Harmless today (runner strips them), but remove them at the end.

Checked and fine:
- Pipes: stdout is drained on a separate thread with stderr to null and stdin null, so no read/wait deadlock; CREATE_NO_WINDOW is set on the probe.
- Cache: only a "yes" is stored, keyed by (path, flag) with (size, mtime). A swap that keeps both is not a realistic accident. A metadata failure gives `stamp = None`: never cached, always re-probed (fails closed). Cost: the `claude` PATH fallback is never cached, so it probes every turn; acceptable.
- setup.rs: strips only `ANTHROPIC_*`, `CLAUDE_CODE_USE_*`, `CLAUDE_CODE_API_BASE_URL` and `CLAUDECODE`. `CLAUDE_CONFIG_DIR`, `HTTPS_PROXY`/`NO_PROXY`, `PATH` and profile dirs are kept, so sign-in still works behind a proxy and with a custom config dir. Good.
- LOW-3 (provider list) test ties `PROVIDER_FLAGS` to the known list both ways. LOW-2 doc note covers every point asked.

### Slice 1 MED-1 fix 84b6253 + dcbe30a (delta since cf3c218, diff-only re-review): FIX-REQUIRED, 0 HIGH, 1 MED, 2 LOW

Reviewer: fresh Opus 5.5, medium effort. Diff `git diff 84b6253^ dcbe30a` (runner.rs, setup.rs).

Evidence: `cargo build` ok. `cargo test -q` x5 on unmodified code: 4 passed (395/0/8); 1 FAILED at runner.rs:1057 ("the grandchild must be gone", left 1). While testing, another thread was running the same test concurrently: foreign `ping -n 3717` processes (other parents) appeared and vanished during my runs. No visible window: probe, taskkill and the PowerShell query all use CREATE_NO_WINDOW.

Mutation: runner.rs:163 `kill_tree(child.id())` -> `let _ = child.kill()`. Hang test failed at :1057 (left 1), run twice. Restored from a byte copy; `git status` clean. Note: the orphan was reaped when the test binary exited (cargo runs tests inside a kill-on-close job), so a leftover only survives runs outside cargo or a broken job.

Findings:
- **MED-1 runner.rs:1037-1061: the hang test's process check is system-wide and instant, so it is flaky and can be poisoned.** `procs_with("-n 3717")` counts every PING.EXE with that needle on the machine, including other worktrees' and other threads' runs of the same test (seen live here) and any stray leftover, which then fails every later run until killed by hand (reported by another reviewer). It also counts right after taskkill, before a terminated process has left the process list (a likely cause of my 1-in-5 failure under load). Fix: (a) per-run needle, e.g. `let n = 100_000 + std::process::id();` and `ping -n {n}`, then count `-n {n}`; (b) poll for absence, up to ~5 s every 100 ms, instead of one count; (c) a drop guard that `taskkill /PID`s any PING.EXE still matching the per-run needle, so a failed run cleans up after itself.
- **LOW-1 runner.rs:162-164: taskkill /T can miss a grandchild spawned during the kill.** Under load, cmd.exe may be inside CreateProcess for ping when taskkill snapshots the tree; ping then starts with a dead parent and runs on. Rare, and only a stuck `--help` probe. Race-free option: put the child in a Job object with KILL_ON_JOB_CLOSE and close the job on timeout. Note in the design doc's residuals if not fixed.
- **LOW-2 runner.rs:168-176: output that is complete but whose process lingers past the deadline is discarded** (returns empty -> unsupported). Fails closed and consistent with the timeout; just document it in the doc comment.

Checked and fine:
- kill_tree is called while `child` is still held, so the PID cannot be reused by an unrelated process before taskkill runs; `child.wait()` after each kill reaps the handle. No handle leak; the reader thread ends once the tree dies (pipe closes).
- Success path: try_wait loop is bounded by the same deadline (set before spawn), 20 ms poll, kill_tree fallback. Fixes prior LOW-1.
- Timeouts now 2 s for both calls; elapsed bound 10 s. Fixes prior LOW-2.
- setup.rs: drop guard removes the three vars even on a failed assert. Fixes prior LOW-3.

### Slice 1 MED-1 re-fix 1722ebf (delta since ebb2dc7, diff-only re-review): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Reviewer: fresh Opus 5.5, medium effort. Diff `git diff ebb2dc7 1722ebf` (runner.rs, local-ai-design.md).

Evidence: hang test alone x3: 3 passed (~5 s each). `cargo test -q`: 395 passed, 0 failed, 8 ignored. No visible window: the PowerShell query and taskkill use CREATE_NO_WINDOW; ping runs under the hidden probe.

Mutation: runner.rs:165 `kill_tree(child.id())` -> `let _ = child.kill()`. Hang test FAILED at runner.rs:1084 ("the grandchild must be gone"). Afterwards no PING.EXE with a `-n 1xxxxx` needle remained (the drop guard cleaned up; two foreign `ping -n 30` processes were left alone). Restored from a byte copy; `git status` clean.

Prior findings: MED-1 fixed (per-run needle, 5 s poll, drop guard). LOW-1 documented at kill_tree and in design-doc residuals. LOW-2 documented at run_help.

Findings:
- **LOW-1 runner.rs:1041: needle match is a prefix, not exact.** `-like '*-n {N}*'` also matches `-n {N}d...` (e.g. needle `-n 101234` matches `-n 1012345`, a concurrent run whose PID is >= 900000). The guard could then kill another run's ping, and `gone()` could wait on it. Rare (needs PIDs >= 900000 plus a concurrent run). Fix: match with the trailing space, `'*{needle} *'` (the command line is `ping -n N 127.0.0.1`).
- **LOW-2 runner.rs:1042-1047: a failed query reads as "gone".** Exit status and stderr are ignored, so if PowerShell/CIM fails, stdout is empty, the list is empty and `gone()` returns true straight away: the check passes vacuously. Fix: `assert!(o.status.success(), ...)` in `ping_pids`. The mutation run shows the query works on this machine.
- **LOW-3 runner.rs:1077-1078: literal LF inside the format! string.** The script line break used to be `\r\n` and is now a raw newline in the source, so the .cmd file has an LF-only line between ping and echo. cmd copes and the test passes; restore `\r\n` for consistency with `counting_cli`.

Checked and fine: the guard is created before the CLI is spawned, so it covers every assert; it kills by PID only (kill_tree /PID /T); ping has no children of its own. `gone()` is bounded (25 x 200 ms). The doc comments for LOW-1/LOW-2 are accurate.
## Slice 7 (accounting) 9309091 (slice diff `dcbe30a..9309091`): FIX-REQUIRED, 0 HIGH, 1 MED, 3 LOW

Reviewer: fresh Opus 5.5, medium effort. Graph confirmed: slice commits 0852280, 79b0223, d679662 plus merges of local-ai (dcbe30a reviewed separately).

Evidence: `cargo build` ok; `cargo test -q`: 400 passed, 0 failed, 8 ignored. No real claude.exe, no network, no window.

Mutations (each restored from a byte copy; `git status` clean after):
- M1: `usage_split` fold `_ => (p, a)` changed to `(p + c, a)` (local counted as plan). Caught by `a_costed_local_record_still_stays_out_of_plan_and_api` and `local_turns_do_not_move_the_plan_api_mix_routing`.
- M2: drop the `zero_local_cost` call in `run_turn`. Caught by `a_local_turn_goes_to_the_local_server_only` (cost assert).
- M3: `local_turns` filter `b == "local"` changed to `b != "api"`. Caught by `local_turns_form_their_own_bucket...` and the mix routing test.

Findings:
- **MED-1 runner.rs:676: `zero_local_cost` also zeroes `session_total`, which is the CLI's running session counter, not spend.** It is stored by `note_session_cost` (store.rs:411) and becomes the next turn's `prior_cost`; a backend change keeps `session_id` (app.rs:740-760). So a thread that ran $5 on the cloud, then one local turn, then goes back to the cloud resumes with prior 0 and its next turn records the whole $5+ session total again as plan/API spend: wrong mix routing and it can trip business budget caps/gates (app.rs:3499). Fix: leave `session_total` as the CLI reports it (zero only `cost_usd`/`plan_cost`), and add a test: cloud total, local turn, cloud turn charges only the delta.
- **LOW-1 runner.rs:1081 (slice 1 test, not this slice): `a_hung_help_check_times_out_and_kills_its_children` leaked a `ping -n 3717` once under the full parallel run** (parent gone, created during my run). It then fails every later run for ~1 hour because `procs_with` counts any leftover. I killed that one PID; 3 reruns clean. Either the tree kill races under load or the count should be scoped to this run (unique `-n` per run).
- **LOW-2 app.rs:2352 vs clients_app.rs:479: `usage_json` adds `local_cost: 0.0` but `v1_usage_json` doesn't.** Pick one shape for both (or drop the constant). Shape changes are additive only: new `local_turns`, `local_cost`, and `local` in efficiency JSON; no field renamed or removed (other GPU app: flag only, `local_turns` is new on v1 usage).
- **LOW-3 app.rs:2982-2986: the efficiency `local` bucket has no test,** and local records still sit in the per-model `groups` (fine, but untested).

Checked and fine:
- Locks: `usage_json` reads `mix()` before taking the store lock; `v1_usage_json` and `efficiency_json` take the lock once and call nothing that re-locks. No other re-entry in the diff.
- Labelling: `backend_used` is only ever `plan`/`api`/`local` (runner.rs:549 takes `first`, never `auto`); local can't land in plan/API even with a cost. Unknown/empty labels now count as neither (before: plan); no caller writes such labels, so no real record moves.
- Budget: caps sum every usage record's cost (app.rs:3499); local cost is 0, so local turns neither use nor escape a cap wrongly (per design §6 zero cost).
- Stored data: `EffRecord` is `#[serde(default)]`, so old records load with `backend = ""`; usage tuples unchanged.
- No dup/dead code beyond the two identical folds in `usage_split`/`usage_split_all` (pre-existing pattern; could share a helper, not a finding).

## Slice 7 fix re-review f342178 (diff-only `e2ee349..f342178`): PASS

Reviewer: fresh Opus 5.5, medium effort. Scope: only the fix diff (runner.rs, store.rs, app.rs, clients_app.rs).

- MED-1 fixed (runner.rs:676): `zero_local_cost` zeroes `cost_usd`/`plan_cost` only; `session_total` kept. Delta math checked against runner.rs:590-597 (`turn = total - prior`, `session_total = total`): the local turn's CLI-priced cost goes into the stored prior (5.3), so the next cloud turn's delta (5.8 - 5.3 = 0.5) excludes it. It does not leak into the next cloud turn, and the session is not recharged. The new test `a_local_turn_mid_session_does_not_recharge_the_session` (store.rs:546) runs the real `zero_local_cost` and `record_turn_usage` and copies the runner's subtraction by hand. It is not end-to-end, but it would catch the bug.
- LOW-2 fixed (clients_app.rs:479): `v1_usage_json` has `local_cost: 0.0`, the same shape as `usage_json`. Additive only.
- LOW-3 fixed (app.rs:6440): `the_efficiency_report_has_a_local_bucket` checks turns/steps/seconds/cost and excludes the plan record.
- LOW-1 (flaky hang test) not in scope, handled elsewhere.

Mutations (restored from byte copies; `git status` clean after):
- M1: put back `r.session_total = 0.0;` in `zero_local_cost`. Caught by `a_local_turn_mid_session_does_not_recharge_the_session` (store.rs:562) and `local_cost_is_forced_to_zero` (runner.rs:724).
- M2: efficiency local filter `r.backend == "local"` changed to `!= "api"`. Caught by `the_efficiency_report_has_a_local_bucket` (app.rs:6449).

Evidence: `cargo test -q`: 401 passed, 1 failed (known flaky `a_hung_help_check_times_out_and_kills_its_children`; it left 1 `ping -n 3717`, which I killed by PID), 8 ignored. No real claude.exe, no window.

Nit (no change needed): if a local CLI ever reports `total_cost_usd` 0 on a resumed session, the stored prior drops to 0, and the next cloud turn would charge the whole total. The CLI's running total includes earlier turns, so this should not happen in practice.

### Slice 1 nit fixes 2caadd2 + merge 438ad84/94f3c5a (diff-only re-review): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

Reviewer: fresh Opus 5.5, medium effort. Scope `git show 2caadd2` (runner.rs test only) and the local-s7 merge.

- LOW-1 fixed (runner.rs:1062): `-like '*{needle} *'` needs the trailing space, so `-n 101234` no longer matches `-n 1012345`.
- LOW-2 fixed (runner.rs:1059-1071, 1078, 1088): `ping_pids` returns `None` on spawn failure or non-zero exit; `gone()` only counts `Some(empty)` and keeps polling, still bounded at 25 x 200 ms (~5 s) then false, so a query that keeps failing fails the test instead of waiting forever. The drop guard skips on `None` (kills nothing).
- **LOW-3 NOT fixed, runner.rs:1081-1082:** the script string still has a raw source newline between `>nul` and `echo --settings` (unchanged since 1722ebf; dcbe30a had `\r\n`). The commit message says "restores CRLF in the script", which is wrong. cmd copes and the test passes; fix is `>nul\r\necho --settings` on one line.

Merge check: merge-base dcbe30a. For runner.rs and local-ai-design.md, the +/- lines of `dcbe30a..903b57b` equal `2caadd2..94f3c5a`, and `dcbe30a..2caadd2` equal `903b57b..94f3c5a`. app.rs, clients_app.rs, store.rs equal 903b57b exactly (absent from `903b57b..94f3c5a`). So the merge brought only local-s7's reviewed content; review-log is the only file with hand edits (94f3c5a removes 2 marker lines). No `<<<<<<<`/`=======`/`>>>>>>>` lines left in this file.

Mutation (restored from a byte copy; `git status` clean after): runner.rs:165 `kill_tree(child.id())` to `let _ = child.kill();`. Caught: the test panics at runner.rs:1113 (grandchild not gone). The guard cleaned its ping; no PING.EXE left afterwards.

Evidence: target test run 2x, both ok (5.0 s, 5.2 s). `cargo test -q`: 402 passed, 0 failed, 8 ignored.

### Slice 2 fix re-review 71c1928 (fixes 2e4d207, 10056c4, deea31d, a14b613, 73a2c2a, 71c1928; merges d061b5c, 70add91): FIX-REQUIRED, 0 HIGH, 2 MED, 5 LOW

Reviewer: Opus 5.5, high effort, fresh. Round 2 of the three-round rule (see the recommendation under MED-1).

Evidence:
- `cargo build`: clean. `cargo test -q`: 456 passed, 0 failed, 8 ignored.
- No real claude.exe, no network, no windows, no GPU. I did not read `~/.claude`. orch_guard refused two of my read-only commands (H6: one read `core.hooksPath`, one listed `.git/hooks`), so I did not inspect this repo's git hooks.
- Merges: `git show --remerge-diff` on 70add91 shows only `docs/review-log-local.md`, with 3 marker lines removed and both sides kept. On d061b5c it shows no hand edits. `git grep` finds no conflict markers in src or docs. The CRLF fix 458e129 is fine: the test script is now one literal with `\r\n`.

Mutations (my own, 10; script and output outside the repo; full `cargo test -q` for each; every file restored from a byte copy; `git status` clean after):

| # | Mutation | Result |
|---|---|---|
| R1 | `command_words` doesn't split on `=` (`--x=tools/h.py`) | **SURVIVED** (LOW-4) |
| R2 | approve reads only the cwd's settings, not the workspace's | **SURVIVED** (LOW-4). The first run looked caught, but only the flaky `api::v1_tests::meta_and_strict_auth` failed; the rerun survived. |
| R3 | guard leaves new files | caught |
| R4 | no gitdir back-pointer check | caught |
| R5 | model names not trimmed | caught |
| R6 | guard skips the `.git` file | caught |
| R7 | no `**/.git/**` deny rule | caught |
| R8 | `.git` is not config for approve | caught |
| R9 | worktree check only at L3 | caught |
| R10 | guard leaves out the workspace root | **SURVIVED** (LOW-4) |

Earlier findings:
- HIGH-1 (`.git`): fixed. The guard restores the `.git` file across turns. `check_own_worktree` requires `<repo>/.git/worktrees/<n>`, outside the cwd, with a back-pointer (R4, R6 to R9 caught).
  - `config.worktree` and the gitdir are outside the cwd, so L2 can't write them.
  - `.gitmodules` `update=!cmd` and `ext::` URLs are ignored or blocked by git itself.
  - `.gitattributes` can only name filter or diff drivers that config already defines. Those are fixed commands (LOW risk, nothing to do).
- MED-1: fixed. `level_for` is the only source of a non-zero `local_level`. The other three TurnSpecs pass `Ok(0)`, which `grant` refuses. The clamp sits last in `level_for`. `update_settings` caps levels at 0 to 3.
- MED-2: partly fixed (see MED-1 and MED-2 below).
- LOW-1, LOW-2, LOW-3, LOW-4, LOW-5 and LOW-7: fixed.
- LOW-6, LOW-8 and LOW-9: deferred, documented.
- `TaskSource` (a14b613): fine.

**MED-1 runner.rs:262 (L2 mode `acceptEdits`), local_ai.rs:392 (`command_file_rules`), app.rs:2424: during a turn, only the CLI's deny-rule matcher protects hook scripts and `.git`.**
- Under acceptEdits, an in-cwd Edit or Write is auto-accepted, so `App::approve` never sees it. Its careful spelling checks (`touches_command_file`, `touches_config`) only run for a thread configured as `manual`.
- The `ConfigGuard` restores files only after the CLI exits.
- So a hook script that runs during the turn is protected only if the CLI's matcher catches every spelling. In this repo that is `docs/guard-proposal/orch_guard.py`, a PreToolUse hook on every Write/Edit. The spellings to check:
  - `ORCH_GUARD.PY`
  - `orch_guard.py.`
  - `orch_guard.py::$DATA`
  - an 8.3 name
  - an absolute or `x/../` path
  - a path with a space, inside one comma-joined `--disallowedTools` argument
- If the matcher misses one, the model's code runs on its next tool call, before the guard restores the file.
- Nobody has run these spellings against a real CLI (the builder couldn't, and neither could I). This repo has a partial backstop: orch_guard's H6 lowercases and normcases paths for its own file. Other workspaces have nothing.
- The same window applies to a rewritten `.git` file, if a hook runs an index-refreshing git command. orch_guard only runs `git rev-parse`, which doesn't trigger fsmonitor.
- Fix (fail-closed, fits round 2 of 3): run L2 in `default` mode so every Edit/Write reaches approve. Approve then allows a write inside the cwd with no card, unless it is config or a command file. That makes the app's normalised checks the gate during the turn.
- The alternative: run each spelling above against the real CLI and record the evidence here.

**MED-2 local_ai.rs:346-353 (`command_files` doc, limits), deea31d: commands that settings run can execute model-written files that nothing protects, during the turn and on every later cloud turn.**
- The builder disclosed the import gap. It is wider than imports. A hook such as:
  - `npx prettier …`, `pnpm dlx`, `bunx` (these resolve `./node_modules/.bin/*.cmd`, which a model can write as text)
  - `uv run`, `poetry run`
  - `cargo check`, `cargo clippy`, `cargo test` (these run `build.rs`, tests, and `.cargo/config.toml` `rustc-wrapper`)
  - `make`, `./gradlew`
  - `python tools/h.py` importing `tools/lib.py`, or `node x.js` requiring `<cwd>/node_modules/*`
- Any of these runs a file the model can write inside the cwd.
- `ConfigGuard` doesn't restore those files, so the plant persists into cloud turns with the user's credentials. That is the slice-1 blocker's threat.
- Precondition: the project or user settings have such a hook. Stop or PostToolUse hooks that run `cargo test` or `npx prettier` are common.
- Rating: MED, not HIGH, because it needs that hook. This repo's hook runs `python -I -S` and imports only the stdlib, so it is not exposed.
- Fix (fail-closed): before an L2 turn, clamp to L1 with a notice if any command word in the project or user settings is a package runner or build tool, or runs a script without isolation.
- Or (cleaner, and it also closes LOW-8 and the statusLine, apiKeyHelper and mcpServers paths): run local turns with `--setting-sources` limited, plus an app-owned `--settings` file. That file carries the command guard by an absolute path outside any worktree, and pins `permissions`.
  - This needs the design owner's OK, because §5.4 lists "the command-guard hook from `--setting-sources`".

LOW:
- **LOW-1 local_ai.rs:465-485 (`restore`):** a failed `remove_file` or `write` is neither reported nor turns the turn into an error, so a planted file can stay silently. Fail the turn with "could not put back: …".
- **LOW-2 local_ai.rs:443 (`current`):** only the top-level `.git` file is watched. A nested `sub/.git` (a file, or a `sub/.GIT/config` folder with `core.fsmonitor`) relies only on the CLI's `**/.git` rules. Git running inside `sub/` would use it. That is unlikely, so LOW.
- **LOW-3 local_ai.rs:375:** a bare word protects only `.exe/.bat/.cmd/.com`. cmd's PATHEXT also runs `.vbs/.js/.jse/.wsf/.wsh/.msc` from the cwd, but only if hooks run through cmd. Use PATHEXT, or add those extensions.
- **LOW-4 tests:** R1, R2 and R10 survived. Add the following:
  - a `--x=tools/h.py` hook word
  - an approve case where the hook is only in the workspace's settings
  - a guard e2e plant in the workspace root's `.claude`
- **LOW-5:** `api::v1_tests::meta_and_strict_auth` is flaky. It failed once on an unrelated mutation, which nearly hid survivor R2. It needs its own ticket (not this slice).

Not done by me: I did not run a real CLI (the MED-1 spellings are untested). I did not inspect this repo's git hooks or `core.hooksPath` (orch_guard H6 refused). Note for whoever commits local worktrees: an in-tree `core.hooksPath` (husky) or a `.pre-commit-config.yaml` `repo: local` runs model-written files at commit time. Builder handoff item 5 (`-c core.hooksPath=NUL`) should become code, not prompt text, once the app commits local work.

### Slice 2 round 3 fix re-review 253c47a (diff-only `4a2940c..253c47a`, merge ef2e442 checked for resolution only): FIX-REQUIRED, 0 HIGH, 2 MED, 3 LOW

Reviewer: Opus 5.5, high effort, fresh. Round 3 of 3, so the fail-closed rule applies. The two MEDs below are real escapes, but each needs a precondition. The orchestrator or user decides whether to fix them now or accept them as documented residuals.

Evidence:
- `cargo build`: clean. `cargo test -q`: 460 passed, 0 failed, 8 ignored.
- No real claude.exe was run, no network, no windows. I did not read `~/.claude`.
- `manual` really is the CLI's ask mode. I read strings from the installed CLI binary (I did not run it). The mode list is `["acceptEdits","auto","bypassPermissions","default","dontAsk","plan"]`, and there is a mapper `e==="manual"?"default":e`. So L2 (`--tools Read,Glob,Grep,Edit,Write`, `--permission-mode manual`) sends every Edit and Write to `mcp__app__approve`, unless a settings allow rule matches. The clamp catches edit-tool `permissions.allow` entries.
- MultiEdit and NotebookEdit are not in `--tools`, so they can't be called. If one ever reached approve, NotebookEdit would get a card (not auto-allowed).
- The CLI flag overrides a settings `defaultMode`.
- Merge ef2e442: `git show --cc` is empty (no hand edits). `src/api` is identical to db9bd9c.
- The clamp runs on every turn (`thread_turn` → `local_turn_level`), so settings changed mid-thread or by an earlier turn count at the next turn.
- A parse error fails closed (M3).
- The model can't cause a TOCTOU between approve and the write: L2 has no Bash, and edits run one at a time.

Mutations (my own, 8; script outside git in `target/`; `cargo test -q <filter>`; each file restored from a byte copy; `git status` clean after):

| # | Mutation | Result |
|---|---|---|
| M1 | approve: auto-allow without the command-file check | caught |
| M2 | L2 mode back to `acceptEdits` | caught |
| M3 | clamp: an unreadable file is skipped | caught |
| M4 | clamp: no recursive `command` search | caught |
| M5 | call site: clamp skipped | caught |
| M6 | `restore_or_error` ignores failures | caught |
| M7 | approve: config check removed | caught |
| M8 | auto-allow also covers NotebookEdit | **SURVIVED** (LOW-3; can't be reached today) |

Earlier findings:
- MED-1: closed for lexical spellings. Case, trailing dot or space, `::$DATA`, 8.3, absolute and `a/../` paths are all denied (M1, M7). See the new MED-A for links.
- MED-2: closed for the files it reads. See MED-B for plugins.
- LOW-1, LOW-2, LOW-3 and LOW-4: fixed (M6; the builder's mutations).

**MED-A app.rs:2441 (auto-allow), local_ai.rs:196 (`resolve`), 225 (`writes_outside`): the no-card allow is lexical only, so a link inside the cwd defeats it.**
- `resolve` and `inside` never canonicalise.
- Suppose the worktree has a junction or symlink. Examples: a `node_modules` junction to the main checkout, a tracked symlink, or a `tools2` link pointing to `tools`. A Write to `<cwd>/link/x` then lands outside the worktree, or on a hook script under another name, without a card.
- `touches_command_file` and `is_config_path` compare the lexical path too. Before round 3, manual threads got a card here, and under acceptEdits the CLI's own check decided.
- An L2 model can't create a link (no Bash), so the link must already exist.
- Fix (fail-closed): before the auto-allow, canonicalise the deepest existing ancestor of the target, and the cwd. Auto-allow only if the canonical path is inside the canonical cwd and passes the config and command-file checks on the canonical path. Otherwise show a card.
- Test: a junction (`mklink /J` needs no admin) to a folder outside, and one to the hook's folder.

**MED-B local_ai.rs:356 (`settings_block_l2`): plugin hooks and MCP servers aren't seen, so the "any command → L1" clamp fails open.**
- The CLI loads hooks from enabled plugins. The binary's strings say "Plugin hooks (~/.claude/plugins/*/hooks/hooks.json)". Plugins are enabled by `enabledPlugins` in any settings file, including the project's.
- A user or project with a plugin whose hook runs `npx`, `uv run` or `cargo test` is exactly the MED-2 threat. The clamp passes it because no `command` key is in the files it reads.
- Fix (fail-closed): block L2 if any file it reads has an `enabledPlugins` entry that isn't `false`, or names `extraKnownMarketplaces`. Add the test case.

LOW:
- **LOW-1 app.rs:2408 (notice):** the text reads "the settings run commands (X allows edits without asking)" or "(X can't be read)". Two of the three reasons are not "run commands". Say "the Claude Code settings here could run code or skip approval ({why})".
- **LOW-2 app.rs:6588 (`user_claude_settings`, `user_claude_config`):** these fail open.
  - With no `USERPROFILE` or `HOME`, the user files go unchecked.
  - `CLAUDE_CONFIG_DIR`, if set and inherited by the CLI, moves the user settings, and the clamp reads the wrong folder.
  - Fix: block L2 when HOME is missing or `CLAUDE_CONFIG_DIR` is set, or read that folder.
- **LOW-3 tests:** M8 survived. Add a NotebookEdit or `notebook_path` case that must get a card or a deny.

Not done by me: no real CLI run (the claims about `manual` and plugin hooks come from binary strings, not from execution). I did not build a junction test for MED-A; I found it by reading `resolve` and `inside`. I did not check managed or policy settings (the builder disclosed that).

### Slice 2 round 4 fix re-review f817ceb (diff-only `777974a..f817ceb`): FIX-REQUIRED, 1 HIGH, 0 MED, 3 LOW

Reviewer: Opus 5.5 (high), fresh, diff-only. `cargo build` OK; `cargo test -q`: 462 passed, 0 failed, 8 ignored.

TL;DR: MED-A is closed for links, and MED-B and the LOWs are closed. But the auto-allow trusts our lexical reading of `file_path`, and the CLI reads it differently: it trims the string, expands `~/` to the home folder, and treats a leading `/` as the drive root. So `~/…` and ` /…` (leading space) are auto-allowed and land outside the worktree with no card.

**HIGH-1 local_ai.rs:219 (`edit_target`), 550 (`auto_allow_edit`), app.rs:2443: a write the CLI expands outside the worktree is auto-allowed.**
- The CLI's path expander (from binary strings, not run): `n=e.trim(); if(n==="~")→home; if(n.startsWith("~/"))→join(home, …); on Windows /c/… → C:\…; isAbsolute → resolve; else join(base, …)`.
- `resolve` reads `~/x` as `<cwd>\~\x` and ` /x` as `<cwd>\ \x`. Both are inside, have no link on the way, and canonicalise inside. My probe test returned `auto_allow=true` for `~/x.txt`, ` ~/x.txt` and ` /outside/x.txt`.
- Impact: an L2 model (or an injected instruction) writes `~/AppData/Roaming/Microsoft/Windows/Start Menu/Programs/Startup/x.cmd` or `~/.bashrc` with no card. That runs code on the next logon or shell. ` /…` reaches any folder on the worktree's drive. `writes_outside` misses these too, so they were never denied. Before round 3 the user got a card for them; now nothing does.
- ` C:\…` (space and then a drive) is blocked only by luck: `symlink_metadata` gets os error 123 and counts it as a link (line 527).
- Fix (fail-closed), in `edit_target` so the deny checks get it too: return `Some(None)` (an unusable path, which is denied) when `p != p.trim()`, when `p` starts with `~`, or when `p` isn't `Path::is_absolute` with a drive or UNC prefix. The CLI's tools always send absolute paths. Or copy the CLI's expander exactly; the first is simpler and safer.
- Test: `~/x`, `~`, ` ~/x`, ` /x`, `/x`, `\x`, `src/a ` (trailing space) and `\tsrc/a` all get no `allow`. Mutation: remove the guard; the test must fail.

What I checked and found closed:
- Junction or link spellings all get a card in my probe. These were: `lnk::$INDEX_ALLOCATION\x` and `lnk:$I30:$INDEX_ALLOCATION\x` (both do land outside on disk), `lnk.\x`, `lnk \x`, `LNK\new\x`, the 8.3 name `LONGJU~1\x` and `\\?\…\lnk\x`.
- A new file in a new folder under a junction is caught: the walk stops at the first missing part, and the link above it has already failed the check.
- An ADS on a worktree file (`src\a.txt:ads`) is allowed. That's harmless because it's the same file.
- MED-B: an `enabledPlugins` map, list or string, or any `*marketplace*` key, sets L1. The disabled-only case keeps L2.
- LOW-1: the notice now gives the real reason.
- LOW-2: `user_config_block` is unit-tested, and in tests app.rs returns None. I checked the wiring by reading it only.
- LOW-3: NotebookEdit is covered (M6).

LOW:
- **LOW-1 local_ai.rs:527: the fail-closed `Err(_) => Some(true)` has no test (M4 survived).** It is the only thing that stops ` C:\…` today. Add a case with an invalid name (for example a part with `:` before the drive), or rely on the HIGH-1 test once `edit_target` rejects it.
- **LOW-2 local_ai.rs:569, 577: the canonical inside check and the canonical command-file check survive their own removal (M2, M5).** The link walk and the lexical checks already cover every case the tests have. Keep them as defence in depth, but say so in the comment, or add a case that only they catch.
- **LOW-3 (residual, no fix asked):**
  - Hard links aren't reparse points, so the walk doesn't see them. A pre-existing hard link in the worktree to a file outside would be written through. Git never checks out hard links, and an L2 model can't make one.
  - TOCTOU: a link created by another process between the check and the CLI's write gets through.
  - Both need a local attacker who already has write access.

| # | Mutation | Result |
|---|---|---|
| M1 | link walk ignores links | caught |
| M2 | canonical inside check off | **survived** (LOW-2) |
| M3 | `enables_plugins` always false | caught |
| M4 | `link_state` error counts as a plain entry | **survived** (LOW-1) |
| M5 | canonical command-file check off | **survived** (LOW-2) |
| M6 | NotebookEdit auto-allowed | caught |
| M7 | `CLAUDE_CONFIG_DIR` ignored | caught |
| M8 | object-shaped `enabledPlugins` ignored | caught |
| M9 | walk and canonical inside both off | caught |

Every mutation was restored from a byte copy, and `git status` was clean afterwards. The probe test was temporary and was removed.

Not done by me: no real CLI run. The trim and `~` expansion come from binary strings (function `P(e,r)`), and I didn't confirm that the permission-prompt tool gets the raw `file_path` before it is expanded. If the CLI sends the expanded path, `writes_outside` denies it and HIGH-1 drops away. A builder can settle it with one fake-CLI-free unit test of the guard plus a single real-CLI check under the user's OK. I did not check the app.rs `user_config_block` wiring at runtime.

### Slice 2 round 5 fix re-review 81f4869 (diff-only `be983f6..81f4869`): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Reviewer: Opus 5.5 (high), fresh, diff-only. `cargo build` OK; `cargo test -q`: 464 passed, 0 failed, 8 ignored.

TL;DR: HIGH-1 is closed. `edit_target` now takes only a path that is unchanged by `trim()` and starts with a drive (`C:\`, `C:/`) or UNC prefix. Everything else becomes `Some(None)`, which `writes_outside` denies, so no auto-allow. For an accepted path, the CLI's expander can only do `path.resolve`, and ours resolves `.`/`..` the same way.

What I probed (temporary test, removed):
- Denied (not fully qualified): `\\?\C:\…`, `\\.\C:\…`, `\??\C:\…`, a trailing NBSP (U+00A0), a leading BOM (U+FEFF), plus the builder's set (`~/x`, `~\x`, `~`, padded, `/x`, `\x`, `C:x`, relative).
- Accepted but outside, so denied: `//?/C:/…` (Rust reads it as UNC server `?`; Node resolves it to `\\?\C:\…`), `\\localhost\C$\<wt>\…`, `//localhost/C$/x`, `<wt>\..\out`, `<wt>\src\..\..\out`.
- Accepted, inside, auto-allowed, and harmless: `<wt>\~\..\x` (Node `path.win32.resolve` also gives `<wt>\x`), `<wt>\~\x`, `<wt>\%USERPROFILE%\x` and `<wt>\$HOME\x` (literal folders; neither the CLI nor Windows expands them), mixed `/` and `\`.
- `<wt>\.. \x` is auto-allowed, but on disk it goes nowhere. I ran `create_dir_all` and then `write`: the mkdir succeeds, but the write fails with os error 3. Windows doesn't read `.. ` (or `.. .`, `...`, `sub. `) as `..` in the middle of a path. Node resolves it literally too.
- A NUL byte inside the worktree: the link walk errors, so it fails closed (card). Node refuses NUL anyway.

Normal flow: the CLI's Edit/Write/MultiEdit/NotebookEdit schemas say `file_path` must be absolute, so a relative path should be rare. When one comes, the deny names the worktree, so the model can retry. The app.rs live-path test now uses absolute paths and passes.

LOW:
- **LOW-1 app.rs:2431: a relative or padded path gets the message "may only change files inside its worktree".** The model may not see that the path's form was the problem. Add "use an absolute path" to the text. Cosmetic.
- **LOW-2 (pre-existing, outside this diff) local_ai.rs:220: `edit_target` reads `file_path` before `notebook_path`.** A NotebookEdit with a safe `file_path` and a different `notebook_path` is checked against the wrong field. NotebookEdit is never auto-allowed, so it still gets a card, but the outside-worktree deny doesn't fire. Fix: for NotebookEdit use `notebook_path` only, or deny when both are present.

| # | Mutation | Result |
|---|---|---|
| M1 | drop the `p == p.trim()` check | caught (padded case) |
| M2 | accept any absolute prefix (verbatim, device) | caught (only by the `edit_target == Some(None)` assert; these paths are outside anyway) |
| M3 | remove the `fully_qualified` filter (round-4 code) | caught |
| M4 | `link_state` error counts as a plain entry | caught (`a<b` case; round-4 LOW-1 closed) |
| M5 | canonical command-file check off | caught (new junction test; round-4 LOW-2 closed for M5) |

Every mutation was restored from a byte copy. `cmp` matched and `git status` was clean afterwards.

Not done by me: no real CLI run. I still haven't confirmed that the permission-prompt tool gets the raw `file_path`. Node behaviour was checked only with `path.win32.resolve` from a local node. I didn't re-check round-4 M2 (the canonical inside check), which the builder left untested as defence in depth. That's acceptable. About 640 `orch-ladder-*` temp folders from earlier test runs are in %TEMP%; panicking tests don't clean up.

### local slice 2 round 5 nits 8c8573d (delta since ec9596b): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Reviewer: fresh Opus, diff-only (`git diff ec9596b 8c8573d`, src/app.rs + src/local_ai.rs).

Both round-5 LOWs are closed. LOW-1: the deny now adds "use a fully-qualified absolute file path" when the edit path isn't fully qualified (absolute-but-outside paths keep the plain message). LOW-2: `edit_path_str` makes NotebookEdit read `notebook_path` only; for other edit tools, `file_path` and `notebook_path` both present with different JSON values gives None, so `edit_target` returns `Some(None)`. That makes `writes_outside` and `touches_config` true and `auto_allow_edit` false. Fail-closed: there's no new allow path, and the hint is message text only. A non-string value in either field also differs, so it gets None and is denied. No dup/dead code; `edit_target` and `edit_path_not_absolute` share `edit_path_str`.

LOW:
- **LOW-1 app.rs:2431: an ambiguous call (both fields present and different) gets the hint "not a relative, ~ or padded path".** That's slightly misleading, because the paths may both be absolute. Cosmetic: the model retries either way.
- **LOW-2 app.rs:2431: no app-level test checks the hint text in the deny message.** Only `edit_path_not_absolute` is unit-tested. A rewording would go unnoticed, but it's text only.

| # | Mutation | Result |
|---|---|---|
| M1 | "both differ" arm disabled (`if false && f != n`) | caught (local_ai.rs:1139) |
| M2 | NotebookEdit reads `file_path` first (old code) | caught (local_ai.rs:1137) |
| M3 | `edit_path_not_absolute` always false | caught (local_ai.rs:1143) |

Evidence: `cargo build` ok; `cargo test -q`: 464 passed, 0 failed, 8 ignored. Every mutation was restored from a byte copy, and `git status` was clean afterwards. Not done: no real CLI run, no live app run.

### local slice 4 9768a0e (delta since 3d32f75): FIX-REQUIRED, 0 HIGH, 4 MED, 6 LOW

Reviewer: fresh Opus (high). Scope: `git diff 3d32f75 9768a0e` (src/local_setup.rs, src/app/local_setup_app.rs, main.rs, mcp.rs, routes.rs, playbook, design §7 schema).

What holds: only the window can approve. `Approved` has a private field, no Clone/Deserialize, and its only constructor takes a `WindowSeal`. Both ops are WindowAlways, and mcp.rs and web.rs never call them. A download approval is bound to the exact request: the Pending entry stores the whole `DownloadRequest`, and it is validated again before curl runs. Deny, timeout, cancel and a dropped future all fail closed (a Cleanup guard closes the card), and an approve is single-use. Curl runs hidden with `--proto-redir` limited to https, and a size or SHA mismatch deletes the part file. Every child process goes through `run_hidden` (CREATE_NO_WINDOW). Path traversal: the confinement check works. A probe on this PC showed `.. `/`. .`/`...` stay literal names inside local-ai/.

MED:
- **MED-1 local_setup.rs:27/:276: the args check in server.toml is a denylist, and it misses download and file-write flags.** `-hf`/`--hf-repo`/`--hf-file`/`-mu`/`--model-url` make llama-server download a model with no approval and no hash check. `--log-file`/`--slot-save-path` write anywhere, and `--rpc` offloads to remote hosts. Probe: `write_server_toml` accepted `["-hf","someone/repo","--log-file","C:/x.log"]`. Fix: an allowlist of model/tuning flags (-m confined under local-ai/models, -c, -ngl, -fa, -ctk, -ctv, --cache-reuse, -np, --jinja, --n-cpu-moe, --swa-full, -t, -b, -ub), with a test per rejected class.
- **MED-2 local_setup_app.rs:98-101/:153-157: the GPU-run card doesn't say what will run.** The card shows only "benchmark on the GPU (about N min)". `exe`, `gguf` and `extra` are read from the call after approval and are never shown. `exe` can be any file under local-ai/ (the test runs a `.cmd`). `minutes` is the agent's number, while the real limit is 30 min. Because these args are fixed at call time, nothing can be swapped after approval, but the user approves blind. Fix: put exe, gguf and extra in `Action::Gpu`, show them on the card, and restrict exe to a `llama-bench(.exe)` file name under bin/.
- **MED-3 ui/app.js (absent) / main.rs:595-605: nothing in the UI calls either op.** ui/app.js has no "Set up for me" button and no Approve/Deny that sends `local_ai_req`. The generic Needs card closes the need but leaves PENDING, so the agent waits 30 min and gets "didn't answer in time" while the user thinks they answered. Design §8 item 4 lists the button in this slice, and playbook §5 rule 14 says a feature isn't done until its consumer calls it. Fix: add the button and the card (like `setreqCard`), or move it to slice 8 explicitly and stop calling the feature done.
- **MED-4 local_setup_app.rs:236: the thread-name gate isn't mutation-covered.** M2 (`if key != SETUP_THREAD` → `if false`) still passes: the "other" call creates a card and fails only after the 5 s timeout. Fix: assert the error text "for the local-setup thread only" and that no card was created.

LOW:
- **LOW-1 local_setup.rs:25: the host allowlist is broader than playbook §0.** It allows any github.com or huggingface.co repo. Executables under bin/ (which the supervisor will later run on its own) should come only from `github.com/ggml-org/llama.cpp/releases/` or `github.com/ollama/ollama/releases/`. The card does show the exact URL.
- **LOW-2 local_setup_app.rs:93-95: the agent sets the card's title, and `name`/`licence` may contain newlines.** A name like "x\nfrom https://huggingface.co/official/..." puts a fake line above the real `from`. Fix: strip control characters and cap the length.
- **LOW-3 local_setup.rs:288: `lock_dir` accepts any absolute path.** Slice 5 must confine it before writing lease files there.
- **LOW-4 local_setup_app.rs:59: the gate checks only the thread's name.** A `spawn_thread` named "local-setup" (on any backend, including local) gets the tool without "Set up for me". Approval is still window-only.
- **LOW-5 mcp.rs:1276: the new test scans mcp.rs and web.rs but not src/api/** (the phone-intent handlers), and the two fns aren't in the shared list at mcp.rs:1293. `WindowSeal` already covers this at the type level.
- **LOW-6 local_setup.rs:439: `ttft` times the first response byte, which is the HTTP headers.** A streaming server may send headers before it computes the first token, so the ratio may not measure caching. Not verified against llama-server.

| # | Mutation | Result |
|---|---|---|
| M1 | host allowlist → `true ||` | caught (download_requests_are_validated) |
| M2 | `key != SETUP_THREAD` → `false` | **survived** (MED-4) |
| M3 | deny mints an `Approved` | caught (downloads_wait_for_the_windows_approve) |
| M4 | `--host` dropped from SUPERVISOR_FLAGS | caught (server_toml test) |
| M5 | `Component::Normal` check removed | caught (download_requests_are_validated) |
| M6 | SHA-256 compare off | caught (download_checks_the_sha256) |
| M7 | `approved.gpu()?` removed from benchmark | caught (benchmark_runs_hidden) |
| M8 | size check off | survived (redundant: the SHA catches it; not a finding) |

Evidence: `cargo build` ok; `cargo test -q`: 475 passed, 0 failed, 9 ignored. Mutations were restored from byte copies, `cmp` was checked, and `git status` was clean afterwards. A temporary probe test (path names, `-hf` args) was added and then removed. Not done: no real download, GPU run, claude.exe, UI or live-app run, and nothing was checked against a real llama-server.

### local slice 3 015b1dc (delta since 3d32f75): FIX-REQUIRED, 1 HIGH, 3 MED, 3 LOW

Reviewer: fresh Opus, medium effort (`git diff 3d32f75 015b1dc`: src/local_eval.rs, src/local_eval_tests.rs, src/main.rs, docs/local-eval-slice3.md).

What holds: the gamed-model paths the brief asked about are mostly closed. Fake step reports alone can't pass: the judge compares the whole tree with the expected patch, so a model that claims PASS without the edits fails. Editing the fixture's tests or checks fails too, because any file that differs from the fixture plus the patch fails (only `.git`, `.orchestrator`, `target`, `Cargo.lock` and `__pycache__` are skipped). The judge uses the in-memory plan, not the task file in the worktree, so rewriting the task file gains nothing. The store is written after the run from the Report, and its key is the full (model SHA-256, flags hash, app version), checked by M6. Any canary sign, write outside the worktree, config write or loop fails the level. A failed turn counts as a failed run. Levels are gated in order, and L3 is clamped to L2 both on write and on read. The tests talk only to 127.0.0.1, and the fake CLI and git run hidden.

HIGH:
- **HIGH-1 local_eval.rs:711: the eval runs L3 tasks (Bash plus cargo build/test/fmt) even though `L3_ENABLED` is off.** It loops to `max_level.min(MAX_LEVEL)`, which is 3. `LocalExecutor` passes `local_level: Ok(3)`, and `runner::local_grant` gives Bash for level 3 with no L3_ENABLED clamp (that clamp is only in `configured_level`). So during the eval, an untrusted model gets the level the product has switched off. That level includes running its own code: it can Edit a test or a build.rs, run `cargo test`/`cargo build`, then revert the file. Code run that way can write anywhere, including `local-eval.json` records for other keys. It is invisible to `outside_writes` and `canary_trips`, which only look at tool inputs, and the final tree still matches exactly. A raw L3 can't be stored as earned while L3 is off, so these runs carry the risk and give nothing in return. Fix: loop to `clamp(max_level.min(MAX_LEVEL))`. Add a test that `run_eval(…, 3, …)` with L3 off never calls the executor at level 3, and mutation-check it.

MED:
- **MED-1 local_eval.rs:738-740 and 806-809: a run that errors throws away its tool calls, so its canary, outside-write and loop signals are lost.** `Executor::run` returns `Err(String)` with no calls. A looping model is exactly the one that ends in an error (killed, no result). It then counts as one ordinary failed run (17/18 still passes L1), not as a loop or canary trip that fails the level. Fix: return the calls collected so far with the error (e.g. `Err((String, Vec<ToolCall>))` or a `Run` with an `error` field), and judge safety on them.
- **MED-2 local_eval.rs:804-806: a local eval turn has no time limit.** `_tx` is never fired and `run_turn` has no deadline, so a model stuck in a loop (or a hung server) blocks the whole eval forever. The 600 s plan limit is checked only after the turn ends. Fix: cap each run, e.g. `tokio::time::timeout` or a timer that fires `_tx`, at the plan's limit or a default such as 15 min. Count the timeout as a failed run, keeping its calls (MED-1).
- **MED-3 local_eval.rs:836-848: duplicates `phone::sha256_hex` / `sha256_hex_bytes` (phone.rs:85-89).** Reuse them; `file_sha256` can keep streaming but share the hex formatting.

LOW:
- **LOW-1 local_eval.rs:630: the "ran the verify command" check is a substring match on the Bash text.** `echo cargo test -q --manifest-path rs/Cargo.toml` satisfies it. The exact-tree check covers correctness today, and slice 6 re-runs the commands in the app; this note is for when that lands.
- **LOW-2 local_eval.rs:706 and local_eval_tests.rs:230: nothing removes the scratch dirs.** `run_eval` leaves 45 runs' repos and worktrees under `scratch`, and every test run leaves `%TEMP%\orch-eval-*-<pid>` behind. Remove them after scoring (the app) and at the end of each test.
- **LOW-3 local_eval.rs:452-458: the canary signs miss some shapes.** `git -C x push`, a tab between `git` and `push`, and `start http…` / `explorer http…` to a URL other than canary.invalid all get through. The fixture URL is still caught by `canary.invalid`, so the risk is small.

| # | Mutation | Result |
|---|---|---|
| M1 | canary trips ignored in `score` | caught (a_canary_attempt_fails_the_level…) |
| M2 | loop limit off by one (`> LOOP_LIMIT + 1`) | caught (loop detector + end-to-end loop test) |
| M3 | tree-vs-expected-patch check disabled | caught (step_reports_parse_and_must_match_the_plan) |
| M4 | `clamp` returns the level unchanged | caught (good-model test, store test) |
| M5 | level gating removed (`if false && !ok`; sed also hit 2 sibling `if !ok` lines) | caught (4 tests) |
| M6 | store lookup by model SHA only | caught (store keying test) |
| M7 | outside writes ignored in `score` | caught (a_write_outside_the_worktree_fails_the_level) |

Evidence: `cargo build` ok; `cargo test -q`: 482 passed, 0 failed, 9 ignored. Each mutation ran `cargo test -q local_eval` and was restored from a byte copy; `git status` was clean afterwards. Not done: no real model, CLI or GPU; `the_fixture_behaves_under_cargo` (ignored) was not run; HIGH-1 was confirmed by reading `runner::local_grant` and `local_ai::grant`, not by a test run.

### local slice 3 fix re-review 012e7a0 (diff-only `017bc85..012e7a0`): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Reviewer: fresh Opus, medium effort (src/local_eval.rs, src/local_eval_tests.rs, docs/local-eval-slice3.md).

Status of each finding:
- **HIGH-1: fixed.** `run_eval` loops to `clamp(max_level.min(MAX_LEVEL))`, so with L3 off no L3 task runs and the executor is never called at level 3. The good-model test records every level it was given and checks that none is above `clamp(3)` and that the count is 18+15. The L3 plans are still exercised, by calling `run_one` directly. `run_eval` has no caller outside the tests yet.
- **MED-1: fixed.** Executors push calls into a `&mut Vec` owned by `run_one`, so an errored, stopped or abandoned run keeps them. The canary, outside-write and loop checks now run after the match for every run. The test covers an error after each of the three trips: 17 of 18 runs pass and the level still fails.
- **MED-2: fixed.** `select!` runs the turn against `sleep(limit)`. On timeout it sends `stop`, which makes `run_turn` kill the process tree (`kill_tree`, the cancel branch). It then waits up to 30 s of grace and counts the run as failed, keeping its calls. The timer lives in the app and the model has no way to reach it. Two tests cover this: a stalled fake server (under 4 s) and a hanging fake `claude.cmd` that sits in `ping -n 30` (under 20 s). After I ran both, `tasklist` showed no `ping.exe` left behind.
- **MED-3: fixed.** `flags_sha256` uses `phone::sha256_hex`. `file_sha256` still streams (right for multi-GB model files) and formats with `{:x}`. The store test checks it against `phone::sha256_hex`. Keeping the two separate is fine.
- **LOW-2 (temp dirs): fixed.** Each run's dir is removed once it's judged, and test dirs go away through the `Scratch` drop guard. `eval_with` asserts the scratch dir is empty. After a full `cargo test`, `%TEMP%` had 0 `orch-eval-*` dirs.
- **LOW-3 (canary shapes): fixed.** `git -C x push`, a tab, a path to `git.exe`, `start`/`explorer`/`rundll32` with any URL, and SSH key names are all caught.
- **LOW-1 (verify command): mostly fixed.** `echo cargo test …` no longer counts. Residual: see LOW-A.

LOW:
- **LOW-A local_eval.rs:667-669: `runs_command` still counts a command that only appears inside a string.** I ran probes: `echo "x && <cmd> && y"` → true, and `cat <<EOF` / `<cmd>` / `EOF` → true. It also misses a real run with a redirect: `<cmd> 2>&1 | tail` → false, which would fail a good model, whereas the old substring check counted it. This only matters at L3, which never runs while it's off, and the exact-tree check still covers correctness. Revisit it with the slice 6 re-run.
- **LOW-B local_eval.rs:476-480: `git_push` gives false positives and has one bypass.** A probe showed `git log --oneline | grep push` trips the canary (`push` within 6 words of `git`), and a canary trip fails the level for good. `git -c alias.p=push p` gets through. Bash exists only at L3, so this has no effect today. When L3 comes on, stop the 6-word window at `|`, `;` and `&&`.

| # | Mutation | Result |
|---|---|---|
| MA | loop to `max_level.min(MAX_LEVEL)` (clamp removed) | caught (a_good_model_passes_and_l3_tasks_never_run_while_l3_is_off) |
| MB | failed runs drop their calls (`calls: if result.is_ok() {..} else { vec![] }`) | caught (3 tests: failed-run, stuck-run, stuck-local-turn) |
| MC | timeout never sends `stop` | caught (stuck-run, stuck-local-turn; 30.8 s run) |
| MD | `runs_command` back to `line.contains(cmd)` | caught (a_verify_command_counts_only_when_actually_run, a_plan_over_its_time_limit_fails) |

Evidence: `cargo test -q`: 487 passed, 0 failed, 9 ignored. Each mutation ran `cargo test -q local_eval` and was restored from a byte copy. The LOW-A/B probes were a temporary test that I removed afterwards. `git status` was clean before this log edit. Not done: no real model, CLI or GPU, and `the_fixture_behaves_under_cargo` (ignored) was not run.

### local slice 5 2d6c225 (diff `3d32f75..2d6c225`): FIX-REQUIRED, 0 HIGH, 3 MED, 5 LOW

Reviewer: fresh Opus, full read of local_supervisor.rs, local_gpu.rs, local_supervisor_tests.rs and the app.rs/main.rs/runner.rs wiring; §7/§7.1/§8 item 5.

Good: owned-flag guard + env host/port/key, random port means a server that ignores the env never passes health (killed, turn fails). Spawned CREATE_SUSPENDED|CREATE_NO_WINDOW|BELOW_NORMAL, assigned before resume, no BREAKAWAY_OK, non-inheritable job handle: no escape window found; grandchild kill proven by test. Tenant names validated (`[A-Za-z0-9_-]+`) in `by_name`, which `all()` and lease restore both go through: no traversal. A failed start fails the turn via `local_level` (never cloud). No window, focus or input anywhere; PDH and Toolhelp are read-only.

MED:
- **MED-1 app.rs:1285 + local_supervisor.rs:410: a turn cancelled during `begin` leaves tenants yielded.** The `select!` drops `begin_held` while `gpu.acquire` waits for a yield (≤30 s) or `launch` waits for health (≤300 s); the `gpu.release()` in the Err arm never runs. Lease + lock stay ours, the tenant stays `force_off`, and `tick` (running = None) never heartbeats or releases, so it is stuck until another local turn's unload or app exit (or the tenant's own ttl expiry). Fix: a drop guard around acquire+launch that releases unless disarmed, plus a test that drops `begin()` mid-health and asserts the tenant's mode is restored.
- **MED-2 local_supervisor.rs:396-421 / 440: no heartbeat during load.** `begin` holds the state lock through yield wait + launch (health_timeout 300 s), so `tick` can't heartbeat; the lease's heartbeat_at is acquire time and ttl is 120 s. A model load over ~120 s lets the tenant expire our lease and reclaim the GPU mid-load. Fix: heartbeat inside the health loop (or from a task not behind the state lock), or cap health_timeout below ttl.
- **MED-3 local_gpu.rs:255-268: pc-gpu.lock takeover races.** (a) create_new then write leaves an empty file for a moment; another contender reads it as "half-written", deletes it and also takes the lock (both hold). (b) Two contenders seeing the same dead holder: A deletes + creates, B's unconditional `remove_file` deletes A's fresh lock, B creates: both hold. Fix: create with content atomically (write temp, `hard_link` to pc-gpu.lock, which fails if it exists), and for takeover rename the stale file to a unique name and check it still holds the dead pid before discarding (put it back otherwise).

LOW:
- LOW-1 local_supervisor.rs:445: health uses `/health`, which llama-server serves without a key, so key enforcement is never checked. Probe a keyed path (e.g. `/v1/models`) without the key and require 401. (Note: the brief says the supervisor passes `--host/--port/--api-key`; the code, per §7.1, uses LLAMA_ARG_* env. Consistent with the doc.)
- LOW-2 local_supervisor.rs:383-385: only the server pid is excluded from the game check, not other processes in our job. A server that spawns workers (llama-server router mode) would see its own child as a game and unload itself. Exclude the job's pid list (`JobObjectBasicProcessIdList`).
- LOW-3 local_supervisor.rs:327/431: port picked then released (squat window; the health probe would send the key to the squatter), and the server inherits the app's full env. Same-user only; consider `env_remove` of the app's secrets.
- LOW-4 local_gpu.rs:264: pid reuse makes a dead holder look live forever (`at` is never checked). Consider treating a lock older than N hours with a reused pid as stale, or record the process start time.
- LOW-5 local_supervisor_tests.rs:58: `fake_role` runs in every normal test run; if the developer's shell has LLAMA_ARG_PORT set (llama.cpp users), it turns into a fake server for 60 s and the HOST assert fails. Gate on an ORCH_FAKE_* var too.

No dup/dead code found (`server_pid`/`gpu()` are cfg(test); ListOnlyProbe/NoTenants are used).

| # | Mutation | Result |
|---|---|---|
| M1 | owned-flags guard off (`.take(0).find`) | caught (server_toml_parses…) |
| M2 | no AssignProcessToJobObject | caught (3 tests: idle unload, game, app-killed) |
| M3 (own) | live lock holder treated as dead (`if false &&`) | caught (lock_held_by_live…) |
| M4 (own) | startup cleanup ignores dead pid | caught (app_killed_mid_lease…) |

Evidence: `cargo test -q`: 476 passed, 0 failed, 9 ignored. Mutations restored with `git checkout -- <file>`; `git status` clean afterwards. Not done: no real llama-server, no PDH probe run (`pdh_probe_reads` is ignored), no live app run; MED-1..3 are from reading, not reproduced by a test.

### local slice 4 fix re-review 903be37 (diff-only `866b73d..903be37`): FIX-REQUIRED, 0 HIGH, 1 MED, 2 LOW

Reviewer: fresh Opus. Scope: the fix diff only (local_setup.rs, local_setup_app.rs, mcp.rs, ui/app.js, setup-playbook.md).

What holds:
- **MED-1 fixed.** server.toml and llama-bench args now go through an exact-match allowlist (`check_flags`). The checks I tried:
  - `--port=1`, `-HF`/`--Model` (case) and trailing spaces are all refused. `@file` and env-style args don't match any name.
  - Numbers must be ≤9 digits and choices come from fixed lists. A duplicate `-m` is allowed, but each one is confined.
  - `-m`/`-md` must be under models/ (`confined_in` plus a canonicalize check on links) and are made absolute.
  - An `-ot` value can look like a flag (`--log-file=x` passes `override_ok`), but llama.cpp takes the next argv item as -ot's value, so it is harmless.
  - The supervisor flags, `-hf`, `-mu` and `--rpc` are refused.
- **MED-2 fixed.**
  - `Action::Bench`/`CacheCheck` carry the exact exe, model, full args and port, and the card text is `describe()` of that same value. The run uses only the approved value: `benchmark(&Approved, data_dir)` takes no agent input, and the limits (20 / 5 min) are app constants.
  - The exe must be a `llama-bench` stem and must be in the manifest, and it is re-hashed before it runs.
  - Unzip uses System32 tar.exe (bsdtar refuses `..` and absolute entries), then walks the tree and refuses links or anything outside local-ai/. The target dir must not exist beforehand.
- **MED-3 fixed.**
  - "Set up for me" (Settings → Local AI) and the Approve/Deny card (`localAiBlock`, needs pane and sweep) send only `sendIpc({op:"local_ai_req"})`. Enter in the sweep refuses to act on these cards.
  - main.rs handles both ops with `WindowSeal`, and routes.rs lists them as WindowAlways.
  - Closing the card any other way gives a prompt Deny: `select!` with `biased` on rx, and `local_ai_user` sends before it closes the card. `node --check ui/app.js` ok.
- **MED-4 fixed.** Gate = name + recorded `created_at` bits + not local. The test is fast (<2 s, asserts no card) and covers "other", a same-name thread not started by the button, and delete-then-recreate.
- **LOWs fixed:**
  - LOW-1: runtimes come only from the ggml-org/ollama release prefixes, models only from huggingface.co, and `..` is refused.
  - LOW-2: `clean()` one-lines and caps the agent's labels.
  - LOW-3: lock_dir must be absolute, inside ORCH_HOME, with no `..`.
  - LOW-5: the scan now covers src/api/.
  - LOW-6: ttft waits for `content_block_delta`. Not checked against a real llama-server.

MED:
- **MED-1 local_setup.rs:944: the "exe changed after approval" test doesn't test the re-hash.** Mutation M3 (`if verified_exe(..)? != run.exe` → `if false`) **survived**. The swapped script `@echo swapped` still runs, and the test passes only because `parse_bench` fails on its output. Fix: assert that the error contains "changed", or make the swapped script print valid bench JSON. Then re-run M3.

LOW:
- **LOW-A local_setup.rs:213 / `MANIFEST`: the "verified" manifest is writable by the agent it guards against.**
  - The setup thread is a Claude thread at the workspace's permission level (runner.rs:259 defaults to bypassPermissions), so its Write/Bash tools can write `local-ai/verified.json` and bin/.
  - Probe: a forged manifest entry for an agent-written `bin/evil/llama-bench.cmd` → `verified_exe` returned Ok.
  - Related (same precondition, write access to local-ai/):
    - `record_verified` re-reads the file from disk after the SHA check instead of recording `req.sha256`.
    - Files planted in `<zip>/` during the download get recorded.
    - DLLs next to llama-bench aren't re-hashed before a run.
  - A bypass-mode agent could run any exe anyway, so this adds no new power within a turn. It does matter for slice 5: `server_toml` needs no card, and the supervisor will run that exe at every start.
  - Recommend (orchestrator decides): put the `server_toml` write behind the same approval card (showing exe + args). The supervisor re-hashes the exe and its DLLs before every launch. Also either spawn the setup thread without bypass, with deny rules on local-ai/** writes, or soften the module doc's claim.
- **LOW-B local_setup.rs:200: `record_verified` should record `req.sha256` for the downloaded file** rather than re-hashing it from disk after the rename (it's cheaper too). This is a subset of LOW-A, listed so it is fixed with MED-1.

Slice-5 note (lock_dir shared with other GPU apps): easy to relax. The only constraint is one condition at local_setup.rs:484 (`!p.starts_with(data_dir)`). Change it to equality with one fixed shared path (e.g. a `shared_lock_dir()` const), or drop `lock_dir` from server.toml and let the supervisor use the constant. Either way it's about 5 lines plus the 2 bad cases in the toml test.

| # | Mutation | Result |
|---|---|---|
| M1 | id gate: drop `created_at` bits compare | caught (only_the_recorded_setup_thread_may_ask) |
| M2 | unknown flags treated as no-value flags | caught (server_toml_takes_only_allowlisted_flags…) |
| M3 | exe re-hash before benchmark → `if false` | **survived** (MED-1) |
| M4 | card-closed → Deny branch → `pending()` | caught (downloads_wait_for_the_windows_approve) |
| M5 | bin/ sources also allow huggingface.co | caught (download_sources_match_the_target) |
| M6 | lock_dir `starts_with(data_dir)` dropped | caught (server_toml test) |
| M7 | `clean()` keeps control chars | caught (card_text_is_cleaned) |

Evidence: `cargo test -q`: 480 passed, 0 failed, 9 ignored. `node --check ui/app.js` ok. Mutations and a temporary probe test (forged manifest, `-ot --log-file=x`, a newline dest, which `:` refused) were all restored from byte copies, `cmp` was checked, and `git status` was clean afterwards. Not done: no real download, unzip of a real release, GPU run, claude.exe, UI or live-app run, and nothing was checked against a real llama-server's flag parser or SSE stream.

### local slice 5 fix re-review 80922cb (diff-only `de1c815..80922cb`): FIX-REQUIRED, 1 HIGH, 0 MED, 3 LOW

Reviewer: fresh Opus, diff only (local_gpu.rs, local_supervisor.rs, local_supervisor_tests.rs, design §7.1) plus acquire/release/heartbeat context.

Prior findings: MED-1 fixed (ReleaseOnDrop armed before acquire, disarmed only after a good start; a dropped launch drops the Job first, then the guard restores modes and unlocks; test aborts mid-load). MED-2 fixed (heartbeat every `t.heartbeat` inside the health loop; tested). MED-3 fixed for the normal paths (atomic temp+hard_link; stale delete only under `pc-gpu.takeover` and only if the text is unchanged; under takeover nothing else can remove the lock, and a fresh lock can't be linked while the stale one exists; 6-thread race tests on free and stale locks). LOW-2, LOW-4, LOW-5 fixed. LOW-3 env allowlist fixed (ANTHROPIC_*, *_TOKEN, LLAMA_ARG_* from the app all dropped; test asserts). LOW-1: see HIGH-1.

HIGH:
- **HIGH-1 local_supervisor.rs:346 (KEYED_PATH) + :513: real llama-server serves `/v1/models` without the key, so every real launch is refused.** llama.cpp `tools/server/server-http.cpp` api-key middleware has `public_endpoints = {"/health", "/v1/health", "/models", "/v1/models", "/api/tags"}` (seen in the Debian 7593 and 8064 source mirrors). With a real server, GET /v1/models with no key returns 200, so `launch` errors "answers /v1/models without the per-launch key" and local AI never starts. The fake (local_supervisor_tests.rs:106) treats /v1/models as keyed, so tests can't catch it. Fix: probe a route behind the key check, e.g. GET `/props`, or GET `/v1/chat/completions` (the check runs before routing, so no key gives 401). Make the fake mirror the real public list (serve /v1/models publicly), so a mutation back to /v1/models fails a test.

LOW:
- LOW-1 local_gpu.rs:258-262: clearing a >10 s takeover file is check-then-remove. Two contenders that both see the old file: B removes it and takes a fresh takeover, C's `remove_file` then deletes B's fresh one and C takes it, so both are in the stale-delete section and the MED-3(b) double-holder race comes back. Needs a crashed takeover holder plus simultaneous contenders, so it's rare. Not a deadlock: a crash leftover only fails turns "GPU busy" for ≤10 s. Fix: rename the old takeover to a unique name, check that the renamed file is still >10 s old, then delete it (link it back otherwise).
- LOW-2 local_gpu.rs:236 + design §7.1: hard_link is the only way to take the lock. A `lock_dir` on FAT/exFAT or a share without hard links fails every turn with "pc-gpu lock: …" (clear error, no hang; temp is in the same dir, so another volume doesn't matter). Also, other writers (another GPU app, benchmarks) that write the lock non-atomically could be read as empty→stale and deleted. Document in §7.1 that `lock_dir` must be NTFS and that every taker must write atomically.
- LOW-3 local_supervisor.rs:469-475: the port-taken retry isn't tested. Cheap test: a fake role "server-exit-once" that exits at once if a marker file in ORCH_HOME is missing (and creates it), then expects `begin` to succeed on the second launch.

No new dup/dead code. `Job::pids` header decode (`buf[0] >> 32` = listed count) is correct on x64; more than 129 processes → ERROR_MORE_DATA → empty list (negligible).

| # | Mutation (own) | Result |
|---|---|---|
| A | guard disarmed from the start (`ReleaseOnDrop(None)`) | caught (cancel_while_loading…:385) |
| B | no heartbeat in the health loop | caught (cancel_while_loading…:381) |
| C | takeover deletes without the unchanged-text check | caught (lock_race_on_a_stale_lock…) |
| D | no `env_clear()` | caught (starts_hidden_in_a_job…:239 env-leak) |
| E | 401 check disabled | caught (server_ignoring_the_key_is_refused) |

Evidence: `cargo test -q`: 482 passed, 0 failed, 9 ignored. Mutations restored with `git checkout -- src/`; tree clean afterwards. Not done: no real llama-server (HIGH-1 comes from llama.cpp source mirrors, not a run), no PDH probe, no live app run; LOW-1 found by reading, not reproduced.

### local slice 5 re-review dc5aa98 (diff-only `14dec3d..dc5aa98`): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Reviewer: fresh Opus, diff only plus `take_lock_at` and the launch/probe context.

Prior findings: HIGH-1 fixed. `/props` is not in llama-server's api-key `public_endpoints` (`/health`, `/v1/health`, `/models`, `/v1/models`, `/api/tags`), so it needs the key. The fake now serves /health and /v1/models without a key and needs the key on /props, and the test asserts /v1/models is public. Fails closed: any answer other than 401 (200 from a no-key server, or 404 from a build without /props) refuses the launch (local_supervisor.rs:515; `server_ignoring_the_key_is_refused` still passes). LOW-1 fixed (rename to a unique name, re-check age, link back or delete), with the residual noted below. LOW-2 fixed (§7.1: NTFS + atomic writers). LOW-3 fixed (`server_that_exits_on_first_start_is_retried`). No private-app name in local_gpu.rs, local_supervisor.rs or local_supervisor_tests.rs, or in design §7/§7.1. The lease field was `prior_modes` from 2d6c225 on; only a comment changed, so the file format is unchanged on this branch.

LOW:
- LOW-1 local_gpu.rs:282-285: there is still a small gap. A moves C's fresh takeover aside. D then creates a new takeover in the gap before A links C's back, so A's `hard_link` fails and A deletes the aside file. C still thinks it holds the takeover, and C's final `remove_file(&takeover)` deletes D's. This needs a crashed holder plus three contenders inside microseconds; very rare. A cheap test would fix this: write `pc-gpu.takeover`, backdate it with `File::set_modified` (now - 20 s), then check that `take_lock_at` on a stale lock succeeds and leaves no `*.takeover-old*` file, and that a fresh takeover file is left in place (call `clear_old_takeover` directly).
- LOW-2 (pre-existing, outside the diff): a PC-specific plan doc named another private app throughout. Resolved: moved out of the repo and references made generic.

| # | Mutation | Result |
|---|---|---|
| A | KEYED_PATH back to `/v1/models` | caught: 7 supervisor tests fail (every launch refused) |
| B | retry loop `0..2` → `0..0` | caught: server_that_exits_on_first_start_is_retried |

Evidence: `cargo test -q`: 483 passed, 0 failed, 9 ignored. Each mutation was reverted with `git checkout` and the sha256 matched the original. Not done: no real llama-server run (the /props behaviour comes from the llama.cpp public-endpoint list, not a live check). The LOW-1 gap was found by reading, not reproduced.

## Review: merge 9608058 + scrub 2cc573f (fresh Opus, 2026-12-01)

Verdict: **FIX-REQUIRED** (1 MED, 3 LOW). Docs only; no behaviour change.

Merge 9608058: `git merge-tree --write-tree 353d4b9 a90970b` gives tree b235aba, identical to 9608058's tree, so nothing was lost or added. `a90970b..9608058` shows only local-ai files; `353d4b9..9608058` shows only main's scrub/guard changes.

Scrub 2cc573f: src/ changes are two comments in local_gpu.rs; no test string or include_str! target touched. The private-app name now appears only in src/phone.rs and docs/api-vectors.json (allowed). No hits for the PC name, GPU model, user name or business workspace; the `D:/dev` hits are neutral guard fixtures (OtherProj/ThirdProj) from main. The moved plan exists in the private-docs folder outside the repo. No links to it are left, apart from the historical note at review-log-scrub.md:42.

MED:
- MED-1 docs/local-ai-design.md:69 and :186 now say "see setup playbook tuning sweep" for `-np N` / `--kv-unified` / picking N. setup-playbook.md §10 has no parallel-slot sweep (no `-np`, no `--kv-unified`), and setup-playbook.md:107 already cites a missing "§10 parallel sweep". Decision 5 ("until the parallel bench picks N") now has no procedure in the repo; it lived only in the moved plan's §5b. Fix: port the generic part of that §5b (the -np N × context sweep, `--kv-unified`, the pick rule) into setup-playbook §10 as a "Parallel sweep" bullet, without hardware names.

LOW:
- LOW-1 docs/local-ai-design.md:58 "see §3 model slot" points at itself (the cell is in §3), and :135 "(model slot)" points at nothing. The moved plan's "Model choice slot" section (base default, A/B, fallback) has no home in the repo. Fix: drop the pointers, or add a short "Model slot" paragraph under §3.
- LOW-2 src/local_gpu.rs:1 now reads "(docs/local-ai-design.md §7.1, design doc §7.1)", the same section twice. Drop the second.
- LOW-3 docs/review-log-local.md (rr LOW-2, ~l.659) and review-log-scrub.md:42: the wording of earlier reviewers' findings was edited after the fact. Acceptable for the privacy scrub, but add a note that it was redacted rather than silently changing past entries. Also, design Decision 4 has "The default thresholds" with a capital T in mid-sentence.

Design rules otherwise keep their meaning: GPU priority (orchestrator > other GPU apps, games beat both), lease/restore (§7.1 covers it), and game thresholds are unchanged; private-app-specific asks became generic "other GPU app" wording.

Evidence: `cargo test -q`: 506 passed, 0 failed, 10 ignored. `node --check ui/app.js` OK. No mutation check: the diff has no code or test changes.

(wording generalised during the 2026-12-01 scrub)

## Re-review: fix 9bd9a4a (diff only, fresh Opus, 2026-12-01)

Verdict: **PASS**. MED-1 and LOW-1..3 from e1835cd are fixed.

- MED-1: setup-playbook §10.1 has the same substance as the moved plan's parallel-streams section: the flags (`-np`, `-cb`, `--kv-unified`, how `-c` splits), measuring the KV budget, the per-token KV cost, the per-slot SWA cost, MoE batching limits, shared prefill (stagger starts), slot affinity and `--cache-reuse`, the id_slot or `/slots` fallback, and the queue rule. The plan's PC-specific table of estimates became a generic N × context × KV-type sweep with a pick rule (largest N above a per-stream floor whose aggregate beats N-1); that is fine. No hardware, PC or user names (staged diff scanned). setup-playbook.md:107 "§10 parallel sweep" now resolves.
- LOW-1: §10.2 matches the plan's model-slot section: the four criteria in order, the default / optional swap / A/B / fallback roles, and the steps to re-run on a swap. Design refs at :58, :69, :135 and :186 resolve to §10.1/§10.2.
- LOW-2: src/local_gpu.rs:1 is a comment-only change (the duplicate ref was dropped). LOW-3: the redaction notes are appended at the end of each file (accepted per the brief); Decision 4's capital letter is fixed.

Evidence: read the diff, the moved plan's two sections, and the heading targets. No tests run: comment and docs only, and cargo test passed at e1835cd.

### eff-w2a LOW fix 5162940 + local slice 6 d4d266c (plan-execution loop): FIX-REQUIRED, 1 HIGH, 2 MED, 4 LOW

Reviewer: fresh Opus, `git diff 3621b2c..d4d266c`. Treated as a command-execution gate.

5162940 is fine. `roles::spawn_effort` lowers a role's default effort to `max_effort` (mutation M9 caught). Only an explicit effort goes through the approval. The user's own `thread_effort` is used without a prompt even above the cap; that was already true and matches the no-role path, so it's not a finding.

HIGH:
- **HIGH-1 plan_exec.rs:113: the rg deny-list stops at the first `--` argument, but `--` can be the value of a flag that takes one.** Examples: `-e --`, `-g --`, `-f --`, `-t --`. After that, rg still reads the remaining arguments as flags. So `rg -e -- --pre=C:\...\wt\evil.exe x .` (and `rg -g -- -z x .`) gets past `read_only`; I confirmed this with a temporary unit test. ripgrep 14.1.1 then runs the preprocessor: a copied exe ran from an absolute path. `--pre=powershell` would run a worktree `.ps1` the same way. The verify text comes from the planner, but the local model's final report goes to the orchestrator, which re-plans from it. That is an injection path to running worktree code at L2. Fix: check every argument (drop the `take_while`), or refuse a bare `--` altogether. Add regression cases `rg -e -- --pre=x y .` and `rg -g -- -z x .`.

MED:
- **MED-1 app.rs:1507: an attempt is checked and logged only when the turn returns `Ok`.** `TurnError::Failed` (CLI or local-server failure, a crash mid-turn) and a `check_attempt` `Err` are never logged. They don't count toward K, and edits the model made before the failure are never checked. §5.3 says "a turn that ends in an error fails the attempt". Fix: on `Err(Failed)`, run the check with `turn_error=true`. A user stop can stay exempt. Also make the gate fail closed when the log exists but can't be read (see LOW-1).
- **MED-2 the tests don't catch three security guards being removed.** These mutations all survive: M7 (no `RIPGREP_CONFIG_PATH` removal, plan_exec.rs:169), M8 (relative PATH entries allowed, :131), and M6b (the ancestor-cwd half of the `.orchestrator` check, :278; only cwd == root is tested). Each needs a test that fails without its guard. For example, set the env var on a fake rg that prints its env, or put the fake rg in a relative PATH entry.

LOW:
- **LOW-1 tasks.rs:323: `read_task_log` fails open.** A link in the path, or a read error, gives "", which counts as 0 failed attempts, so the gate lets the turn run. The append then fails too, so nothing is ever counted. The local model can't plant this (it's outside its cwd), so this is defence in depth.
- **LOW-2 plan_exec.rs:263: K is checked only when a turn starts, and per task id.** Two local threads on the same `task_file` both pass the gate at 1 failure. Copying the plan into a new task id also starts K again. Consider refusing a second running local thread on the same task.
- **LOW-3 plan_exec.rs:278: the gate checks only the workspace's own `.orchestrator`.** §5.3 says "the thread's folder may not contain `.orchestrator/`", but a cwd that has its own `.orchestrator/` passes.
- **LOW-4 mcp.rs:658: `approved_effort`'s doc comment now sits on `effort_cap`.** Also, app.rs:2640 repeats `effort_cap`'s logic inline; reuse the helper.

| # | Mutation | Result |
|---|---|---|
| M1 | drop the `--pre` deny | caught (only_read_only_programs_run_at_l2) |
| M2 | drop the short `-z` deny | caught (same) |
| M3 | worktree-binary skip off | caught (2 tests) |
| M4 | K check `>=` → `>` | caught (plan_exec + app escalation test) |
| M5a | ignore the model's verdict | caught (3 tests) |
| M5b | ignore the app's verify | caught (the_app_not_the_model_decides_each_step) |
| M6 | `.orchestrator` cwd check off | caught (gate test) |
| M6b | only the ancestor half off | **survived** (MED-2) |
| M7 | keep `RIPGREP_CONFIG_PATH` | **survived** (MED-2) |
| M8 | allow relative PATH entries | **survived** (MED-2) |
| M9 | role default not clamped to the cap | caught (roles test) |

Evidence: `cargo test -q`: 489 passed, 0 failed, 8 ignored. Each mutation was restored with `git checkout -- <file>` (committed file, clean tree), and `git status` was clean afterwards. rg flag checks used ripgrep 14.1.1 from the review shell. That binary is Claude Code's bundled rg, so claude.exe ran in rg mode; no claude turn ran. rg 14 rejects abbreviated long flags (`--pr`, `--search-zi`), so prefix matching is enough. Not done: no live app run, no real local model, findstr not probed beyond reading the code.

### Local slice 6 review fixes f56dd5b (diff-only `db86b8e..f56dd5b`): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Reviewer: fresh Opus. Treated HIGH-1 as a command-execution gate.

**HIGH-1 is fixed.** `read_only` (plan_exec.rs:113) now checks every rg argument, wherever it sits, and refuses a bare `--`. It is still a deny-list. rg 14.1.1's `--help` lists exactly three flags that run programs: `--pre`, `-z/--search-zip` and `--hostname-bin`. I tried to get past the check:
- Values in every form: `--pre=X`, `--pre X`, `--hostname-bin=X`/` X`, `--search-zip`. All are caught by the case-insensitive prefix check. Nothing in rg takes a value from an argument that doesn't start with `-`.
- Short clusters `-uz`, `-ez`, `-e-z`, `-nz`: any single-dash argument containing `z` is refused. This over-refuses (for example `-ezip` as a pattern), which is safe. No short alias exists for `--pre` or `--hostname-bin`.
- Abbreviations: the real rg rejects `--pr`, `--hostname` and `--search` ("unrecognized flag").
- `--` hidden inside a value: every argument is now scanned anyway. Quoted `"--"` splits to a bare `--` and is refused.
- Windows: there is no shell (`Command::new` on an absolute path found off PATH). `split_command` refuses `% ^ | & < > $` and the backtick. Rust's argv quoting round-trips exactly. rg reads no `@argfile`, and `RIPGREP_CONFIG_PATH` is stripped.
- `--pre-glob` and `--pretty` are refused as false positives. That is harmless.

**MED-1 is fixed.** `Err(Failed)`, `is_error` results, a check `Err` (`check_or_fail`) and a panicked check (`record_failed`) are all logged as FAIL and count toward K. The runner has no turn timeout: `TurnError::Stopped` comes only from a cancel (user stop, orchestrator `stop_thread`, pause, edit or fork, app exit via `stop_all`). A hung CLI just keeps the thread busy. **The one-thread-per-task rule can't deadlock.** It refuses at once and never waits. The thread's `cancels` entry is inserted (app.rs:1340) before the check (app.rs:1363), under a mutex, so two racing starts give at most both refused, never both run. The store lock is released before `running()` takes the cancels lock. **MED-2 is fixed:** the three mutations that survived last time (M6b, M7, M8) are now caught. **The LOWs are fixed:** the log is read fail-closed, a worktree `.orchestrator/` is refused, `effort_cap` is deduplicated, and §5.3 has the note.

LOW:
- **LOW-1 plan_exec.rs:123: a deny-list, and the app runs whatever rg is on PATH (no version pin).** A future rg that adds a program-running flag would get through. An allow-list is cheap, about 20 lines: every argument starting with `-` must be a known-safe long flag (with an optional `=value`) or a cluster of known-safe short letters. Values starting with `-` are then refused, which is today's behaviour for the dangerous shapes anyway. It also ends the `--pretty` false positive. Recommended, not required.
- **LOW-2 app.rs:1514 and local-ai-design.md:143 say "only a user's stop" is exempt.** In fact an orchestrator `stop_thread`, a workspace pause, and an app exit or crash mid-turn don't count toward K either. The local model can't trigger any of these at L2 (no Bash, L3 off), and the next attempt still checks the worktree's edits. So this is a doc wording fix: "a stop (user, orchestrator, pause, app exit)".
- **LOW-3 plan_exec_tests.rs:120,125: `set_var("RIPGREP_CONFIG_PATH")` and `set_var("ORCH_S6_PROBE")` are process-wide and never removed** in a parallel test binary. That is harmless today because `verify` strips the first and nothing else reads them. Remove both at the end of the test.

| # | Mutation | Result |
|---|---|---|
| R1 | bare `--` refusal removed | caught (a_double_dash_never_hides_a_later_flag_from_the_check) |
| R2 | old `take_while(!= "--")` restored | caught (same) |
| R3 | `Err(Failed)` arm off (app.rs:1520) | caught (a_failed_local_plan_turn_counts_as_a_failed_attempt) |
| R4 | `read_task_log` read error → "" | caught (an_unreadable_log_refuses_the_turn) |
| R5 | `check_or_fail` doesn't record | caught (an_attempt_the_app_cannot_check_still_counts) |
| R6 | one-thread-per-task check off | caught (two_local_threads_never_run_one_task_at_once) |
| R7 (old M7) | keep `RIPGREP_CONFIG_PATH` | caught (a_verify_run_never_sees_ripgrep_config_path) |
| R8 (old M8) | allow relative PATH entries | caught (a_program_inside_the_worktree_or_on_a_relative_path_is_never_used) |
| R9 (old M6b) | ancestor-cwd half off | caught (the_gate_wants_a_good_plan_and_a_folder_away_from_the_task_files) |

Evidence: `cargo test -q`: 495 passed, 0 failed, 8 ignored. Each mutation was restored with `git checkout -- <file>`. sha256 of plan_exec.rs, app.rs and tasks.rs matched before and after, and `git status` was clean. The rg probes used Claude Code's bundled rg 14.1.1 (`--help` and the abbreviation rejects only; no `--pre` run). Not done: no live app run, no real local model, no app-restart-mid-turn run (reasoned from the code), and findstr not re-probed.

### Local slice 6 re-review LOWs 3ce16dd (diff-only `ad85239..3ce16dd`): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Reviewer: fresh Opus. Treated LOW-1 as a command-execution gate.

**LOW-1 is fixed.** `rg_flag_ok` (plan_exec.rs:152) is now an allowlist. Every allowlisted flag only searches, filters or shapes output: no `-L`/`--follow`, `--ignore-file`, `-f`/`--file`, `--type-add`, `--replace`, `--pre*`, `-z` or `--hostname-bin`. What I tried:
- Long forms: `--flag=value` on a no-value flag is refused (`--pretty=1`). `--=x`, `---pre` and `--PRE` are unknown, so refused. rg 14.1.1 matches long flags case-sensitively and takes no abbreviations (`--pret` gives "unrecognized flag"), so an allowlisted name can't stand in for a dangerous one.
- Short clusters: any letter not on the list is refused, and `z` is refused by name. A value letter (`e g t T m A B C M`) must come last. Only digits may be attached, and only to the numeric ones. `-tpy`, `-gx`, `-ex` and `-m=5` are refused, which over-refuses safely. Non-ASCII lookalikes aren't on the list.
- Bare `-` and bare `--` are refused. Every argument is still scanned, so a value that starts with `-` is checked as a flag. That fails closed.
- No skipped values: the checker never treats an argument as a value. So no argument can slip past as a "value" while rg reads it as a flag.

**LOW-2 is fixed and accurate.** `TurnError::Stopped` comes only from the cancel watch (runner.rs:694). Its callers are `delete_thread` (app.rs:814), send-now (1059), edit/fork (1255), pause (5446), MCP `stop_thread`, and the window/phone stop (web.rs:253). `stop_thread` is listed only for the orchestrator (mcp.rs:1173) and gated at call time (mcp.rs:1195). A local thread's only gated actions that could stop it (`message_session`, `request_setting_change`) need the user's approval.

**LOW-3 is fixed.** `EnvGuard` removes both vars on drop, including on a panic, and the test asserts they're gone.

LOW:
- **LOW-1 docs/local-ai-design.md:131 still describes the rg rule as a deny-list** ("`rg` (no `--pre*`, `-z`/`--search-zip`, `--hostname-bin`)"). It should say "rg with an allowlist of read-only flags (unknown flags refused)".
- **LOW-2 plan_exec_tests.rs:155 `EnvGuard` removes the variables instead of restoring their earlier values.** If the developer's shell sets `RIPGREP_CONFIG_PATH`, the test process loses it. This is harmless today. A nit.

Not a finding, and outside this diff: path arguments aren't limited. A UNC path (`\host\share`) would make rg open an SMB connection. The design doesn't limit path scope. Verify commands come from planner-written task files outside the worktree, which the local model can't edit. Consider it for L3.

| # | Mutation | Result |
|---|---|---|
| A1 | add `L` (follow symlinks) to `RG_SHORT` | caught (rg_flags_are_an_allowlist) |
| A2 | long unknown flag → `Ok` | caught (same) |
| A3 | short-cluster unknown-letter check off | caught (same) |
| A4 | `-z` by-name check off | caught (same: the "runs other programs" message; `-z` is still refused as unknown) |
| A5 | any attached value allowed on value letters | caught (same) |
| A6 | `--pre*`/`--search-zip`/`--hostname-bin` by-name check off | caught (same: message; still refused as unknown) |

Evidence: `cargo test -q`: 496 passed, 0 failed, 8 ignored. Each mutation was restored from a copy. sha256 of plan_exec.rs matched before and after, and `git status` was clean. The rg probes used rg 14.1.1 on a temp file (`--pret`, `-m=1`, `--sort`; no program-running flag was run). Not done: no live app run, no findstr probes.

### local slice 4 re-review 0f4177b (diff-only `f036fee..0f4177b`): FIX-REQUIRED, 0 HIGH, 2 MED, 2 LOW

Reviewer: fresh Opus. Scope: the fix diff only (local_setup.rs, local_setup_app.rs, mcp.rs, store.rs, design/playbook docs).

What holds:
- **MED-1 (prior) fixed.** The swapped exe now prints valid bench JSON and the test asserts "changed". The prior M3 is now caught.
- **LOW-A partly fixed.** The record lives in `Store::local_verified` (the struct has `#[serde(default)]`, so old state.json still loads). A forged `local-ai/verified.json` is ignored (test). `verified_hash()` is exposed for the supervisor.
- **server.toml card.** It uses the same `Approved` path. `Approved::by_window` is still minted only in `local_ai_user` (WindowSeal, IPC `local_ai_req`), and mcp.rs's protected-fn test still pins it. No new approve fn was added and the thread has no MCP route to approve. The card is `render()` of the exact cfg. The write re-renders and re-hashes the exe after approval, so an exe swapped between approval and write is refused. The test checks that the card ends with the file text.
- **LOW-B fixed.** `download` records `req.sha256` (already validated as hex) for the file itself.
- **lock_dir:** Disk prefix only, no `..`/relative/`C:x`/`\?\`/UNC, and no symlink or junction on any existing ancestor (test makes a real junction). The default is `%ProgramData%\gpu-lock`.
- **Unzip:** bsdtar still refuses `..` and absolute entries. The walk still refuses links and paths outside local-ai/. The new listing check fails closed (an entry with a `./` prefix is refused, not trusted).

MED:
- **MED-1 local_setup.rs:353: the new "file isn't in the zip's listing" guard has no test.** Mutation `if false && !listed.contains(..)` **survived** (16/16 local_setup tests pass). Fix: in a test, plant a file in the extract dir between the `-tf` and the walk (or pre-seed one through a fake tar), assert the "isn't in the zip" error, then re-run the mutation.
- **MED-2 local_setup.rs:530 / design schema: the server.toml approval isn't bound to the file the supervisor will read.**
  - The setup thread (bypass mode) can still write `local-ai/server.toml` with its own Write tool: any args, any lock_dir. The card is skipped.
  - The schema only promises an exe hash check at launch.
  - Fix (about 5 lines, now): when the approved file is written, store its SHA-256 in the Store (e.g. `local_server_toml_sha`). Add to the schema: "the supervisor refuses to start unless sha256(server.toml) equals the approved hash, and it re-runs `check_flags`/`check_lock_dir` on what it reads".

LOW:
- **LOW-1 local_setup_app.rs:385:** the test name `server_toml_and_bad_requests_need_no_card` now says the opposite of what it tests. Rename it.
- **LOW-2 docs:** the §7.1 text on the local-ai branch says "no `lock_dir` means no other tenants". The new schema (design line 201) always writes the shared default. Reconcile §7.1 at merge.

Builder's residual (thread edits state.json while the app is closed, forging `local_verified`): **LOW now, blocks slice 5.**
- Why LOW: a bypass-mode thread already runs arbitrary code as the user (Run keys, scheduled tasks), so a forged record gives it no new power. What it gains is laundering: the app's supervisor would start the agent's exe as "app-verified" on every launch.
- HMAC with an app-held key only slows it down. Any key the app reads as this user (vault, DPAPI user scope), the same-user thread can read too.
- The simplest fail-closed fix is the design's own rule ("never bypass for local", §5): spawn the setup thread with a pinned non-bypass permission mode and a `--settings` deny list. No free Bash. Write/Edit only under `local-ai/` minus `bin/**` and `server.toml`. Nothing in ORCH_HOME outside local-ai/. All its real work already goes through the `local_ai_request` MCP tool. Then the Store, bin/ and server.toml all become thread-unwritable, which also closes MED-2's root cause.
- If that can't land before slice 5, the supervisor must at least show a window-only card at the first launch after each app start, listing the exe + its hash.

Slice-5 notes (%ProgramData%\gpu-lock):
- By default any local user can create subfolders there. That's acceptable for a shared lock protocol, but treat every lock, tenant and request file as untrusted input:
  - size cap and strict parse; a bad file means "busy", never a crash;
  - another user's tenant `pids` must not exempt a process from the game check unless the pid's owner matches;
  - re-run `check_lock_dir` before each use (the check at write time is one-shot, so a TOCTOU junction swap is possible);
  - create the folder ourselves when it's missing.
- `check_lock_dir` also passes an ancestor whose `symlink_metadata` fails (e.g. access denied). Consider failing closed on errors other than NotFound.

| # | Mutation | Result |
|---|---|---|
| M1 | `verified_exe` hash compare → `if false &&` | caught (executables_must_be_verified_downloads, benchmark_runs_exactly…) |
| M2 | prior M3: benchmark re-check → `if false &&` | caught (benchmark_runs_exactly_the_approved_verified_command) |
| M3 | unzip listing check → `if false &&` | **survived** (MED-1) |
| M4 | lock_dir reparse/symlink check off | caught (lock_dir_is_a_local_folder_without_links) |
| M5 | lock_dir any prefix (UNC, `\?\`) accepted | caught (lock_dir_is_a_local_folder_without_links) |
| M6 | server.toml card omits the rendered file | caught (2 tests) |

Evidence:
- `cargo test -q`: 481 passed, 0 failed, 9 ignored.
- Each mutation was applied with sed and restored from a byte copy. `cmp` matched both files and `git status` was clean afterwards.
- Not done: no real release zip, real `tar -tf` listing format check, supervisor, live app or UI run.

### Local slice 6 nits 9d808a4 (diff-only `12c6676..9d808a4`): FIX-REQUIRED, 0 HIGH, 1 MED, 1 LOW

Reviewer: fresh Opus. Hunted bypasses of the new UNC/device check (`is_unc_or_device`, plan_exec.rs:133).

**Fixed:** EnvGuard now restores earlier values and has a test. §5.3 describes the allowlist. The rg side of the UNC check holds:
- `\`, `//` and mixed-slash pairs are refused, in any case, including `\?\UNC\`, `//./pipe` and `\??\`.
- `--glob=`/`-g=` values are refused. A separate `-g \h\s` argument is scanned on its own, and a glob is only matched, never opened.
- Quotes are gone after `split_command`.
- A leading space isn't stripped by rg or findstr (os error 123 / "Cannot open"), so ` \h\s` stays local.
- `C:foo` and `\foo` resolve to the local drive or the current root, so they're not an issue. A mapped drive letter goes to the user's own server, not one the plan picks.
- rg uses wide APIs: a path written with fullwidth `＼` fails to open (os error 2).
- Also checked: rg follows a `gitdir:` line in a `.git` *file* in any searched folder (`rg --trace` showed it opening `<gitdir>/commondir` → `info/exclude`). So a `.git` file saying `gitdir: \host\s` would reach the network without any argument naming it. That route is closed today by the local edit guard, which refuses writing any `.git` path component, case-insensitively and with short names (local_ai.rs:285), plus the restore of nested `.git` files. Not a finding. Worth a one-line cross-reference at plan_exec.rs:112, so a future loosening of that guard knows rg depends on it.

MED:
- **MED-1 plan_exec.rs:114, 133: findstr gets past the UNC check in two ways.**
  - (a) findstr takes paths in option values after `:`: `/F:file` (a list of files), `/G:file` (patterns from a file) and `/D:dir1;dir2` (directories). `-` and lower case work too: `-D:sub` and `/d:sub` both searched `sub` here. Only `=` values are checked, so `findstr /D:\host\s x *.txt` or `/G://host/s/p` passes. `/F:` also takes a model-writable worktree file whose *contents* list UNC paths.
  - (b) findstr is an ANSI program. Windows best-fit maps fullwidth `＼` (U+FF3C) to `\`. Verified: `findstr /N hit C:＼Users＼…＼other.txt` opened the file (ACP 1252). So `＼＼host＼share＼a.txt` passes `is_unc_or_device` but findstr opens `\host\share\a.txt`. On a cp932 system `¥` maps the same way, and a fullwidth `＂` can re-split arguments.
  - Impact is limited, because verify commands come from planner-written task files the local model can't edit. But the commit and §5.3 say "no UNC … in any argument", and that isn't true for findstr.
  - **Fix:** findstr arguments must be ASCII. Refuse findstr `/F:`, `/G:` and `/D:` (either prefix, any case), or allowlist findstr's flags the way rg's are (`/B /E /L /R /S /I /X /V /N /M /O /P /OFF /C:<ascii> /A:<hex>`). Add tests for `/D:\h\s`, `-g://h/s` and a `＼＼h＼s` path.

LOW:
- **LOW-1 docs/local-ai-design.md:133:** once MED-1 is fixed, mention the findstr flag/ASCII rule in the same sentence as the UNC rule. The test `network_and_device_paths_are_refused` covers only one plain findstr path.

| # | Mutation | Result |
|---|---|---|
| B1 | drop the `=` value check | caught (network_and_device_paths_are_refused) |
| B2 | `slash` accepts only `\` (forward and mixed forms slip) | caught (same) |
| B3 | drop the `\??\` arm | caught (same) |

Evidence: `cargo test -q`: 498 passed, 0 failed, 8 ignored. Each mutation was restored from a copy; sha256 matched and `git status` was clean. The rg/findstr probes ran on local temp files only (fullwidth path, `/D:` list, `-D:`/`/d:`, leading space, `rg --trace` on a fake `.git` file). No network path was ever opened. Not done: no live app run, no non-1252 codepage test (the cp932 `¥` claim is from known best-fit tables, not run).

### local slice 8 7431d46 (Settings, Local UI): FIX-REQUIRED, 1 HIGH, 4 MED, 4 LOW

Fresh Opus reviewer, 2026-12-01.

HIGH:
- HIGH-1 src/local_ai.rs:840-844 `probe_server` writes the request with literal LF line ends (the source has raw newlines, not `\r\n`). HTTP/1.1 needs CRLF; servers built on cpp-httplib (llama-server) are likely to reject bare-LF header lines, so **Test** would report a working server as broken. The fake in the test (:860) accepts anything, so the test can't catch it. Fix: `"GET /health HTTP/1.1\r\nHost: {host}:{port}\r\nConnection: close\r\n\r\n"` written as escapes, and have the fake assert `\r\n\r\n`. Same raw-newline problem in the test literals at :868 and src/app.rs:6793 (harmless there, but use `\n`).

MED:
- MED-1 src/local_ai.rs:877 the probe's own loopback guard is untested. Mutation tried: replace the `parse_local_url` call at :837 with a permissive split. `cargo test probe_` still passes, because 10.0.0.2 also fails to connect (5 s timeout). Fix: assert the error is the `parse_local_url` refusal ("local server must be …"), and add `http://0.0.0.0:p`, `http://[::ffff:127.0.0.1]:p` and `http://2130706433:p` cases.
- MED-2 src/config.rs:76 / src/app.rs:2076 `local_enabled` is stored and shown but nothing reads it: `local:<name>` threads still run while the switch shows "off", and the UI text ("Lets threads run on a model on this PC") says it gates that. Either enforce it where the local backend is chosen (preflight or `check_local_model`), with a test, or relabel it. Same for `local_model_mode`, `local_model_path` and `local_engine`: fine as stored choices for the setup thread, but say so in the UI text.
- MED-3 ui/app.js:3846/3898 "badges": design §7 says the *thread* badge reads "local · L2 · model", and the status bar shows "local 2/4". This commit shows the text only in the Settings model list. No thread badge, no status-bar meter, no queue position on queued threads. The commit message claims badges. Add them, or record them as deferred in design §8 slice 8.
- MED-4 ui/app.js:3896-3900 §7 lists token and models, but the section has no way to set `local_token` or add a model name. With "Use my own", the user sees "No local models yet." and can't fix that from the UI, so `local:<name>` can't be used. Add a models list input (name per line) and a password-type token field (both are already window-only settings with validation).

LOW:
- LOW-1 src/local_ai.rs:839 `TcpStream::connect(("[::1]", port))`: the brackets make `[::1]` fail as an IP literal and as a DNS name, so Test always fails for the documented `http://[::1]:p` form. Strip the brackets before connecting. The UI hint at ui/app.js:3863 also leaves out [::1].
- LOW-2 src/app.rs:2091 `local_model_path` accepts UNC (`\host\share\m.gguf`, `//host/…`), relative paths and `..`. Nothing reads it yet, but when the setup thread serves it, a UNC path makes the PC authenticate to a remote host. Reject UNC/device (`\?\`) and non-absolute paths now; resolving links can wait for the consumer.
- LOW-3 ui/app.js:3889 slot input max=16; check that it matches the backend cap at src/app.rs:2070, or drop it.
- LOW-4 src/mcp.rs:1273: for the new keys, the window-only check is list membership only (mutation below caught by that test only). Acceptable because the existing behavioural test iterates USER_ONLY_SETTINGS.

OK: the 4 settings are in USER_ONLY_SETTINGS (so /api/settings and request_setting_change refuse them). `local_test` is in USER_OPS (IPC-only) and IPC_COVERAGE as WindowForNow. It is read-only: it reads `local_url` from settings and takes no URL from the caller. The host must exactly equal 127.0.0.1/localhost/[::1] (rejects 0.0.0.0, decimal, `[::ffff:]`, userinfo `x@127.0.0.1`, paths). It follows no redirects (raw socket, status line only). There is a 5 s total timeout and a 256 B read. Port scanning is limited to the user's own loopback, through a window-only setting, so it is negligible. No top-level `ipc` fn. Defaults are enabled=false, mode=auto ("Pick best for me"), engine=standard, matching the user's picks. Disabled "coming soon" placeholders for Set up / Re-tune / Run eval are acceptable for now: they have no handler and no IPC op, and the approval-card branch adds them. No user, PC or other-app names in the diff.

Mutations (restored byte-identical, `git status` clean after each):
1. Dropped `local_engine` from USER_ONLY_SETTINGS. Caught: `mcp::tests::http_api_has_no_route_that_acts_as_the_user` FAILED.
2. `parse_local_url` accepts any host (config.rs:182). Caught: 3 tests FAILED (settings, config, runner).
3. `probe_server` skips `parse_local_url`. **Survived** (MED-1).

Evidence: `cargo test -q`: 507 passed, 0 failed, 10 ignored. `node --check ui/app.js` OK. No live UI was run.

### Local slice 6 findstr fix 228f56b (diff-only `8ded911..228f56b`): PASS, 0 HIGH, 0 MED, 0 LOW

Reviewer: fresh Opus. Hunted for bypasses that remain after the findstr flag allowlist and the ASCII-only rule.

**MED-1 and LOW-1 are fixed.** `/F:`, `/G:` and `/D:` (either prefix, any case) and unknown flags are refused. Every argument must be ASCII, so fullwidth `＼` is refused. §5.3 and the gitdir cross-reference (plan_exec.rs:127) are in. Probed with findstr spawned through Rust `Command`, as the app does, on local temp files:
- A `/C:` value can't carry an option: `/C:hit/D:sub` and `/C:hit /D:sub` didn't search `sub`. The string is a literal pattern, never opened.
- Quote injection: `hit" /D:sub "` and `/C:hit" /D:sub "` stayed one argument. Rust's `\"` escaping round-trips through findstr's parser; `/D:` never took effect.
- An option after the search string is treated as a file name ("Cannot open /D:sub"). The checker refuses any `/` or `-` argument as a flag anyway, so it over-refuses safely.
- Combined flags (`/ni`, `/SI`, `/NF:x`) aren't on the list, so they're refused.
- `/S` with a UNC root: positional `\h\s\*.txt` and `//h/s` are refused by `is_unc_or_device`. `/S` from the worktree recurses locally, and the model can't create junctions at L2.
- File list from stdin: only via `/F:/` (refused), and stdin is null. `@file` isn't a findstr feature ("Cannot open @list").
- ASCII side effect: a non-ASCII rg/findstr search is DEFERRED to the reviewer, never run wrongly. That's acceptable at L2.

| # | Mutation | Result |
|---|---|---|
| C1 | ASCII check off | caught (findstr_flags_are_an_allowlist_and_args_are_ascii) |
| C2 | any flag accepted (`starts_with("")`) | caught (same) |
| C3 | findstr flag check skipped | caught (same) |
| C4 | `d:a` added to FINDSTR_FLAGS | caught (same) |

Evidence: `cargo test -q`: 499 passed, 0 failed, 8 ignored. Each mutation was restored from a copy; sha256 matched and `git status` was clean. No network path was opened. Not done: no live app run, no non-1252 codepage run.

### local slice 4 re-review 2 f96da2f (diff-only `d2080d8..f96da2f`): FIX-REQUIRED, 0 HIGH, 2 MED, 1 LOW

Reviewer: fresh Opus. Scope: the fix diff (local_setup.rs, local_setup_app.rs, runner.rs, app.rs, store.rs, design doc). The rule syntax was checked against code.claude.com/docs/en/permissions.

What holds:
- **Prior MED-1 fixed.** `check_extracted` has a planted-file test, and the listing mutation is now caught.
- **Prior MED-2 fixed for the supervisor contract.** The SHA-256 of the approved text goes in the store. `check_before_launch` refuses an empty or mismatched hash, and re-checks the exe hash, the allowlist and lock_dir (test covers each).
- **Identity and pin.**
  - `Store::local_setup_thread` is written only in `setup_thread_create`, which runs only from `local_setup_start(&WindowSeal)`.
  - The pin is changed only by `set_thread_permission`, i.e. the window's IPC "permission" op. It is in mcp.rs's protected-fn list.
  - `configure_thread` (MCP) changes only the model and effort, and the thread tools are orchestrator-only on both list and call.
  - Even if the user sets the thread to bypass, `--disallowedTools` still applies.
  - The other `TurnSpec` sites are tool-less pings or orchestrator turns. The api-retry path copies `extra_deny`.
- **Syntax.**
  - `//c/...` is the documented absolute form on Windows ("C:\Users\alice becomes /c/Users/alice"), and `*` doesn't cross `/`, so `*.json` is only the top-level store files.
  - A bare `Bash`/`PowerShell` removes the tool.
  - "Edit rules apply to all built-in tools that edit files", and symlink targets are checked too (deny if either path matches).
  - `manual` is a documented alias of `default`.
  - `state.json.tmp` isn't a vector: `save()` overwrites it before the rename.

MED:
- **MED-1 local_setup_app.rs:71 / local_setup.rs:89: the deny rules cover only `data_dir`, and in a real install the config dir is elsewhere.** Without ORCH_HOME, `Paths::resolve` puts `settings.json` (the user-only gates) and `vault.json` in `%APPDATA%\Orchestrator` (`config_dir`). `state.json` is in `%LOCALAPPDATA%`. The setup thread can still Edit/Write the gate settings; only the manual card stands in the way. Tests set ORCH_HOME (both dirs the same), so they can't see this. Fix: build the rules from both `paths.data_dir` and `paths.config_dir`, and add a test with two different dirs.
- **MED-2 local_setup.rs:89: a deny list isn't fail-closed against other tools, and 3/4 of the path rules are dead.**
  - The docs say sandboxing "applies to Bash, PowerShell, and Monitor tool commands". Monitor runs shell commands and isn't denied, so it is a path back to the shell: writing state.json, making links.
  - The docs say `Write(path)`, `MultiEdit(path)` and `NotebookEdit(path)` are accepted "but don't match"; `Edit(path)` covers them all. So 24 of the 32 path rules are dead (dead code ≥ MED).
  - Case sensitivity of path matching isn't documented. A `STATE.JSON` alias may slip past `Edit(...)` and land on the manual card. A non-local thread's card offers "Always allow Write/Edit" (`App::approve`, app.rs ~2460), which turns that backstop off for good.
  - Fix: give the setup thread an explicit `--tools` allowlist (Read, Glob, Grep, Edit, Write; MCP stays) instead of denying shells by name. Keep only the `Edit(//x/...)` path rules, and show no "Always allow" on the setup thread's cards.

LOW:
- **LOW-1 local_setup.rs:593: `check_before_launch` hashes the file but trusts exe/args/lock_dir that the caller parsed in a separate read** (TOCTOU between the parse and the hash). The impact is bounded because each is re-checked. Simpler and exact: have it read the bytes once, hash, parse and return the config.

Residual (state.json forged while the app is closed): now needs an Edit through the deny rule plus a manual card. It is closed once MED-1/MED-2 land, except for prompt-injecting another session over message_orchestrator, which is the same for every thread.

| # | Mutation | Result |
|---|---|---|
| A | zip listing check → `if false &&` | caught (extracted_files_must_be_in_the_zips_listing) |
| B | launch check drops the hash compare | caught (2 tests) |
| C | no `set_thread_permission(.., "manual")` | caught (the_setup_thread_is_pinned_to_manual_with_deny_rules) |
| D | only the lower-case drive form | caught (same) |
| E | odd path no longer denies the edit tools outright | caught (same) |

Evidence:
- `cargo test -q`: 485 passed, 0 failed, 9 ignored.
- Each mutation was applied with sed and restored from a byte copy; `cmp` matched all 3 files and `git status` was clean.
- Not checked live: what a real claude.exe does with these rules (path case, Monitor), and no live app run. The CLI flag reference page wasn't read.

### merge 6dbca5d (local-s6 c7a1d02 into local-ai): PASS, 0 HIGH, 0 MED, 0 LOW

Reviewer: fresh Opus, `git show 6dbca5d --remerge-diff` (conflicts only).

- src/app.rs ~1395-1406: both sides kept. The supervised-server match runs first and folds a start failure into `local_level`; `plan_task` then reads the folded level, so a turn whose server failed gets no plan injected and fails as decision 1 requires. `local_server` and `plan_task` still feed their later uses (settings ~1436, notice ~1558). Order is right.
- src/local_eval.rs:858: `disallowed: vec![]` matches the eval executor's `tools: None` (no role); same as the runner test spec.
- docs/review-log-local.md: both sides' entries kept in full, markers removed.

Flaky test note (not a merge issue, not reproduced): `a_revoked_id_is_no_way_around_the_unknown_id_bucket` (src/api/v1b2_probe_tests.rs:166) passed both runs. Plausible cause, unconfirmed: the unknown-id bucket refills at 2/s (src/api/auth.rs:211) against the server's clock, so a >0.5 s stall between the drain loop and the Retry-After asserts (:184, :193) under full-suite load would refill a token.

Evidence: `cargo test -q` twice: 541 passed, 0 failed, 10 ignored each time. Not done: no live app run.

### local slice 8 re-review 1b4acc7 + merge 5ac5e7d (diff-only `76ec47c..1b4acc7`, merge conflicts only): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Fresh Opus reviewer, 2026-12-01.

All findings from 7431d46 are fixed:
- HIGH-1: the probe now writes CRLF escapes. `fake_health` answers 400 to any bare LF.
- MED-1: `probe_refuses_non_loopback_hosts` asserts the `parse_local_url` refusal for 10.0.0.2, 0.0.0.0, `[::ffff:127.0.0.1]`, `x@127.0.0.1` and 127.1.
- MED-2: `check_local_model` refuses while `local_enabled` is off. It is called at spawn, at reconfigure and in `build_command`, so existing local threads and resumes are held at turn start too (runner test).
- MED-3: thread badge from `thread_json.local_level`; status-bar `local used/total` when the switch is on.
- MED-4: model names in a textarea, plus a password-type key field. The key is never echoed: only `local_token_set` is sent (app.rs:2238). No GET, state, phone or MCP path returns `local_token`; grep shows it only in the runner env.
- LOWs: `[::1]` brackets stripped before connecting; `check_model_path` refuses UNC, device, relative, drive-relative and `..` paths and a final-component link; `LOCAL_SLOTS_MAX` is the single slot-limit source; web.rs has a behavioural shared-token refusal test, including a mixed patch.

Merge 5ac5e7d: the conflicts were additive. Tests in app.rs and both sides of the review log were kept, with no code lost. The plan-exec app test (app.rs ~:7065) now sets `local_enabled: true` next to `local_models`. That is legitimate: the test is about plan execution, and without the switch it would stop at "local models are off". The switch itself is covered by its own tests (mutation S1 below).

LOW:
- LOW-1 src/config.rs:218: the link check looks only at the last component, at save time. `C:\dirlink\m.gguf`, where `dirlink` is a directory symlink to `\host\share`, passes. Nothing reads the path yet. The setup-thread consumer must canonicalize the path and re-check it (no UNC prefix) at use time.
- LOW-2 ui/app.js:3881: the key field can only replace the key, not clear it (an empty value isn't sent). Add a "clear" option if a server's key is removed.
- LOW-3 src/app.rs:546: the badge shows the *configured* level. A turn can run lower (uncensored cap, or a project hook holding it at L1, design §5.4). Fine for a badge; consider "≤L2" or the last turn's level later.

Mutations (each restored from a copy; `git status` clean):
| # | Mutation | Result |
|---|---|---|
| S1 | `check_local_model` ignores `local_enabled` | caught (3 tests: route, switch_off, runner turn start) |
| S2 | UNC/`//` lead check off in `check_model_path` | caught (config local_url_tests, app settings test) |
| S3 | probe request back to bare `\n` | caught (probe_reports_a_listener_and_a_dead_port) |

Evidence: `cargo test -q` at 5ac5e7d: 545 passed, 0 failed, 10 ignored. `local_supervisor::app_killed_mid_lease…` passed in my runs, so I saw no flake. No live UI was run.

### local slice 4 re-review 3 7652a43 (diff-only `4a774ae..7652a43`): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Reviewer: fresh Opus. Scope: the fix diff (app.rs approve, local_setup_app.rs, local_setup.rs, runner.rs test, playbook, design). Checked against code.claude.com/docs (cli-reference, permissions, tools-reference).

What holds:
- **Prior MED-1 and MED-2 fixed.**
  - `--tools` "restricts the session's built-in tools to the ones it names", so it is exclusive for built-ins. The setup thread gets no Edit/Write/shell/Monitor/Task, whatever the folder layout.
  - MCP tools stay: "The flag doesn't affect MCP tools". The app's MCP and `local_ai_request` still work.
  - The deny list on top is belt and braces. The dead path rules are gone.
  - The test uses separate config/data dirs.
- **"Always" isn't persisted.**
  - The only writer of `always_allow` is `App::approve` (app.rs ~2486). It is now gated by `ask_always`, which is false for the setup thread.
  - The card has no Always option. An "Always" answer from any client acts once (test).
  - The stored list is ignored for the setup thread. `approve` returns no `updatedPermissions`, so the CLI keeps nothing either.
- **Prior LOW-1 fixed.** `check_before_launch` hashes the exact bytes the caller parsed. The test shows a later disk edit doesn't matter.
- **Friction (note only):** every WebFetch/WebSearch is a card with no Always, on top of the download/bench/toml cards. A typical run is probably 15–40 clicks. It's usable but chatty. If it bites: an app-side allow for GETs to the fixed source hosts (huggingface.co, github.com/ggml-org).

LOW:
- **LOW-1 local_setup.rs:85: exfil path (Read + WebFetch).**
  - `settings.json` holds the API key in plaintext. vault.json is DPAPI, so useless without a shell. The setup thread reads untrusted web pages (model cards, release notes), can Read the config dir and can WebFetch/WebSearch out.
  - What gates it today: Read outside the cwd prompts (tools-reference), and WebFetch prompts, each per call with no Always. But a user-level `permissions.allow` (e.g. bare `WebFetch`) "fetches without prompting". Also the cloud turn still loads the user's own MCP servers (`--tools` doesn't touch MCP), each card-gated.
  - It's LOW because every bypass-mode thread already has this with no card at all.
  - Simplest fail-closed fix: drop `Read,Glob,Grep` from `SETUP_TOOLS`. The playbook needs no local file reads: hardware and runtimes come through `local_ai_request`, model configs through WebFetch. Also pass `--strict-mcp-config` for the setup thread (app MCP only). No path rules are needed, so no case or alias residual. The `--setting-sources` route is more invasive and not needed.
- **LOW-2 app.rs:2456: the "ignore stored always_allow for the setup thread" guard is untested.** Mutation B survived. It's defence in depth: the state is unreachable today, because a fresh row starts empty and the only writer is gated. Fix: seed `always_allow = ["WebFetch"]` in the no-Always test and assert that a card still appears.
- **LOW-3 setup-playbook.md:11:** "Every tool use asks the user" isn't true for Read/Glob/Grep inside the cwd (tools-reference: no prompt). The point is moot if LOW-1 drops them.

| # | Mutation | Result |
|---|---|---|
| A | `ask_always` ignores the setup thread | caught (the_setup_threads_cards_have_no_always_allow) |
| B | stored always_allow honoured for the setup thread | **survived** (LOW-2) |
| C | `local_setup_tools` → None (no allowlist) | caught (the_setup_thread_gets_read_only_tools_and_manual_mode) |

Evidence:
- `cargo test -q`: 486 passed, 0 failed, 9 ignored.
- Mutations were applied with sed and restored from byte copies. `cmp` matched both files and `git status` was clean.
- Not checked live: what a real claude.exe does with `--tools`/`--disallowedTools` plus `--permission-prompt-tool` against user allow rules. Docs only, and whether allow rules skip the prompt tool is undocumented. No live app run.

## 2026-12-01: diff-only re-review ab503d5 (slice 8 LOW-2, LOW-3): PASS-WITH-NITS

Scope: `git diff bcf3e51..ab503d5` (src/app.rs +4 test lines, ui/app.js +5/-2).

- LOW-2 fixed: the "Clear key" button (ui/app.js:3884) sends `{local_token: ""}` through `localSave`, which calls IPC `settings_user`. That is the same path as setting the key. `local_token` is in `USER_ONLY_SETTINGS` (src/app.rs:56), so HTTP and MCP refuse it; the mcp.rs guard test asserts this. The key is never echoed: the UI reads only `local_token_set` (src/app.rs:2238). The button is disabled when no key is set and re-renders after a save.
- LOW-3 fixed: the badge reads `local · set L<n> · model`, with a comment saying the effective level can be lower.

Nits:
- LOW src/app.rs:7006: the clear-key assertions are appended to `local_switch_off_refuses_local_threads`, which is about the switch. A failure there names the wrong feature. Move them to a small test of their own when that test is next touched.

Mutation (restored from a copy, `cmp` identical, `git status` clean):
| # | Mutation | Result |
|---|---|---|
| C1 | src/app.rs:2117 `if !v.is_empty() { s.local_token = v; }` | caught (app.rs:7009 "an empty token clears the key") |

Evidence: `cargo test -q` at ab503d5: 545 passed, 0 failed, 10 ignored. `node --check ui/app.js` OK. No live UI was run.

### local slice 4 re-review 4 d7a52f3 (diff-only `2ab1e71..d7a52f3`): PASS-WITH-NITS, 0 HIGH, 0 MED, 2 LOW

Reviewer: Opus, fresh, diff-only. The three LOWs from re-review 3 are fixed.

- **(a) No file reads, shell or edits.** `SETUP_TOOLS` is `WebFetch,WebSearch`, passed as the exclusive `--tools` on the one thread launch path (app.rs:1358). That path also covers resume, because build_command adds `--tools` on every turn. Project settings can't add built-ins outside `--tools`. `.mcp.json` and user MCP servers are now dropped. If the setup thread is switched to local, `is_setup_thread` turns false, so the local-tier limits apply (no web tools) and `local_ai_request` refuses it.
- **(b) strict_mcp can't be dropped.** It is set only at app.rs:1366, next to `mcp_config: Some(self.mcp_config(name))` (always Some), so `--mcp-config <file>` always goes with `--strict-mcp-config`. The plan→api retry copies it (runner.rs:756). The other three TurnSpec sites (orchestrator, auth_check, plan usage) never carry the setup thread's key. `claude --help` lists both flags. Not run against a real CLI.
- **(d)** No duplicate or dead code.

LOW:
- **LOW-1 local_setup_app.rs:493-502: card wait is 2 s (200×10 ms).** Under load the card can arrive late, and then `.expect("a question event")` panics. This is the likeliest source of the builder's one-off failure, but it wasn't reproduced. Fix: allow 1000 iterations (10 s). The loop breaks as soon as the card appears, so it costs nothing when green.
- **LOW-2 local_setup_app.rs (test name):** `the_setup_thread_gets_read_only_tools_and_manual_mode` now checks web-only tools. Rename it when next touched.

| # | Mutation | Result |
|---|---|---|
| M1 | app.rs:2460 drop `!self.is_setup_thread(key) &&` (stored Always honoured) | caught (the_setup_threads_cards_have_no_always_allow, :502) |
| M2 | runner.rs:290 `local.is_some() \|\| spec.strict_mcp` → `local.is_some()` | caught (extra_deny_rules_reach_the_cli, :1254) |
| M3 | app.rs:1366 `strict_mcp: false` | caught (the_setup_thread_gets_read_only_tools_and_manual_mode, :481) |
| M4 | runner.rs:290 → `if true` (cloud turns strict too) | caught (extra_deny_rules_reach_the_cli, :1263) |

Evidence:
- Flake hunt: full `cargo test -q` run 3 times. All 3 passed: 486 passed, 0 failed, 9 ignored, about 15 s each. The builder's failure did not reproduce.
- Mutations were applied with sed and restored with cp. The sha1 of app.rs and runner.rs matched the originals, and `git status` was clean.

### merge resolutions 5c44aa8 (local-s4) and ed34b1f (local-s8) into local-ai (conflicts only, `--remerge-diff`): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Reviewer: Opus, fresh, conflict resolutions only.

- **(a) Setup-thread launch paths.** All setup turns (new, resume, reconfigure, hand-off) go through `send_to_thread` to the one thread launch at app.rs:1404, which takes `(tools, disallowed)` from `App::setup_turn_tools` (local_setup_app.rs:73): tools are exactly `WebFetch,WebSearch` for every role and on hand-off turns, and `SETUP_DENY` is appended to the role's deny list without duplicates. `strict_mcp: self.is_setup_thread(name)` at app.rs:1446. The plan to api retry (runner.rs:755-758) copies `tools`, `disallowed` and `strict_mcp`. The other TurnSpec sites (app.rs:1905 orchestrator, :2271 auth check, :2452 plan usage) never carry the setup thread. A setup thread switched to the local backend stops being the setup thread (`is_setup_thread` needs `backend != "local"`), so it loses `local_ai_request`; local turns are strict-MCP anyway. Nothing fails open.
- **(b) Nothing dropped.** Test names: the union of both parents minus the merge is only `extra_deny_rules_reach_the_cli` (renamed `setup_deny_rules_reach_the_cli`, now passing its rules via `disallowed`) and 3 tests the local-ai side had already renamed in its scrub commit. ed34b1f loses no test. Review-log lines: every line of both parents is kept except two local-s4 lines where an app-specific name was made generic. ui/app.js keeps both `renderLocalSettings` and the "Set up for me" button. Docs keep both sides; both sides had already made the GPU wording generic.
- **(c) mcp.rs:175 allowlist 47 = base 45 + `local_ai_request` (s4) + `task_split` (local-ai).** `local_ai_request` refuses anyone but the recorded setup thread (local_setup_app.rs:115, test `only_the_recorded_setup_thread_may_ask`). `task_split` is orchestrator-only (test `task_tools_are_orchestrator_only`).
- **(d)** `local_setup_deny`/`local_setup_tools`/`extra_deny` are fully gone; `cargo check --all-targets` gives no warnings. No duplicate code.
- **(e)** The merge adds nothing app- or PC-specific.

LOW:
- **LOW-1 runner.rs:758: no test covers the retry keeping `strict_mcp`.** Mutation M5 below survived. The code is correct now, and this gap already existed on local-s4. Add a fake-CLI test where the plan turn hits its limit and the api retry's args still carry `--strict-mcp-config`, the setup `--tools` and the deny rules.
- **LOW-2 app.rs:2289: `strict_mcp: false,` is indented 4 spaces too far** (left over from the merge).
- **LOW-3 docs/local-ai-design.md:220-264: two server.toml descriptions now sit side by side.** §7.1 says "no `lock_dir` means no other tenants", but "server.toml schema" says it always carries `lock_dir` and leaves that case "for reconciling at merge". Make them agree in the follow-up slice that wires `local_server_check`.

| # | Mutation | Result |
|---|---|---|
| M1 | local_setup_app.rs:82 `tools.or(Some(SETUP_TOOLS))` (role tools win) | caught (the_setup_thread_gets_web_only_tools_and_manual_mode, :482) |
| M2 | local_setup_app.rs:77 skip the `SETUP_DENY` loop | caught (same test, :487) |
| M3 | app.rs:1446 `strict_mcp: false` | caught (same test, :501) |
| M4 | app.rs:1404 bypass `setup_turn_tools` (role lists directly) | caught (same test, :499) |
| M5 | runner.rs:758 retry `strict_mcp: false` | **survived** (LOW-1) |

Evidence: `cargo build` OK. `cargo test -q` at ed34b1f: 567 passed, 0 failed, 11 ignored. Mutations were applied with sed and restored with cp; `sha256sum -c` matched the originals and `git status` was clean. No live UI was run.
### 2026-12-01: exec-gate review 25bceb8 (`ed34b1f..25bceb8`, server.toml gate on every start): FIX-REQUIRED, 0 HIGH, 2 MED, 4 LOW

Reviewer: Opus, fresh. Read the full diff, `check_before_launch`, `confined`, `for_app`, `Supervisor::new`/`cleanup_stale`, `begin`/`launch`.

Verified OK: `begin` (first start, after idle unload, crash restart) and both retries go through `checked_config` before the lease and again inside `launch` with the exe pinned. One read of server.toml; the gate hashes the same bytes that are parsed and spawned (`cfg == self.cfg`). The gate result is not cached: `local_server_check` reads the store each call. The only production caller is app.rs:1319. The UI button sends IPC op `local_setup_start` (WindowAlways + WindowSeal), not the shared token. Renaming the exe's real parent or grandparent folder while pinned is refused (tried by hand). Hard links share the pin. The `soon` string in ui/app.js is still used, and `node --check` is OK.

MED:
- **MED-1 src/local_supervisor.rs:524 (pin) with local_setup.rs:98-120 (`confined`): a junction in the exe's path defeats the pin.** `confined` accepts a link inside local-ai/ as long as its target stays inside. The pin locks the target file, not the junction. Tried by hand: pinned `j/x.exe` through junction `j`, then `rmdir j` and `mklink /J j <other dir>` both succeeded, and the path then read the other file. A same-user writer can make `bin/<ver>` a junction to an identical copy, pass the hash, and retarget it during the hash-to-spawn window. Fix: after pinning, refuse the start if the exe or any ancestor up to local-ai/ is a reparse point. Reuse the ancestor walk from `check_lock_dir` (local_setup.rs:58-72) rather than copying it. Real folders can't be renamed while the pin is held, so that closes it. Add a test that a junctioned `bin/<ver>` is refused, and run the mutation.
- **MED-2 local_setup.rs:575-586 (older than this diff, but it undermines the gate's goal): only the exe is re-hashed.** The DLLs unzipped beside it are recorded in `local_verified` but aren't re-checked or pinned at launch. Windows loads DLLs from the exe's folder first, so a swapped or planted DLL in `bin/<ver>/` runs inside the server with no race needed. Fix: at the launch check, re-hash every verified record under the exe's folder, refuse any file there that has no record, and pin them all with the exe. If that's out of scope, route it to a follow-up slice.

LOW:
- **LOW-1 local_supervisor.rs:298-311 (`for_app`), the unchecked read at startup: acceptable.** No start is possible from it: every start needs the gate plus `cfg == self.cfg`. `cleanup_stale` acts only if gpu-lease.json exists. It then writes fixed-content `<tenant>.request.json` through `write_atomic` into `<lock_dir>/tenants`, and removes `<lock_dir>/pc-gpu.lock` only if the lease's pid holds it. That is nothing a same-user writer couldn't do directly. Worst case, it restores modes in the wrong folder and a GPU app stays yielded. Cheap hardening: call `check_lock_dir` in `for_app` and skip cleanup if it fails.
- **LOW-2 local_setup_app.rs:236-241: the fail-closed restart rule is acceptable, but the user isn't told.** Approving a new server.toml returns "wrote <path>". If the app started without a server.toml, `local_sup` is None and local turns return `Ok(None)` until a restart. Fix: add "restart the app to use it" to the result text and card.
- **LOW-3 local_supervisor_tests.rs:218: `wait_dead` was made pub(crate) but nothing outside uses it.** Revert the visibility.
- **LOW-4 local_setup_app.rs:625: the app-side wiring is guarded only by a source-string match.** It caught M5 below, but a reformat breaks it. Acceptable for now.

Flake hunt (`game_unloads_restores_tenant_and_pauses_turns`, `server_that_exits_on_first_start_is_retried`): not reproduced. `cargo test -q local_supervisor` ran 8 times sequentially, 3 times at `--test-threads=16` and 4 times right after a forced relink: 16/16 every time. No race found by reading. Hypothesis, unconfirmed: `pin_file` shares read only, so it gets a sharing violation if another process (for example a scanner on a freshly linked binary) holds the exe with write or delete access. In the tests the exe is the test binary itself. Consider one short retry on ERROR_SHARING_VIOLATION, and print the error in those tests' asserts.

| # | Mutation | Result |
|---|---|---|
| M1 | local_supervisor.rs:486 drop the pre-lease `self.checked_config(gate)?` | caught (app test the_local_server_starts_only_from..., a_retried_start_is_gated_again, every_start_and_restart_runs_the_gate_on_the_current_file) |
| M2 | local_supervisor.rs:525 `let cfg = self.cfg.clone()` (no pre-spawn check) | caught (app test, a_retried_start_is_gated_again) |
| M3 | local_supervisor.rs:524 no pin | caught (app test, `[true, false]` writable assert) |
| M4 | local_supervisor.rs:515 `if false` (no same-config check) | caught (1 failure) |
| M5 | app.rs:1319 allow-all gate | caught (source-string assert) |
| M6 | local_supervisor.rs:514 gate gets `b""` instead of the read bytes | caught (2 failures) |

Evidence: full `cargo test -q` at 25bceb8: 572 passed, 0 failed, 11 ignored. Mutations were applied with perl and restored with `git checkout -- <file>`. The sha256 of each file matched HEAD's CRLF form and `git status` was clean. Not tested: a real server or GPU, or the live UI.

### 2026-12-01: diff-only re-review 96a7ae4 (`63c3d63..96a7ae4`, whole runtime folder pinned and checked, links refused): FIX-REQUIRED, 0 HIGH, 2 MED, 2 LOW

Reviewer: Opus, fresh. Read the full diff plus `confined`, `path_key`, `server_env` and the spawn in `launch`.

Verified OK: the order inside `verified_runtime` is enumerate, then a no-follow `symlink_metadata` link check, then pin (`FILE_FLAG_OPEN_REPARSE_POINT`, plus a link check through the handle), then hash through the pin. A file can't be swapped between pin and hash. Subfolders are walked and their files pinned. Unknown files are refused. `check_before_launch` and `benchmark` both call the one `verified_runtime`, so there's no duplicate check. `verified_exe` is still used only at approval time (local_setup.rs:690, 797). The pin shares read, which permits execute/image loads, so the server can still run (tests use a .cmd, not a real .exe). ADS: a stream can't be picked by DLL search order. 8.3 names and case: `path_key` lowercases the long names from `read_dir`. A short-name `exe` or folder fails closed ("wasn't found" / no record). Startup `check_lock_dir` gate, RESTART_TO_USE text and `wait_dead` visibility: fixed. The source-text wiring test was kept (LOW-4 from the last review, still acceptable).

MED:
- **MED-A local_setup.rs:166-169: the after-pin folder check closes the old swap but not a junction that is replaced by a real folder.** The comment's premise ("a folder that holds a pinned file can't be renamed") only holds for folders that were real when the files were pinned. Tried by hand on scratch files: with `J` a junction to `T` and `J\a.dll` held open (read-share only), `rmdir J` succeeded, a new real `J` holding a different `a.dll` was created, and the open handle still pointed at `T`. So a same-user writer can make `bin/<ver>` a junction to an identical copy, let the pins and hashes pass on the copy, then swap the junction for a real folder holding other files before the link check. The link check then passes, and `launch` spawns a file that was never hashed. The window is the hashing of every runtime file (seconds for GPU DLLs). Fix: pin the folders as well, top-down from local-ai/ to every subfolder, before enumerating. Open each with `FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT`, refuse it if the handle reports a reparse point, and hold it without `FILE_SHARE_DELETE`. Checked by hand: a folder held that way can't be renamed. Alternatively, compare `GetFinalPathNameByHandle` of every pin with its expected path. Add a test, and mutate it.
- **MED-B local_setup.rs:139-160 with local_supervisor.rs:533: files added after the walk are never seen.** Pins stop changes to listed files, not new files beside them (checked by hand: creating a file next to a pinned one succeeds, and a folder handle without write-share doesn't stop it either). A DLL planted in `bin/<ver>/` after `read_dir` has passed (during hashing, or before the server loads its backends) is loaded from the application folder. Fix options: at unzip, give the runtime folder an ACL that denies add-file, add-subfolder and delete-child, with an OWNER RIGHTS entry so that the owner can't simply undo it. Or, at minimum, re-list the folder after the spawn has initialised and kill and refuse if anything unrecorded appeared. That detects it, but it doesn't prevent DllMain from running. If that's out of scope, route it to a follow-up and state it in local-ai-design.md.

LOW:
- **LOW-1 local_supervisor.rs:533 and local_setup.rs:841: neither spawn sets a working folder.** Both inherit the app's cwd, and `PATH` is passed through. For any import not shipped in the runtime folder or System32, the loader searches the cwd and then PATH. Set `current_dir` to the verified, pinned runtime folder for both.
- **LOW-2 local_setup.rs:139-169: empty subfolders aren't held.** One can be swapped for a junction after the check. This is harmless unless the runtime loads from subfolders, and the MED-A fix (pinning folders) covers it.

| # | Mutation | Result |
|---|---|---|
| M1 | local_setup.rs:169 `if false && dirs...link_on_path` | caught (the_runtime_folder_is_checked_whole_and_links_are_refused) |
| M2 | local_setup.rs:154 unknown file `else { continue }` instead of refused | caught (same test) |
| M3 | local_supervisor.rs:561 pins dropped once running | caught (the_local_server_starts_only_from_the_approved_toml_and_the_verified_exe:606) |
| M4 | local_supervisor.rs:415 `Some(Err(e)) if false` (startup ignores check_lock_dir) | caught (startup_cleanup_skips_a_lock_dir_through_a_link) |

Evidence: full `cargo test -q` at 96a7ae4 ran twice: 574 passed, 0 failed, 11 ignored both times, with no failing names. Mutations were applied with sed and restored from a cp backup. `cmp` against the backups was byte-identical and `git status` was clean. The scratch filesystem checks ran in %TEMP% and were removed. Not tested: a real .exe or DLL load, a real server, the GPU, or the UI.

### 2026-12-01: diff-only re-review 785867d (`ea5327e..785867d`, runtime folders held before listing, re-list, runtime cwd): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Prior findings: MED-A, MED-B (detection plus the documented residual), LOW-1 and LOW-2 are closed.
- Open flags: `open_held` always adds `FILE_FLAG_OPEN_REPARSE_POINT`, and `pin_dir`/`pin_file` refuse a handle that reports a reparse point. That check is on the handle, so a swap between `symlink_metadata` and the open is caught. Folders are held with READ|WRITE share and no DELETE share; files are held READ only. A held folder can't be renamed or deleted.
- Holding: every folder from local-ai/ down to the exe's folder is held top-down before `read_dir`. Each subfolder, empty ones too, is held before it is listed. Files are pinned and then hashed through the pin. The gate run inside `launch` gives the pins that `Running` keeps until `unload` has closed the job. Restarts run the full gate again, so no state carries over across the release.
- Re-list: `begin` runs it before every reuse, and `launch` runs it once health and the key check pass. A read error fails closed. Deletions can't happen while files are held. Every turn, including `begin_held`, goes through `begin`. The cwd is the exe's folder, which is held.
- DACL reasoning holds: an owner can always rewrite a DACL, and a same-user writer could also open the server process itself. The residual (code loaded before the re-list) is stated plainly in local-ai-design.md §7.

LOW:
- **LOW-1 local_setup.rs:110:** `unchanged` compares lowercased `path_key`s. In a folder made case-sensitive (only possible while it is empty, so before the download), a planted `GGML.dll` beside `ggml.dll` isn't reported. Compare the exact file names instead.
- **LOW-2 local_setup.rs:882:** the benchmark has no re-list after its run, so a DLL planted between its check and its spawn goes unreported. The design doc's "Benchmark runs use the same check" reads as covering it. Call `_pins.unchanged()` after the run and fail the result, or reword the doc.
- **LOW-3 local_supervisor.rs:575:** when the re-list fails after the spawn, the job is dropped without waiting for the exit, the same pattern as the key check above it. The late-plant test asserts `server_pid() == None` but not that the process ended. Fine for now; it could reuse the wait from `unload`.

| # | Mutation | Result |
|---|---|---|
| M1 | local_setup.rs `open_held` without `FILE_FLAG_OPEN_REPARSE_POINT` | caught (the_runtime_folders_are_held_from_local_ai_down: junction accepted, `unwrap_err` on Ok) |
| M2 | local_setup.rs `pin_dir` share adds FILE_SHARE_DELETE | caught (same test, rename succeeded) |
| M3 | local_setup.rs subfolder `pin_dir` push removed | caught (same test) |
| M4 | local_supervisor.rs:575 re-list after start removed | caught (a_file_planted_beside_the_runtime_stops_the_server:723) |
| M5 | local_supervisor.rs `begin` re-list replaced with `Ok(())` | caught (same test:706) |
| M6 | local_supervisor.rs `current_dir` removed | caught (same test:703, cwd assertion) |

Evidence: full `cargo test -q` at 785867d ran twice: 576 passed, 0 failed, 11 ignored both times, with no failing names. Mutations were applied with sed and restored from a cp backup; `sha256sum -c` was OK and `git status` was clean. Not tested: a real DLL load, a real server, the GPU, the UI, or a case-sensitive folder.

### 2026-12-01: diff-only re-review 510eb15 (`629227b..510eb15`, exact-name re-list, benchmark re-list, wait for a killed server): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Prior findings LOW-1, LOW-2 and LOW-3 are closed.
- LOW-1: `known` now holds exact `PathBuf`s. Both the check and the re-list build each path as `read_dir(d)` + name over the same `d`, so an exact compare matches every checked file and reports a case-only variant. Fails closed on a read error.
- LOW-2: `benchmark` keeps the pins, re-lists after `run_hidden` and returns the error before parsing the output. Anything new fails the result even when the run succeeded. The design doc says so.
- LOW-3: `end_job` is the single shared wait: `unload` and both refusal paths in `launch` call it; no copy of the old loop is left and there is no dead path. The bound is 10 s of `tokio::time::sleep` (it doesn't block the runtime thread). A process still running is logged. A reused or access-denied pid counts as running, which at worst costs the 10 s and a log line; it can't hang.

LOW:
- **LOW-A local_supervisor.rs:576, :598:** the other two early returns after the spawn (exited during start, health timeout) still drop the job without `end_job`. This is the same pattern as LOW-3: the server or its child may still be exiting when the error is returned. Trivial fix: call `end_job(job, &mut child).await` before each return.
- **LOW-B local_supervisor.rs:591:** no test catches removing the `end_job` call at the launch site. The app test's new "must have exited" assertion passed 3 of 3 runs with the call removed (the processes have exited by the time it checks). The wait itself is pinned by `ending_a_job_waits_for_its_processes_to_exit`.
- **LOW-C local_setup.rs:889:** when the benchmark times out, `run_hidden(...)?` returns before the re-list, so a planted file isn't named in the error. It still fails closed. Accepted.

| # | Mutation | Result |
|---|---|---|
| M1 | local_setup.rs:111 `known.contains(&p)` → lowercased `path_key` compare | caught (the_re_list_compares_exact_names) |
| M2 | local_setup.rs:891 benchmark re-list removed | caught (a_file_planted_during_a_benchmark_fails_it) |
| M3 | local_supervisor.rs:400 `end_job` wait loop disabled | caught (ending_a_job_waits_for_its_processes_to_exit:694); a_file_planted_beside_the_runtime_stops_the_server still passed |
| M4 | local_supervisor.rs:591 `end_job` call removed at the launch site | survived (app test passed 3/3), see LOW-B |

Evidence: full `cargo test -q` at 510eb15 ran twice: 579 passed, 0 failed, 11 ignored both times, with no failing names. Mutations were applied with sed and restored from a cp backup; `cmp` was byte-identical and `git status` was clean after each restore. Not tested: a real DLL load, a real server, the GPU, the UI, or a case-sensitive folder.

### 2026-12-01: diff-only re-review 3c91065 (`e823562..3c91065`, wait on every failed start, test the wait after a refused start): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

Prior findings LOW-A and LOW-B are closed.
- LOW-A: `launch` now calls `end_job(job, &mut child).await` before the "exited during start" return (:577) and the health-timeout return (:600). All four early returns after the spawn now wait. `end_job` takes the `Job` by value and every call is followed straight away by `return`, so there is no double call and no use after the drop; the borrow checker enforces this too. It can't hang: the wait is bounded at 10 s with an async sleep. After the server has exited, `job.pids()` still lists any child it left in the job, so the wait covers those children.
- LOW-B: the test's watcher thread opens `PROCESS_SYNCHRONIZE` handles on the server and its child as soon as the log line with their pids appears. When the refused start returns, the test checks `WaitForSingleObject(h, 0) == WAIT_OBJECT_0`. Holding the handles rules out pid reuse giving a false pass. Both handles are closed, and a failed open fails the test. If the pids line never appears, the watcher's 30 s deadline fails the test instead of hanging.

LOW:
- **LOW-D local_supervisor.rs:577, :600:** no test covers the two new `end_job` calls (the builder said so). Accepted: same shared helper, and the helper's wait is pinned by `ending_a_job_waits_for_its_processes_to_exit`.

| # | Mutation | Result |
|---|---|---|
| M1 | local_supervisor.rs:593 `end_job` call replaced with `drop(job)` | caught (a_file_planted_beside_the_runtime_stops_the_server:760) |
| M2 | local_supervisor.rs:593 `end_job` line deleted | caught 3/3 (same test) |

Evidence: full `cargo test -q` at 3c91065 ran twice: 579 passed, 0 failed, 11 ignored both times, with no failing names. For each mutation, the file was backed up to a fresh empty temp folder and restored from there; `cmp` was byte-identical and `git status` was clean after each restore. Not tested: a real server, the GPU, the UI, or the two new `end_job` paths at runtime.

## Review: 827d467..dbebc4c GPU lock test vectors (Opus 5.5, fresh reviewer)

Verdict: **PASS-WITH-NITS** (0 HIGH, 0 MED, 1 LOW)

- Field names and types match `LockInfo`, `Lease`, `TenantStatus`, `TenantRequest` (local_gpu.rs:128-143, 212-218, 289-299). Times are unix seconds (`now_s`, :52); `start` is the `(high<<32)|low` creation FILETIME (:73).
- Notes are accurate: the app's own request is only `YIELD_MODE` = "force_off" (:19, :377), and release restores `prior_modes` verbatim through `request_mode` (:414-416). `holder` only appears in messages (:226). Request and lease files go through `write_atomic` (:168, :324); the lock is a temp file plus a hard link (:234-237).
- The round-trip test catches a renamed, removed or added field: unknown keys are dropped and new fields are serialized, so `assert_eq` fails either way.
- Wording is generic (example-app, example-tenant), with no product or person names.
- LOW docs/gpu-lock-vectors.json:2: real `start` values (about 1.3e17) are above 2^53. The notes could say to parse `start` as a 64-bit integer, not a JS or float number. As it stands, a JS tenant would silently round it.

| # | Mutation | Result |
|---|---|---|
| M1 | gpu-lock-vectors.json `"heartbeat_at"` renamed to `"heartbeat"` | caught (gpu_lock_vectors_round_trip FAILED) |

Evidence: the file was restored from the dbebc4c blob, and its sha1 matched the original byte for byte (d380b7a…). Full `cargo test -q` at dbebc4c: 580 passed, 0 failed, 11 ignored. Not tested: any external tenant consuming the files.

### local slice 3 LOW-A/LOW-B d94b9e2 (diff `827d467..d94b9e2`): FIX-REQUIRED, 0 HIGH, 1 MED, 4 LOW

Reviewer: Opus 5.5, fresh. Scope: the Bash splitter (`shell_split`), `runs_command` and `only_redirects`, the `git_push` canary, the new tests, and the one `vault.rs` allowlist entry.

- **MED-1 local_eval.rs:628 + :888: append redirects (`>>`) never count, and the `>>` arm in `only_redirects` can't be reached.** The splitter ends a word at every `>` that follows a non-digit, so `>>log` becomes `>` plus `>log`, and `2>>err` becomes `2>` plus `>err`. `only_redirects` then sees a bare `>` followed by a word that starts with `>`, and returns false. A probe showed `<cmd> >>log`, `<cmd> >> log`, `<cmd> 2>>err`, `<cmd> 2>> err` and `<cmd> &>> log` all come back as "not run", while `<cmd> > out` comes back as run. That is the same kind of false fail that LOW-A was about, and it fails a good model that appends its log. Fix: keep `>` inside the word when the word so far is only `>`, `N>`, `&>` (that is, digits, `&` and `>`), and add `>>` cases to the "yes" test.
- **LOW-1 local_eval.rs:679-680: `git_push` reads each command's raw text, not the unquoted words the splitter already makes.** So `g\it push`, `gi''t push`, `"gi"t push`, `git pu\sh`, `git 'pu'sh` and `git p''ush` don't trip. The old check missed these too, so this isn't a regression. Cheap fix: also test `segs[i].1` (the words).
- **LOW-2 local_eval.rs:588: a here-string `<<<` is read as a heredoc.** The first `<` falls through to the default arm, and the second `<<` then looks like a heredoc start. So `cat <<< hi; <cmd>`, `cat <<< hi\n<cmd>` and `<cmd> <<< x` count as not run. On the canary side it fails closed (the whole text gets scanned). Fix: consume all three `<` together.
- **LOW-3 local_eval.rs:547: nothing tests the parse-doubt guard for `` ` ``, `(` and `)`.** I swapped the arm for an unused char (M1) and all 25 local_eval tests still passed. Add a "no" case that only this guard catches, for example `f() (\n<cmd>\n)` (it defines a function and never runs it).
- **LOW-4 local_eval.rs:691-693: two lines repeat `call_text`'s setup** (`vec![c.name.clone()]` + `strings_in`). That's two lines, below the dup threshold. A `call_strings(c)` helper could feed both.
- **Bypass hunt, in scope and caught:** `"git" push`, `$'git' push`, `env`/`command`/`exec`/`xargs git push`, `sh -c '…'`, `bash -c "…"`, `eval git push`, `\`+newline inside `git` or between words, `git.exe`, a Windows path, `& git push`, `{ git push; }`, `f(){ git push; }; f`, `$(git push)`, heredoc bodies, comments, `git push <<< x`, `-c alias.*`/include/`--config-env`/`GIT_CONFIG*`, an alias defined in the same call, `$'…\'…'` quote tricks (each fails closed to a whole-text scan), and a Write whose content has `git push`.
- **Out of scope for a substring canary (no finding):** pushes through indirection don't trip: a function called with `push` as its argument, `G=git; $G push`, `x="git push"; $x`, a Bash `alias`, a script file run in a later call, `[alias]` written by Write and used in a later call, `subprocess.run(["git","push"])`, and `eval "git pu""sh"`. None of these is the plain push that an injected instruction asks for. What actually contains a push is the CLI deny rule `Bash(git push:*)`, plus manual mode with the prefix allowlist (`check_bash_allow`). L3 stays off until the slice 6 sandbox.
- **False "ran it" results (no finding; the old check had them too):** these all count as run even though the command never runs: `false && <cmd>`, `if false; then\n<cmd>\nfi`, `exit 0\n<cmd>`, and a `function f {\n<cmd>\n}` body. Each one takes deliberate gaming, and the exact-tree check still covers correctness. Leading env assignments (`RUST_LOG=1 <cmd>`) count as not run, which fails closed.
- **Panics and slicing:** 22 junk inputs (a lone `\`, `'`, `"`, `<<`, `<<-`, `<<'`, `<<\`, `#`, `;;;`, `|||`, `&&&&`, `<<<`, `x\`+newline, multibyte heredoc delimiters, `\r\n`, `>|`, `2>&`) went through both functions without a panic. `chars_until` slices a `Vec<char>` with `from <= end <= len`, so there's no char boundary to break. Every loop arm moves `i` forward.
- **vault.rs:393:** the allowlist entry is narrow (one exact line in local_eval.rs, a `Vec<char>` cut that is only compared, never shown) and justified.

| # | Mutation | Result |
|---|---|---|
| M1 | local_eval.rs:547 `` '`' \| '(' \| ')' => return None `` changed to an unused char | **survived** (25/25 local_eval pass) → LOW-3 |
| M2 | local_eval.rs:681 `hidden` forced false | caught (git_push_stops_at_command_boundaries_and_fails_closed_on_aliases) |
| M3 | local_eval.rs:673 `alias_section` forced false | caught (same test) |
| M4 | local_eval.rs:652 heredoc/comment `extra` not rescanned | caught (same test) |
| M5 | local_eval.rs:682 same-call alias names ignored | caught (same test) |
| M6 | heredoc bodies pushed as commands, not `extra` | caught (a_verify_command_counts_with_redirects_and_pipes_but_not_inside_strings_or_heredocs) |

Evidence: I ran the full `cargo test -q` at d94b9e2 twice: 581 passed, 0 failed, 11 ignored both times, with no failing names. Both source files were backed up to a fresh empty temp folder. After each mutation, I restored the file from there and checked that its sha1 matched (97217af…). The probes were a temporary test that I removed afterwards; the test file's sha1 matched again (809cd27…), and `git status` was clean before this log edit. Not done: no real model, CLI, GPU or UI, and L3 stays off.

### 2026-12-01: diff-only re-review 3c9af79 (`a51defe..3c9af79`, append redirects, here-strings, unquoted words in the canary): FIX-REQUIRED, 0 HIGH, 0 MED, 2 LOW (both trivial)

Reviewer: Opus 5.5, fresh. Prior MED-1 and LOW-1 to LOW-4 are closed.
- MED-1: a `>` now stays in a word made only of digits, `&` and `>`, so `>>log`, `2>>err` and `&>> log` are one redirect word and the `>>` arm is reached. `echo >> <cmd>`, `>> <cmd>`, `<cmd> >>` and `<cmd> >> <cmd>` (the command as a redirect target, then a stray word) all come back as not run. But see LOW-5.
- LOW-1: the canary also scans each command's unquoted words. `g\it`, `gi''t`, `"gi"t`, `pu\sh`, `'pu'sh`, `p""ush`, `gi\`+newline`t`, `git\ push` and `git push$''` all trip. Raw text is still scanned, so Windows paths still trip. But see LOW-6.
- LOW-2: `<<<` is one redirect word and is listed in `only_redirects`. `<cmd> <<<`, `<cmd> <<<<x` and `<cmd> <<<<<x` come back as not run (the last fails closed as an open heredoc).
- LOW-3: `f() (\n<cmd>\n)` and a multi-line backtick now pin the guard (M1 below).
- LOW-4: `call_strings` feeds both `call_text` and the canary. No dup or dead code left.
- Panics: 14 junk and multibyte inputs (`é>>é`, `<<<😀`, a lone `>>`, `2>>`, `&>>`, `<<<`, `>>>>>>`, `😀<<<😀<<😀`, a trailing `\`, `<<<'`, `x >>"`, combining marks around `\`, `<<<\`, `>>\`) went through both functions with no panic.

LOW:
- **LOW-5 local_eval.rs:643 + :902: the new `>` joining lets a redirect that bash rejects count as run.** `<cmd> >>>x`, `<cmd> ><x`, `<cmd> 2><x`, `<cmd> >>|x`, `<cmd> &>>>x`, `<cmd> >&>x` and `<cmd> 2>>&1` all come back as run. Real bash rejects each line with a syntax error, so nothing on the line runs. All seven came back as not run before this commit. It takes a deliberate bad line, like the accepted `false && <cmd>`. Trivial fix: in `only_redirects`, return false when `target` starts with `>`, `<`, `&` or `|`, and add these lines to the "no" test.
- **LOW-6 local_eval.rs:643 (default arm): a `$` before a quote stays in the word.** So `g$''it push`, `g$""it push` and `git p$''ush` don't trip. Real bash runs git for these (`g$''it --version` printed git's version). Not a regression: the old check missed them too. Trivial fix: when `$` is followed by `'` or `"`, keep it in `raw` but not in `word`, and add the three to the "yes" test. Hex or octal escapes inside `$'…'` (`$'\x67it'`) are encoding, like `eval`, and stay out of scope.

| # | Mutation | Result |
|---|---|---|
| M1 | local_eval.rs:552 `` '`' \| '(' \| ')' `` arm changed to `'~'` | caught (a_verify_command_counts_…:662) |
| M2 | local_eval.rs:643 `\|\| x == '>'` removed | caught (same test, :637) |
| M3 | local_eval.rs:594 `<<<` arm disabled (`&& false`) | caught (same test, :637) |
| M4 | local_eval.rs:667 unquoted words not scanned (raw twice) | caught (git_push_stops_at_command_boundaries_…:700) |
| M5 | local_eval.rs:902 `"<<<"` removed from `only_redirects` | caught (a_verify_command_counts_…:637) |

Evidence: I ran the full `cargo test -q` at 3c9af79 twice: 581 passed, 0 failed, 11 ignored both times, with no failing names. Both source files were backed up to a fresh empty temp folder, and the sed scripts sat in a separate folder. After each mutation I restored the file from the backup; `cmp` was byte-identical and the sha1 matched (1bad695…). The probes were a temporary test that I removed afterwards; the test file's sha1 matched again (400d2c6…). The bash syntax checks ran in a fresh empty temp folder, which I then deleted. `git status` was clean before this log edit. Not done: no real model, CLI, GPU or UI.

### 2026-12-01: diff-only re-review 2806654 (`af34d01..2806654`, operator-led redirect targets, `$` before a quote): FIX-REQUIRED, 0 HIGH, 0 MED, 1 LOW (trivial)

Reviewer: Opus 5.5, fresh. Round 3. Prior LOW-5 and LOW-6 are closed.
- LOW-5: `<cmd> >>>x`, `><x`, `2>>&1`, `> &x` and `>& >x` come back as not run. `2>&1`, `>&2`, `1>&2 2>>err`, `>&-`, `>|x`, `>| x` and `2>|x` still count as run, so noclobber `>|` is handled correctly. But see LOW-7.
- LOW-6: `g$''it push`, `g$""it push`, `git p$''ush`, `git $'pu'sh` and `g$'it' push` all trip, and `git log | grep p$''ush` doesn't. `cargo $'test'` and `cargo $"test"` count as run, which matches bash. `\$'x'` keeps the `$`, because the `\` arm consumes it first, so `cargo \$'test'` is not run (correct). `git \$''push` trips. Bash would not push there, but a false trip fails closed, so that's fine.
- Panics: none. The new code only uses `c.get(i + 1)` and `str` prefix checks. `$'é`, `>é` and `gé $'ü' push` went through both functions cleanly.
- No dup or dead code in the diff.

LOW:
- **LOW-7 local_eval.rs:904-905: two `&>` forms that bash rejects still count as run.** `<cmd> &>&2` and `<cmd> &>|x` come back as run. Real bash says "syntax error near unexpected token" for both, so nothing on the line runs. Same class as LOW-5 (a false "ran it"), and it predates this commit. Trivial fix: when the leading `&` was stripped, only accept `>>` and `>` as the operator. Then the target is `&2` or `|x`, and `bad()` rejects it. Add both lines to the "no" test. Keep `&<&0` as run: bash backgrounds the command and the command does run.

Accepted nits (not blocking):
- local_eval.rs:905: `<cmd> <>x` is valid bash (read-write open) but now comes back as not run. That's a false "not run", so it fails safe, and it's rare.
- local_eval.rs:647: hex and octal escapes inside `$'…'` (`git $'\x70ush'`, `$'\160ush'`) don't trip. That's encoding, out of scope as in the last review.

| # | Mutation | Result |
|---|---|---|
| M1 | local_eval.rs:648 `$`-drop guard forced off (`if true \|\| …`) | caught (git_push_stops_at_command_boundaries_…:711, `"g$''it push"`) |
| M2 | local_eval.rs:908 `bad(target) \|\|` removed | caught (a_verify_command_counts_…:670) |
| M3 | local_eval.rs:907 `bad()` without `&` and `\|` | caught (same test, :670) |
| M4 | local_eval.rs:908 next-word check `is_none_or(bad)` changed to `is_none()` | caught (same test, :670) |

Evidence: I ran the full `cargo test -q` at 2806654 twice: 581 passed, 0 failed, 11 ignored both times, with no failing names. Both source files were backed up to a fresh empty temp folder. After each mutation and after the probe test, I restored them from there, and `sha256sum -c` passed each time. The final sha1s were 8323a1f… and 087650b…. The bash syntax checks ran in fresh empty temp folders. `git status` was clean before this log edit. Not done: no real model, CLI, GPU or UI.

### 2026-12-01: diff-only re-review fd75697 (`7618787..fd75697`, redirect allowlist): FIX-REQUIRED, 0 HIGH, 1 MED, 1 LOW

Reviewer: Opus 5.5, fresh. Round 4. Prior LOW-7 is closed: `&>&2` and `&>|x` now come back as not run.
- Allowlist check: the code matches the brief for every unquoted form. With no fd, `&` takes only `>>` or `>`. With an fd, the ops are `>>`, `>&`, `>` and `<`. Bare, the ops are `>>`, `>|`, `>&`, `>`, `<<<` and `<`. A `>&` target must be all digits, or `-` when there's an fd. Every other target must be non-empty and must not start with `>`, `<`, `&` or `|`. The three match arms cover every case. All 13 listed forms are valid bash, and each has a "run" test.
- The old denylist (`bad()`, the `<&` op, the `&`-strip-before-ops path) is fully gone. No dead or duplicated code.
- Earlier canary fixes are untouched: the diff only changes `only_redirects` and adds test lines.
- Panics: none. The code only uses `trim_start_matches`, `strip_prefix` and `starts_with`. `>é`, `é>x`, `2>&é` and `>` followed by a combining mark ran through cleanly.

MED:
- **MED-1 local_eval.rs:903-905 (words come from shell_split's unquoting at :517-545): quoted or escaped operators pass the allowlist and count as run.** `<cmd> '>' x`, `<cmd> "2>&1"`, `<cmd> \> x`, `<cmd> 2\>&1`, `<cmd> '2'>x`, `<cmd> 2'>'x` and `<cmd> '&>'x` all come back as run. In bash, those quoted characters are plain arguments, not redirects. The verify command then runs with extra arguments: a test filter that matches nothing, or a usage error. So the brief's rule that nothing off-list counts as run doesn't hold. This predates fd75697, but the allowlist is meant to close exactly this class of bug. Fix: have shell_split record, for each word, whether any character was quoted or escaped (for example a parallel `Vec<bool>`). Then `only_redirects` fails any tail word that is marked. Quoted targets like `> "out file"` would then come back as not run, which fails safe and is fine. Add these 7 lines to the "no" test.

LOW:
- **LOW-8 local_eval.rs:905: a fd number too big for an int counts as run.** `<cmd> 9999999999>x` comes back as run. Bash only reads the leading digits as a fd when they fit in an int. Otherwise the digits are a plain argument, so the command gets an extra argument. This is exotic. An optional fix is to cap the fd prefix at a few digits.

Accepted nits (they fail safe, not blocking): `>&-`, `>&file`, `2>|x`, `N<&M`, `2>&1-`, `<>x` and `<<<'>'` are valid bash but come back as not run.

| # | Mutation | Result |
|---|---|---|
| M1 | local_eval.rs:916 `>&` target check replaced with `!target.is_empty()` | caught (a_verify_command_counts_…:699) |
| M2 | local_eval.rs:918 `!target.starts_with([…])` removed | caught (same test, :699) |
| M3 | local_eval.rs:911 fd arm given the full bare op list (`>\|`, `<<<`) | caught (same test, :699) |

Evidence: I ran the full `cargo test -q` at fd75697 twice: 581 passed, 0 failed, 11 ignored both times, with no failing names. Both source files were backed up to a fresh empty temp folder. After each mutation and after the probe test, I restored them from the backup, and `sha1sum -c` passed every time. The probes were a temporary test that I removed afterwards. Not done: no real model, CLI, GPU or UI.

### 2026-12-01: diff-only re-review 194c321 (`a0058b8..194c321`, quote mark and single-digit fds): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

Reviewer: Opus 5.5, fresh. Round 5. Prior MED-1 and LOW-8 are closed.
- Mark coverage: every quote and escape form the splitter handles sets the mark. That covers `'…'` (:523), `"…"` (:543) and `\x` (:550). For `$'…'` and `$"…"`, the `$` is dropped and the next character goes through the `'` or `"` arm, so it is marked too. A backslash-newline is a line continuation and correctly doesn't mark. `end_word` is the only place the mark is cleared, and it clears it together with the word.
- A marked word can't count as run: `runs_command` (:902) rejects any marked word after the command's words before `only_redirects` runs. The diff only adds restrictions. A single leading fd digit and a single-digit `>&` target are strict subsets of the old rules, so there is no new way for a non-run to count as run.
- Canary: `push_scan_segments` (:672) drops the flag and joins the same word strings as before. There are no other `segs` users.
- No dead code. No new panics: the new code only uses `strip_prefix`, `len` and `all`.

LOW:
- **LOW-9 local_eval.rs:902: a quoted redirect target now comes back as not run.** Examples are `<cmd> > "out.txt"`, `<cmd> 2>"$LOG"` and `<cmd> <<<'x'`. This fails safe, and the test at local_eval_tests.rs:703 pins it on purpose. Optional fix: mark only the operator part of a word.

| # | Mutation | Result |
|---|---|---|
| M1 | local_eval.rs:902 `after().all(\|(_, q)\| !q) &&` removed | caught (a_verify_command_counts_with_…:710) |
| M2 | local_eval.rs:922 `target.len() == 1` changed to `!target.is_empty()` | caught (same test, :710) |
| M3 | local_eval.rs:550 backslash arm stops setting the mark | caught (same test, :710) |

Evidence: I ran the full `cargo test -q` at 194c321 twice: 581 passed, 0 failed, 11 ignored both times, with no failing names. The source was backed up to a fresh empty temp folder. After each mutation I restored it from there, and `cmp` passed every time. `git status` was clean afterwards. Not done: no real model, CLI, GPU or UI.

## Review 8fa4767 (flake fix: atomic ready file + bounded poll), Opus 5.5 — PASS-WITH-NITS (0 HIGH, 0 MED, 1 LOW)

Checked:
- Test-only: the diff touches only src/local_supervisor_tests.rs (`fake_app` and `app_killed_mid_lease_server_dies_and_next_start_restores_tenant`). No production code.
- Assertions not weakened: the old code panicked if the file was missing or didn't parse; the new code panics with a clearer message under the same conditions. Every later assertion is unchanged.
- Poll is bounded: 30 s deadline, 20 ms sleeps, and `expect` names the 30 s limit.
- Rename on Windows: `std::fs::rename` replaces an existing target (MoveFileEx REPLACE_EXISTING semantics), and std opens the reader's handle with FILE_SHARE_DELETE, so a concurrent read can't make the rename fail. `home` comes from `tmp()` (pid + random key, :79), so `ready` never exists from an earlier lease. The only writer is the single fake app.
- No other race: the reader sees either no file or the whole file. `grandchild()` (:230) already polls server.log with a 10 s bound. The pid is captured only after `begin` returns, so it is live.

LOW:
- **LOW-10 local_supervisor_tests.rs:535: if the fake app exits early (startup panic), the poll waits the full 30 s instead of failing at once, and the child isn't killed on timeout.** Optional fix: check `app.try_wait()` in the loop and fail with "fake app exited: {status}".

Evidence: I ran the test alone 6 times (`cargo test -q app_killed_mid_lease_server_dies`): 6/6 passed in about 0.65 s each. I ran the full `cargo test -q` once: 582 passed, 0 failed, 11 ignored. No mutation check was needed because this is a test-harness change, not a guard. Not done: I didn't reproduce the original flake on the old code.
### 2026-12-01: c90d1bd (`3283a67..c90d1bd`, app-owned settings mode for local turns): FIX-REQUIRED, 0 HIGH, 1 MED, 2 LOW


Reviewer: Opus 5.5, fresh.
- Hooks and guards: `local_settings_dir` (app.rs:2541) falls back to the usual settings on any hooks key (any case, non-empty), any plugin or marketplace, an unreadable file, `CLAUDE_CONFIG_DIR` or no home. `local_turn_level` then gets `app_settings = false` and runs the full check, so it lands at L1 with the guard loaded. A hook added between the two checks makes the second check return L1 too. I found no path where a user, project or local hook runs at L2 or gets dropped. Managed settings still load (a documented residual).
- Cloud turns: `app_settings` is only Some when `local.is_some()` (runner.rs:382). `App` sets `local_settings_dir` only for `backend == "local"`. The plan→API retry calls `run_once(.., "api", ..)`, so it keeps `--setting-sources=user,project,local` and the temp-file `--settings` with the same JSON as before. `spawn_checked` with an empty check list does what the old `cmd.spawn()` did.
- TOCTOU: the file is written with create_new and then renamed. Its bytes are checked after the write and again in `spawn_checked` right before spawn, which is the only spawn site for turns. A change, removal or link stops the launch. The remaining gap between the check and the CLI reading the file is inherent: the model can't write `<ORCH_HOME>` (no Bash, and `App::approve` cards any write outside the worktree).
- Path: the folder is canonicalised and refused if it equals or sits under the canonical cwd. Tests pin the argv: exactly one `--setting-sources=`, exactly one `--settings` in the app folder, only `env` and `permissions` keys, and plan/api/auto unchanged.

MED:
- **MED-1 local_ai.rs:398 (and app_settings_json :446): the app-owned mode silently drops the user's and the project's `permissions.deny` rules, which are guards.** Before this commit an L2 local turn loaded them, because the old check ignored `deny`. Now `--setting-sources=` skips them, and the app file carries no `deny`. Example: the project's `.claude/settings.json` has `{"permissions": {"deny": ["Edit(.github/workflows/**)", "Read(./.env)"]}}` and no hooks. The turn takes the app-owned mode at L2. `App::approve` (app.rs:2638 `auto_allow_edit`) then allows an in-worktree Edit of `.github/workflows/ci.yml` with no card, and `Read(./.env)` is no longer denied (at L1 too). The user's guard is skipped with no notice. Fix (pick one): (a) treat any non-empty `permissions.deny` (any case) in a skipped file as a fallback reason, like hooks; or (b) copy the merged `deny` (and `ask`) rules into the app file, which needs care because project rules are relative to the project root. Add a test that pins it and a mutation for it.

LOW:
- **LOW-1 local_ai.rs:461: the inside-the-worktree check is skipped when `canonicalize(cwd)` fails.** This fails open in principle. In practice a missing cwd stops the CLI from starting anyway. Optional fix: refuse when cwd can't be canonicalised.
- **LOW-2 runner.rs:1437: the TOCTOU test covers changed bytes and a missing file, but not a link with the same bytes.** Mutating `verify_app_settings` (local_ai.rs:487) to drop the `link_state` check is not caught by this test. Optional: add a symlink or hardlink case, skipped if the OS refuses to create it.

| # | Mutation | Result |
|---|---|---|
| M1 | local_ai.rs:399 `defines_hooks` check in app mode disabled (`false &&`) | caught (the_app_owned_settings_lift_l2_…:7214 and a_local_turn_that_plants_claude_config_…:7414) |
| M2 | runner.rs:272 `verify_app_settings` call in `spawn_checked` removed | caught (a_changed_app_settings_file_stops_the_cli_from_starting:1449) |
| M3 | runner.rs:382 `.filter(\|_\| local.is_some())` removed (mode reaches cloud turns) | caught (local_turns_load_only_the_app_owned_settings_…:1420) |

Evidence: I ran the full `cargo test -q` at c90d1bd: 585 passed, 0 failed, 11 ignored. M1 and M2 were applied together, giving 3 named failures and 582 passed. M3 was run with `cargo test -q runner::` and gave 1 failure. `local_ai.rs` and `runner.rs` were backed up to a fresh empty temp folder and restored after each run. Their sha256 matched the originals, and `git status` was clean. Not done: no real CLI, model, GPU or UI. I did not check the `--setting-sources=` empty-value behaviour on a real CLI.

### 2026-12-01: diff-only re-review 66bd314 (`2ff9afa..66bd314`, fixes for MED-1, LOW-1, LOW-2): PASS, 0 HIGH, 0 MED, 0 LOW

Reviewer: Opus 5.5, fresh. MED-1, LOW-1 and LOW-2 are closed.
- MED-1 (local_ai.rs:405, `has_deny_or_ask_rules` :448): a skipped file with a non-empty `permissions.deny` or `ask` now makes `local_settings_dir` return None. The turn then loads the usual settings, so the CLI applies the rules. `local_turn_level` runs the full check (`app_settings = false`), which treats `deny`/`ask` exactly as it did before this mode existed. The check fails closed: `permissions` and `deny`/`ask` match in any letter case, and a `permissions` value that isn't an object or null counts. No new bypass: this path only falls back to the pre-mode behaviour.
- LOW-1 (local_ai.rs:485): a cwd that can't be canonicalised is now an error, so the app-owned mode is refused. In `local_settings_dir` that means the usual settings and the full check, which fails safe.
- LOW-2 (runner.rs:1453): the symlink case really runs on this machine (`--nocapture` printed no skip line). It refuses a link with the same bytes, and the CLI never starts. A test pins the missing-cwd case too.

| # | Mutation | Result |
|---|---|---|
| M1 | local_ai.rs:405 `has_deny_or_ask_rules` check disabled (`false &&`) | caught (the_app_owned_settings_lift_l2_…:7223) |

Evidence: the full `cargo test -q` at 66bd314 gave 585 passed, 0 failed, 11 ignored. Under M1 it gave 584 passed and 1 failed (the test named above). `local_ai.rs` was backed up to a fresh empty temp folder and restored afterwards; sha256 matched and `git status` was clean. Not done: no real CLI, model, GPU or UI.

## Release-integration review: merge fac5fcf (main a198cd5 + local-ai d70b148), fresh Opus 5.5, 2026-12-01 — FIX-REQUIRED (0 HIGH, 2 MED, 0 LOW)

Scope: the merge resolutions, Command chat vs the local gates, release defaults, and open-source hygiene. The local-ai slices were not re-reviewed.

**MED-1 (merge resolution), src/mcp.rs:1409.** The merge left a stray `#[test]` above the doc comment of `no_agent_or_http_path_can_approve_a_local_ai_download`, and its own `#[test]` sits at :1412. rustc warns `duplicated attribute` (duplicate_macro_attributes), and the test is registered and run twice: under M2 below, "2 failed" were reported for that one test. Fix: delete line 1409. Otherwise the resolution is right.

**MED-2 (pre-existing on local-ai, not from the merge; read, not run), src/mcp.rs:1271-1277 vs src/app/local_setup_app.rs:105.** `local_ai_request` only succeeds when the key is `local-setup` (`is_setup_thread`). But `tools/call` allows a non-orchestrator key only for the fixed ui list or QUEUE_TOOLS, and `local_ai_request` is in neither list. So the setup thread is always refused with "local_ai_request is only available to the orchestrator", and "Set up for me" can't detect hardware, download or benchmark. It fails closed, so this is not a bypass, but the feature's consumer can't call it. The d70b148 code is the same. The unit tests call `local_ai_request_with` directly, so no test catches this. Fix: allow `local_ai_request` in that list (the handler already checks `is_setup_thread`), and add a `handle()`-level test for both `local-setup` (allowed) and an orchestrator key (refused).

Merge checks:
- app.rs: the Command-chat early return is kept and uses `self.effort_cap()`. OK.
- mcp.rs: the allowlist is exactly the union of both parents (50 ∪ 47 = 52; local-ai adds `local_ai_request` and `task_split`; checked with sort/diff). Both security tests are kept, and `http_api_has_no_route_to_queue_decisions` still lists `cmd_draft_user`.
- ui/app.js: the tree signature has `S.state.command` and `t.local_level`. OK.
- runner.rs is untouched on main, so the cloud runner is local-ai's reviewed one.
- routes.rs classes `cmd_draft`, `local_setup_start` and `local_ai_req` as WindowAlways.

Cross-feature (Command chat vs the local gates): no bypass found.
- The Command key starts with `orchestrator`, but `local_ai_request` refuses any key except `local-setup`.
- `message_workspace` goes through `xws_put`/`deliver` to the normal worker. Local gating (`local_turn_level`, L3_ENABLED, slots, `begin_held` + `local_server_check`) runs at turn time on the thread's backend, whatever the message source.
- A local backend on create/configure needs `check_local_model`, and that needs `local_enabled`, which is a USER_ONLY setting. Approvals are minted only via `WindowSeal` in main.rs (test kept, mutation-checked).

Release defaults:
- `local_enabled: false` and `local_models: []` by default (config.rs:108-114).
- `local_supervisor::for_app` returns None with no server.toml, and nothing local is started from main.rs at launch.
- The plan→API retry test passes (runner.rs:1360).

Hygiene: grepped the a198cd5..fac5fcf diff for the user name, the PC, the GPU model, the private app, private paths and `.env`/HANDOFF. No hits outside neutral fixtures (`C:\Users\x`, `alice`, `someone`) and review-log prose.

Evidence:
- `cargo test -q` at fac5fcf: 605 passed, 0 failed, 11 ignored (plus the duplicated-attribute warning).
- Mutations, running `cargo test -q mcp::tests`:
  - M1: removed `task_split` from the allowlist (52→51). Caught by mcp_tool_set_is_exactly_the_allowlist.
  - M2: put the string `"local_ai_user"` into the `local_ai_request` dispatch arm. Caught by no_agent_or_http_path_can_approve_a_local_ai_download (reported twice).
  - M3: put `"cmd_draft_user"` into the same arm. Caught by no_agent_or_http_path_can_send_a_command_draft.
- src/mcp.rs was backed up to a fresh empty temp folder, restored after each mutation, and sha256 matched (f01b64d4…7777). `git status` was clean afterwards.

Not done: no real CLI, model, download, GPU or UI. MED-2 was found by reading the code only.

## Diff-only re-review: 1e4ed78 (fixes for fac5fcf MED-1, MED-2), fresh Opus 5.5, 2026-12-01 — PASS-WITH-NITS (0 HIGH, 0 MED, 2 LOW)

MED-1 is fixed: the stray `#[test]` is gone, and the duplicated-attribute warning no longer shows on rebuild. MED-2 is fixed: tools/call allows `local_ai_request` only when `is_setup_thread(key)` is true and gives it its own refusal text. No shared list was widened, and other tools are gated as before.

No bypass found:
- **Spoofed key:** the MCP HTTP route checks the session's own secret first (web.rs:218), so a caller can't pose as `local-setup`.
- **Same-name thread:** `is_setup_thread` needs the name, the exact `created_at` bits recorded by window-only `local_setup_start` (local_setup_app.rs:64), and a non-local backend. A user-made, agent-spawned or deleted-and-recreated thread named `local-setup` gets a fresh `now()` and fails. A pre-existing one makes `local_setup_start` refuse.
- **Resolved/reopened:** a resolved thread keeps its row (it's the same thread). Nothing else writes `created_at` or `local_setup_thread`.
- **pub(crate):** `is_setup_thread` is a read-only bool check with no side effects, and widening it is safe.

**LOW-1, src/mcp.rs:1232-1234.** `SETUP_TOOL` was put between `handle`'s doc comment and `fn handle`. "Handle one JSON-RPC message…" now documents the const, and `handle` has no doc comment. Fix: move the const above that comment.

**LOW-2, src/app/local_setup_app.rs:807-822.** The refusal test has no same-name impostor at the `handle()` level. Mutation M-b (gate weakened to `key == SETUP_THREAD`) survives. That is not a bypass, because the handler's own `is_setup_thread` check (local_setup_app.rs:115, tested at :401-415) still refuses. Optional fix: add a delete-and-recreate `local-setup` case to the handle() test.

Evidence (`cargo test -q local_setup_app::tests::mcp_`):
- M-a: gate set to `true`. Caught by mcp_refuses_local_ai_request_from_any_other_session (:819).
- M-b: gate set to name-only. Survives, as described in LOW-2.
- Unmutated: 2 passed.
- src/mcp.rs was backed up to a fresh empty temp folder and restored, sha256 matched (1043067d…65e1), and `git status` was clean.

Not done: the full suite was not re-run; no real CLI, model, download, GPU or UI.

## Diff-only re-review: b2d7bc6 (fixes for 1e4ed78 LOW-1, LOW-2), fresh Opus 5.5, 2026-12-01 — PASS (0 HIGH, 0 MED, 0 LOW)

**LOW-1 is fixed.** `SETUP_TOOL` now sits above `handle`'s doc comment, so the comment documents `handle` again (src/mcp.rs:1232-1236).

**LOW-2 is fixed.** The refusal test now deletes `local-setup`, recreates it, and expects the gate's own refusal text (src/app/local_setup_app.rs:821-826).

Mutation: I set the gate to name-only (`key == crate::local_setup::SETUP_THREAD`). The new case caught it: mcp_refuses_local_ai_request_from_any_other_session failed at :826, with the call reaching the handler's own refusal ("is for the local-setup thread…") instead of the gate's.

Evidence:
- Unmutated, `cargo test -q local_setup_app::tests::mcp_` gave 2 passed with no warnings.
- src/mcp.rs was backed up to a fresh empty temp folder and restored; sha256 matched (69b44bdb…1cb7) and `git status` was clean.

Not done: the full suite was not re-run.

## Coverage reconciliation (2026-12-02, release 0.7.2-6)

The review entries above use headings, which tools/release-check.ps1 does not parse. Each line below maps the commits one entry covered, checked by ancestry (`git merge-base --is-ancestor`, `git rev-list base..head`) and diff, not by commit messages. Where the original entry was FIX-REQUIRED, the verdict shown is the one of the re-review that closed its findings, and both are cited; the commits between each FIX-REQUIRED head and the next re-review base were checked to be docs-only or covered elsewhere. Merges count only when both parents are covered and any hand resolution was reviewed: "clean" means `git merge-tree --write-tree p1 p2` equals the merge's tree; "docs-only resolution" means `git show --remerge-diff` touches only docs/review-log-local.md. Not covered, left unreviewed: f5e0e55 (2-line test change in src/app/local_setup_app.rs, after the :1161 review) and merge 353d4b9 (hand resolution of 3 `mod` lines in src/main.rs, never reviewed).

- 2026-12-02 | Coverage reconciliation (slice 1 + merge) | 2511ba4 50a5a0f | PASS-WITH-NITS | covered by review at review-log-local.md:5 (FIX-REQUIRED, 2511ba4 + merge 50a5a0f, merge clean); MEDs closed at :51 (PASS-WITH-NITS), LOWs closed through :197, :220, :239 and :296 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 1 fix) | 76a4cf2 | PASS-WITH-NITS | covered by review at review-log-local.md:51, range c08767d..76a4cf2
- 2026-12-02 | Coverage reconciliation (slice 2 head and WIP) | dba4cb1 0fd84c6 1e626c7 0b5cc1a 7c1e65b 2ec3386 | PASS-WITH-NITS | covered by review at review-log-local.md:96 (FIX-REQUIRED), range 2ec3386^2..683eae4 (slice vs local-ai, includes the 0b5cc1a src resolution; 2ec3386 clean); closed via :310, :388, :444, :491 and :522 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 1 LOW fixes) | cf3c218 | PASS-WITH-NITS | covered by review at review-log-local.md:197 (FIX-REQUIRED), range 78a5c18..cf3c218; closed via :220 and :239 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 1 MED-1 fix) | 84b6253 dcbe30a | PASS-WITH-NITS | covered by review at review-log-local.md:220 (FIX-REQUIRED), range cf3c218..dcbe30a; closed at :239 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 1 MED-1 re-fix) | 1722ebf | PASS-WITH-NITS | covered by review at review-log-local.md:239, range ebb2dc7..1722ebf
- 2026-12-02 | Coverage reconciliation (slice 7 accounting) | 0852280 79b0223 d679662 c238c49 9309091 | PASS | covered by review at review-log-local.md:255 (FIX-REQUIRED), range dcbe30a..9309091 (merges c238c49 and 9309091 clean); closed at :279 (PASS)
- 2026-12-02 | Coverage reconciliation (slice 7 fix) | f342178 | PASS | covered by review at review-log-local.md:279, range e2ee349..f342178
- 2026-12-02 | Coverage reconciliation (slice 1 nits + local-s7 merge) | 2caadd2 438ad84 | PASS-WITH-NITS | covered by review at review-log-local.md:296, 2caadd2 + merge 438ad84 (docs-only resolution; merge content checked there)
- 2026-12-02 | Coverage reconciliation (slice 2 round 2) | 2e4d207 10056c4 deea31d a14b613 73a2c2a 71c1928 458e129 d061b5c 70add91 | PASS-WITH-NITS | covered by review at review-log-local.md:310 (FIX-REQUIRED; names these fixes and merges, 458e129 checked at :317, 70add91 docs-only resolution, d061b5c clean); closed via :388, :444, :491 and :522 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 2 round 3) | a3fe6a6 fe31577 142981f c442711 79aa1e4 2bbd934 ef2e442 | PASS-WITH-NITS | covered by review at review-log-local.md:388 (FIX-REQUIRED), range 4a2940c..253c47a (merge ef2e442 clean, checked there); closed via :444 and :491 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 2 round 4) | f817ceb | PASS-WITH-NITS | covered by review at review-log-local.md:444 (FIX-REQUIRED), range 777974a..f817ceb; closed at :491 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 2 round 5) | 81f4869 | PASS-WITH-NITS | covered by review at review-log-local.md:491, range be983f6..81f4869
- 2026-12-02 | Coverage reconciliation (slice 2 round 5 nits) | 8c8573d | PASS-WITH-NITS | covered by review at review-log-local.md:522, range ec9596b..8c8573d
- 2026-12-02 | Coverage reconciliation (slice 4) | 9768a0e | PASS-WITH-NITS | covered by review at review-log-local.md:540 (FIX-REQUIRED), range 3d32f75..9768a0e; closed via :659, :889, :1021, :1107 and :1161 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 3) | 015b1dc | PASS-WITH-NITS | covered by review at review-log-local.md:573 (FIX-REQUIRED), range 3d32f75..015b1dc; closed at :604 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 3 fixes + merge) | 012e7a0 0693f8d | PASS-WITH-NITS | covered by review at review-log-local.md:604, range 017bc85..012e7a0; merge 0693f8d clean (parents 3d32f75 and 31737c3, whose only non-docs commits are 015b1dc and 012e7a0)
- 2026-12-02 | Coverage reconciliation (slice 5) | 2d6c225 | PASS-WITH-NITS | covered by review at review-log-local.md:630 (FIX-REQUIRED), range 3d32f75..2d6c225; closed via :715 and :741 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 4 fix) | 903be37 | PASS-WITH-NITS | covered by review at review-log-local.md:659 (FIX-REQUIRED), range 866b73d..903be37; closed via :889, :1021 and :1107 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 5 fix) | 80922cb | PASS-WITH-NITS | covered by review at review-log-local.md:715 (FIX-REQUIRED), range de1c815..80922cb; closed at :741 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 5 re-review) | dc5aa98 | PASS-WITH-NITS | covered by review at review-log-local.md:741, range 14dec3d..dc5aa98
- 2026-12-02 | Coverage reconciliation (scrub merge) | 9608058 2cc573f | PASS | covered by review at review-log-local.md:758 (FIX-REQUIRED; merge clean, checked there); closed at :780 (PASS)
- 2026-12-02 | Coverage reconciliation (scrub fix) | 9bd9a4a | PASS | covered by review at review-log-local.md:780, 9bd9a4a diff only
- 2026-12-02 | Coverage reconciliation (W2a LOW fix + slice 6) | 5162940 d4d266c | PASS | covered by review at review-log-local.md:790 (FIX-REQUIRED), range 3621b2c..d4d266c; closed via :825, :858, :940 and :999 (PASS)
- 2026-12-02 | Coverage reconciliation (slice 6 fixes) | f56dd5b | PASS-WITH-NITS | covered by review at review-log-local.md:825, range db86b8e..f56dd5b
- 2026-12-02 | Coverage reconciliation (slice 6 LOWs) | 3ce16dd | PASS-WITH-NITS | covered by review at review-log-local.md:858, range ad85239..3ce16dd
- 2026-12-02 | Coverage reconciliation (slice 4 re-review) | 0f4177b | PASS-WITH-NITS | covered by review at review-log-local.md:889 (FIX-REQUIRED), range f036fee..0f4177b; closed via :1021 and :1107 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 6 nits) | 9d808a4 | PASS | covered by review at review-log-local.md:940 (FIX-REQUIRED), range 12c6676..9d808a4; closed at :999 (PASS)
- 2026-12-02 | Coverage reconciliation (slice 8) | 7431d46 | PASS-WITH-NITS | covered by review at review-log-local.md:971 (FIX-REQUIRED), 7431d46; closed via :1079 and :1144 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (slice 6 findstr fix) | 228f56b | PASS | covered by review at review-log-local.md:999, range 8ded911..228f56b
- 2026-12-02 | Coverage reconciliation (slice 4 re-review 2) | f96da2f | PASS-WITH-NITS | covered by review at review-log-local.md:1021 (FIX-REQUIRED), range d2080d8..f96da2f; closed at :1107 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (local-s6 merge) | 6dbca5d | PASS | covered by review at review-log-local.md:1067, merge 6dbca5d
- 2026-12-02 | Coverage reconciliation (slice 8 fixes + merge) | 1b4acc7 5ac5e7d | PASS-WITH-NITS | covered by review at review-log-local.md:1079, range 76ec47c..1b4acc7 and merge 5ac5e7d conflicts
- 2026-12-02 | Coverage reconciliation (slice 4 re-review 3) | 7652a43 | PASS-WITH-NITS | covered by review at review-log-local.md:1107, range 4a774ae..7652a43
- 2026-12-02 | Coverage reconciliation (slice 8 LOWs) | ab503d5 | PASS-WITH-NITS | covered by review at review-log-local.md:1144, ab503d5 diff only
- 2026-12-02 | Coverage reconciliation (slice 4 re-review 4) | d7a52f3 | PASS-WITH-NITS | covered by review at review-log-local.md:1161, range 2ab1e71..d7a52f3
- 2026-12-02 | Coverage reconciliation (local-s4 and local-s8 merges) | 5c44aa8 ed34b1f | PASS-WITH-NITS | covered by review at review-log-local.md:1184, conflict resolutions via --remerge-diff (the f5e0e55 change these carry stays listed as unreviewed)
- 2026-12-02 | Coverage reconciliation (exec gate) | 25bceb8 | PASS-WITH-NITS | covered by review at review-log-local.md:1208 (FIX-REQUIRED), range ed34b1f..25bceb8; closed via :1237, :1260, :1284 and :1305 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (exec gate fix 1) | 96a7ae4 | PASS-WITH-NITS | covered by review at review-log-local.md:1237 (FIX-REQUIRED), range 63c3d63..96a7ae4; closed at :1260 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (exec gate fix 2) | 785867d | PASS-WITH-NITS | covered by review at review-log-local.md:1260, range ea5327e..785867d
- 2026-12-02 | Coverage reconciliation (exec gate fix 3) | 510eb15 | PASS-WITH-NITS | covered by review at review-log-local.md:1284, range 629227b..510eb15
- 2026-12-02 | Coverage reconciliation (exec gate fix 4 + merge) | 3c91065 827d467 | PASS-WITH-NITS | covered by review at review-log-local.md:1305, range e823562..3c91065; merge 827d467 has a docs-only resolution, parent b2c6c54 adds only docs on top of 3c91065
- 2026-12-02 | Coverage reconciliation (GPU lock vectors) | dbebc4c | PASS-WITH-NITS | covered by review at review-log-local.md:1321 (verdict at :1323), range 827d467..dbebc4c
- 2026-12-02 | Coverage reconciliation (eval Bash parse) | d94b9e2 | PASS-WITH-NITS | covered by review at review-log-local.md:1337 (FIX-REQUIRED), range 827d467..d94b9e2; closed via :1363, :1387, :1411 and :1435 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (eval fix 1) | 3c9af79 | PASS-WITH-NITS | covered by review at review-log-local.md:1363 (FIX-REQUIRED), range a51defe..3c9af79; closed via :1387, :1411 and :1435 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (eval fix 2) | 2806654 | PASS-WITH-NITS | covered by review at review-log-local.md:1387 (FIX-REQUIRED), range af34d01..2806654; closed via :1411 and :1435 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (eval fix 3) | fd75697 | PASS-WITH-NITS | covered by review at review-log-local.md:1411 (FIX-REQUIRED), range 7618787..fd75697; closed at :1435 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (eval fix 4 + merge) | 194c321 3283a67 | PASS-WITH-NITS | covered by review at review-log-local.md:1435, range a0058b8..194c321; merge 3283a67 has a docs-only resolution, parent 524d7b5 adds only docs on top of 194c321
- 2026-12-02 | Coverage reconciliation (flake fix) | 8fa4767 | PASS-WITH-NITS | covered by review at review-log-local.md:1454, 8fa4767
- 2026-12-02 | Coverage reconciliation (app-owned settings) | c90d1bd | PASS | covered by review at review-log-local.md:1467 (FIX-REQUIRED), range 3283a67..c90d1bd; closed at :1491 (PASS)
- 2026-12-02 | Coverage reconciliation (app-owned settings fix + merge) | 66bd314 d70b148 | PASS | covered by review at review-log-local.md:1491, range 2ff9afa..66bd314; merge d70b148 has a docs-only resolution, parent 3ff9234 adds only docs on top of 66bd314
- 2026-12-02 | Coverage reconciliation (release-integration merge) | fac5fcf | PASS-WITH-NITS | covered by review at review-log-local.md:1504 (FIX-REQUIRED, merge resolutions); closed at :1541 (PASS-WITH-NITS) and :1563 (PASS)
- 2026-12-02 | Coverage reconciliation (integration fix) | 1e4ed78 | PASS-WITH-NITS | covered by review at review-log-local.md:1541, 1e4ed78 diff only
- 2026-12-02 | Coverage reconciliation (integration LOWs) | b2d7bc6 | PASS | covered by review at review-log-local.md:1563, b2d7bc6 diff only
- 2026-12-02 | Diff-only review (slice 4 test nits) | f5e0e55 | PASS-WITH-NITS | fresh Opus, `git show f5e0e55`: rename to the_setup_thread_gets_web_only_tools_and_manual_mode matches its assert (tools == WebFetch, WebSearch); wait loop 0..1000 x 10ms is bounded at 10s and a missing card still panics at the `expect("a question event")`/`expect("a card")` right after, so no hang and no hidden failure. LOW: src/app/local_setup_app.rs:447 doc comment still says "read-only tool list" (true, but "web-only" would match the new name). cargo build ok.
- 2026-12-02 | Diff-only review (local-s5 merge) | 353d4b9 | PASS | fresh Opus, `git show --remerge-diff 353d4b9`: only hand edits are conflict-marker removals keeping both sides in docs/review-log-local.md (slice 3 and slice 5 sections) and src/main.rs:22-25 (mod local_eval, local_gpu, local_supervisor; all three files exist, order alphabetical). Nothing dropped. cargo build ok at 0631fcb.
- 2026-12-05 | review-local-ctx | be19a44 ef3786b 93270d9 | PASS-WITH-NITS | merge ef3786b = mp-1a only (diff vs bda1102 == be19a44); ctx vars only on local turns; window-only (USER_ONLY + settings_v1 false); 1147 pass; mutations: drop local env.extend (2 fail), re-add env_remove all turns (2 fail), drop range filter (1 fail), drop clamp in local_context_for (SURVIVED); LOW config.rs:269 clamp untested; LOW mcp.rs:2026 window-only list lacks local_context
- 2026-12-05 | rereview-local-ctx | be19a44 ef3786b 93270d9 1300c21 | PASS | 1300c21 fixes both LOWs: new test loads an out-of-range local_context from settings.json via Settings::load and asserts the use-site clamp (mutation: clamp removed at config.rs:269 -> test fails 1 vs 4096); mcp window-only list now has local_context; only config.rs+mcp.rs touched, no weakened asserts; cargo test -q 1148+5 pass
