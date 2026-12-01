# Handoff: building API 0.7.1

Written when 0.7.0 shipped (commit `55e578d`, "Release 0.7.0"). The next thread builds 0.7.1
exactly as `docs/api-design.md` §8 "0.7.1" lists it, and nothing from 0.7.2 or later. Read
first: the local HANDOFF.md ("Security model", "Decisions and their reasons", "Build, test,
release", "Known gotchas"), then api-design.md in full (§1.1–1.7, §2, §3 with each route's
release column, §3.9, §4, §6, §8 0.7.1), then the memory note on live tests with a fake CLI.

## What 0.7.0 left in place

- `src/api/mod.rs`: `By { Window(WindowSeal), Client(ClientProof) }`, with `via()`,
  `is_window()`, `may_start()` (the window or a signing phone), `name()` and `words()` (the
  audit text). `By::window_for_test()` is for tests only. `client_proof_is_built_only_in_auth`
  walks all of `src/` and checks that nothing outside `api/auth.rs` builds a `ClientProof`,
  that nothing outside `main.rs`'s `window_entry` builds a `WindowSeal`, and that mcp.rs and
  web.rs never mention `By::`, `ClientProof` or `WindowSeal`.
- `src/api/auth.rs`:
  - `ClientProof` has private fields. `ProofKind` is `LegacyPhone` or `TokenOnly`;
    0.7.1 adds a request-auth kind, and `may_start()` must stay false for it.
  - `ct_eq` (subtle), `NONCE_CAP = 4096`, `after_start`.
  - `nonce_room(ats, now)` returns a 429 with `retry_after`. `web.rs::refusal_response`
    sets the `Retry-After` header.
  - `legacy_signed`, `legacy_decide` and `token_only()` (`pub(crate)`, pause route only).
- `src/api/routes.rs`:
  - `ROUTES` (empty), `Scope`, `Auth`, `Route { method, path, scope, auth, release, ipc }`.
  - `IPC_COVERAGE` classifies every window op. `ipc_coverage_is_complete` parses main.rs:
    the arms of `user_op` and `handle_ipc` (which sits indented inside `mod window_entry`),
    plus `USER_OPS`.
  - **`no_v1_routes_in_0_7_0` must be deleted or replaced in 0.7.1**: it asserts that
    `ROUTES` is empty and that web.rs has no `"/api/v1`.
- `src/api/legacy_tests.rs`: the live-server tests of the legacy routes, including
  `v1_refuses_agent_credentials`, which 0.7.0 ran over the legacy signed routes only.
  0.7.1 extends it to every `ROUTES` entry (§6.3).
  - Keep live-server tests here, not in web.rs: the mcp.rs test
    `http_api_has_no_route_to_queue_decisions` scans all of web.rs, tests included, for
    names like `create_thread`.
- `src/api/vectors.rs` and `docs/api-vectors.json`: the shared vectors.
  - 0.7.1 adds `req` and `enroll-pop`. Add them to `generate()`, then regenerate with
    `ORCH_WRITE_VECTORS=1 cargo test api_vectors`.
  - The test checks the file equals the generator, and that signatures are deterministic
    (RFC 6979, p256).
- `main.rs mod window_entry`: `handle_ipc` and `tray_kill_switch`, the only places that
  build `WindowSeal`. New IPC ops for client pairing (`client_enroll_begin`, `_confirm`,
  `_cancel`, `client_revoke`) go in `handle_ipc`, and in `IPC_COVERAGE` as `WindowAlways`.
  Add their app functions to the list in mcp.rs's `http_api_has_no_route_to_queue_decisions`.
- In app.rs, the protected functions taking `&By` are:
  - `queue_decide` and `queue_user_done` (both refuse `!may_start`);
  - `queue_approve_low_risk` (window only);
  - `set_outbound_paused` and `set_workspace_paused`, through `outbound_pause_core` and
    `workspace_pause_core`; resuming needs `may_start`;
  - `set_outbound_paused_all`;
  - `set_phone_feed` and `set_phone_decide` (turning on is window only);
  - `need_user`.

  `state_json_in(ws)` and `orch_json_in(ws)` give explicit-workspace reads.
  `App.started_s` is the legacy start rule; it's `i64::MIN` once state.json loaded.
- `notify.rs` has the fake notifier. It's always on in tests, and on in any instance whose
  ORCH_HOME isn't the default data dir; it logs to `notifications-fake.log` there.
- `mcp.rs MCP_TOOL_ALLOWLIST`: 43 tools, exact. 0.7.1 adds no agent tools.

## 0.7.1 build notes (from §8; check the doc itself)

- **Client registry** (`src/api/clients.rs`): `state.json → clients[]` (§1.1).
  - Public keys only. `read_key` and `sign_key` must differ. No re-enrolment of a revoked
    id or key.
  - `last_used_at` is updated at most once a minute.
  - At startup, flag and refuse any client without a matching `CLIENT_ENROLLED` audit line
    (§1.8).
  - Only `status`, `read`, `stop`, `act` and `chat` can be granted in 0.7.1. `chat` can't be
    granted for `"*"`.
- **Pairing** (§1.3), window only:
  - an `install_id` made once (16 random bytes, Crockford base32);
  - a 10-minute challenge, one at a time, never broadcast on the hub, logged or stored. It's
    delivered to the pairing view directly; the design says `evaluate_script`, so look at
    how main.rs reaches the webview;
  - the bundle `{v, dev, read_key, sign_key?, pop_r, pop_s?}` with `deny_unknown_fields`,
    and PoP over the `enroll-pop` string;
  - the fingerprint is `phone::fingerprint` of `sign_key`, else `read_key`;
  - the name is typed in the window, then scopes per workspace, then Allow;
  - the `client_enrolled {name, fp}` announcement goes to all clients, an urgent toast and
    the phone push, ignoring busy mode, digests and rate limits. Plus the audit line
    `CLIENT_ENROLLED`.
  - The 0.7.2 native Allow dialog is not part of 0.7.1.
