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
