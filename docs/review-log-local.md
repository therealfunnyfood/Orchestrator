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
