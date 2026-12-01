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
- **LOW-2 app.rs:2352 vs clients_app.rs:479: `usage_json` adds `local_cost: 0.0` but `v1_usage_json` doesn't.** Pick one shape for both (or drop the constant). Shape changes are additive only: new `local_turns`, `local_cost`, and `local` in efficiency JSON; no field renamed or removed (Atlas: flag only, `local_turns` is new on v1 usage).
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

Slice-5 note (lock_dir shared with Atlas): easy to relax. The only constraint is one condition at local_setup.rs:484 (`!p.starts_with(data_dir)`). Change it to equality with one fixed shared path (e.g. a `shared_lock_dir()` const), or drop `lock_dir` from server.toml and let the supervisor use the constant. Either way it's about 5 lines plus the 2 bad cases in the toml test.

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