- **Request auth** (§1.5):
  - strict `Authorization: Orch-Sig v=1,client=,ts=,nonce=,sig=` parsing;
  - the string is `orch/v1 req\0 ‖ lp(install_id) ‖ lp(client) ‖ lp(METHOD) ‖ lp(raw
    target) ‖ lp(sha256hex(body)) ‖ lp(ts) ‖ lp(nonce)`, with `lp` a u32 big-endian length;
  - `now − 120 ≤ ts ≤ now + 5`;
  - per-key in-memory nonce caches; GETs are checked but never stored, stops never get
    "cache full";
  - refuse any `Origin` (403 `origin_refused`), and ignore `X-Forwarded-For`;
  - rate limits: reads 20/s (burst 60), writes 2/s, stop never below 1/s, a 429 with
    `Retry-After`; unknown client ids share one small bucket;
  - suspect after 10 bad signatures in 5 minutes, which raises one Needs you heads-up an
    hour; a suspect client's valid requests still pass.
- **The router at `/api/v1`:**
  - It must bypass the token `guard` in web.rs (v1 never accepts `X-Orch-Token` or `?t=`),
    but keep the Host check.
  - The target must be the raw request target, so read `req.uri()` as received, path and
    query.
  - Errors use the §2 shape, with `request_id`.
- **Routes:** every 0.7.1 row in §3.1–3.7, among them:
  - `GET /`, `/me`, `DELETE /clients/me`;
  - `workspaces`, `status`, `snapshot` (the same body as `feed_snapshot`, with `rev`, ETag
    and 304), `state`;
  - `search` (always filtered to the granted workspaces);
  - threads and messages;
  - the chat routes, "via client" (an unsigned message never runs in a paused business
    workspace);
  - stop, queued (the client's own only), questions, needs (non-alert entries;
    `decision` and `manual` give `use_queue_route`);
  - queue read and attachments, files;
  - pauses on, `PUT /kill-switch {on:true}` (granted workspaces only), phone switches off;
  - the §3.7 read-only views.

  Each route calls a protected function with `By::Client(proof)`. Add new protected
  functions to the mcp.rs list.
- **Messages** (§4):
  - a stable per-thread integer `mid`, numbered in order on first load;
  - `thread_epoch` (8 hex characters, new on `orch_reset` and on thread recreate);
  - `messages?after=&before=&limit=`, and a stale `epoch=` gives 409 `epoch_changed`;
  - `turn_id` on sends, dedup over the client's last 200, `dup: true`;
  - `turn_delta {turn_id, n}`.

  Check how transcripts are stored (the `transcripts/` dir, `history()` in app.rs) before
  choosing where `mid` lives. Don't do a full scan per call.
- **SSE** `GET /api/v1/events`:
  - signed;
  - visibility per §3.9: status-only clients get counter events without `text`; events with
    no workspace go to `"*"` read clients only; `client_enrolled` goes to everyone;
  - redaction on send.
- **Tests:** the long list in §8 0.7.1. Include `v1_refuses_agent_credentials` over every
  `ROUTES` entry, and `intent_routes_refuse_request_auth` if any intent route exists (none
  should in 0.7.1).
- **Docs:** orchestrator-api.md is the only file in the private integrations folder you may edit. Add a v1
  section only if the companion app-facing behaviour changes; the legacy routes stay byte for byte.
  Update the CHANGELOG (as unreleased) too.

This is large. Consider splitting it into commits: registry and pairing; request auth and
the router; the read routes; messages and resume; chat, stop and act; SSE; docs.

## Gotchas met in 0.7.0

- **Git Bash heredocs collapse `\\` to `\`, and `\n` in Python strings can become real
  newlines in the output.** Write patch scripts with the Write tool, not heredocs, whenever
  they contain backslashes, then run `python -I script.py`. Check results with
  `grep -c $'\r'` or `cat -A`.
- **Python:** Git Bash's `python` has `cryptography`; PowerShell's doesn't.
- Files are LF in the working tree, and git's autocrlf warnings are harmless. Source-scan
  tests use `.replace("\r\n", "\n")`.
- Tests that start an `App` from a pre-written state.json skip the legacy start rule
  (`started_s = i64::MIN`). Set `app.started_s` explicitly to test it.
- **Live test:**
  - Use ORCH_HOME `%USERPROFILE%\orch-test-home-api` (it already has a `biz-test` business
    workspace and `fake-claude.cmd`) and CDP port 9337.
  - Check `cli_path` in settings.json before sending anything, and check that only
    conhost, WebView2 and `cmd.exe` (the fake) are children of your instance.
  - Over CDP, the page has `ipcCall(op, body)` and `sendIpc(msg)`, but no `state` global:
    read `/api/state` over HTTP.
  - The MCP secret of a fake turn is in `%TEMP%\orchestrator-prompts\<pid>-*.json`.
  - Use Windows curl (`C:\Windows\System32\curl.exe`).
  - Stop only your own exe (its path contains `claude-orchestrator\target`). The installed
    app runs alongside it; leave it alone.
- The scratch scripts from 0.7.0 (live.py, live2.py, check_vectors.py) live outside the
  repo, in the previous thread's scratch folder `%USERPROFILE%\orch-scratch`. They show the
  pattern for signing with Python and for checking 304 and Retry-After.
