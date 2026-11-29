# Handoff: API 0.7.2 (phone-signed intents)

Written 2026-11-29 by the thread building 0.7.2; rewritten at handoff (HEAD of api-072b below). Scope is docs/api-design.md §8 "0.7.2",
plus the Atlas review's C3–C5 (agent-business/integrations/atlas-orch-tab-review.md).
No confirms (cut, §8 Later-B). No version bump yet.

## Commits

- `445ab9a` (1/n): intents, the check order, every intent route, the decide scope, the
  native Allow dialog and its refusal tests, C3, vectors for every kind.
- `a34ab92` (2/n): C4 (`ws` on every workspace SSE event) and C5 (redaction across delta
  chunks), mutation-checked.
- `473163b` (3/n): the Clients pane, `tests/ref_signer.py` intents, CHANGELOG.
- `26732f3`: this file (rebuilt from 57b159c to drop a personal path; backup branch
  `backup-pre-fix` = the old history, delete it once main is pushed).
- `06cf663` (4/n): the dialog tests run on a hidden desktop, no SendInput (review HIGH 3).
- orchestrator-api.md (agent-business, not in git) has a new "Phone-signed intents on v1"
  section.

## Where the code is

- `src/api/intents.rs`: pure. `KINDS` (kind → label), `parse_orch_intent`,
  `intent_string(kind, install, client, ws: Option, parts, ts, nonce)` and one
  `*_parts` builder per kind. `revoke` has no `lp(ws)`.
- `src/api/auth.rs`: `ProofKind::Intent`, `Class::Intent` (0.5/s, burst 30),
  `Guard::intent_precheck` (header, client, revoked/unverified, sign_key, `native_allow`,
  kind == route, ts, start + 1), `intent_verify` (nonce unseen or idempotent replay,
  signature, then rate limit), `intent_consume` (atomic nonce mark; `IntentGrant`).
- `src/api/routes.rs`: `Auth::Intent(kind)` (0.7.2 rows, scope Decide) and
  `Auth::Both(kind)` (0.7.1 rows that also take an intent).
- `src/api/v1.rs`: an `Orch-Intent` header sends the request to `v1_intents::handle`;
  an intent-only route without one gets 401 `intent_required`. `Err1.replay` carries a
  stored reply.
- `src/api/v1_intents.rs`: `ICtx` (`ws(scope, switch)`, `verify(ws, parts)`,
  `consume(grant) -> By`) and the handlers. Pattern per route: parse body → `ws` →
  `verify` → `app.v1_*_check` (step 11, `stale_view`) → `consume` → act.
- `src/app/v1_intents_app.rs`: the checks and actions (decide plan, revise, done files,
  inbox day cap, need check/run, control incl. splitting `outbound_paused_all`).
- `src/native_allow.rs`: the dialog (since ce0a4dd: the user types the phone's
  fingerprint into an own-class entry that takes only IMO_HARDWARE key-downs; Allow only
  submits; enrols only on a constant-time match; closes after 10 min) and `HardwareAllow`
  (built only there; `for_test` under cfg(test)). Tests in `src/native_allow/tests.rs` drive it,
  using `tests/allow_attack.ps1` for the cross-process cases.
- `client_enroll_confirm(fp, grants, allow)`: decide needs a `HardwareAllow` for that
  fingerprint; `Client.native_allow` is set and bound into the `CLIENT_ENROLLED … allow=native`
  record, so editing state.json makes the client unverified.
- main.rs `client_enroll_confirm` IPC: with decide, `client_enroll_ask` then the dialog on
  its own std thread.
- `revision_add` in app.rs is the shared core of the legacy revise and `intent:revise`;
  `Revision.created_by` (skipped when empty, so the legacy feed bytes don't change).

## Choices the doc left open (told the orchestrator)

1. Rate limit after the signature (S1), not before it.
2. `revoke` has no `lp(ws)`; kill_on on `/kill-switch` signs ws `*` (scope all) or `""`.
3. A signed pause needs only `stop` and ignores the decisions switch; revoke needs neither.
4. Signed outbound resume while the app-wide switch is on: every business workspace gets
   its own switch on, the app-wide one goes off, then only this one resumes.
5. `need` body carries `entry_kind` and `entry_hash`; `inbox` hashes the decoded bytes.

## Tests

`cargo test`: 225 pass. The native Allow tests (`src/native_allow/tests.rs`) open the
dialog only on a hidden desktop made for the test (CreateDesktopW + SetThreadDesktop on
the dialog thread; the attacking PowerShell is started on it with CreateProcessW
`lpDesktop`). They never show a window or move focus on the user's desktop and never call
SendInput. **Keep it that way: never run a UI or input test on the user's input desktop.**
Mutations actually run (each failed a test, then reverted): dialog `hardware()` always
true; `accepts()` letting IMO_INJECTED through; BM_CLICK acting; C5 with no held tail;
C4 without `ws`. `python -I tests/ref_signer.py check docs/api-vectors.json`: 15 intent
vectors rebuild and verify in an independent Python implementation.

## Review-072a fixes (branch api-072b, worktree ../orch-072b; not yet on main)

- `ce0a4dd` (5/n): the native Allow takes the **typed fingerprint** (HIGH 1, HIGH 2, MED
  overlay); the UI-test guard; a debug build refuses to start without its own ORCH_HOME.
  A fresh reviewer has it.
- `49da92c` (6/n, WIP) + `4a5bf4b` (7/n): both dup MEDs, the 7 LOWs, kill_on vector,
  design §1.3/§1.6/§1.8 and the §8 test list, two flaky tests. Needs a diff-only review.
- Where: `src/native_allow.rs` (entry class, `entry_key`, `typed_matches`, `submit`,
  `test_may_open*`), `src/native_allow/tests.rs`, `tests/allow_attack.ps1`,
  `config::debug_home_problem` (called first in `main`).
- **UI tests:** `ORCH_UI_TESTS=hidden cargo test native_allow -- --ignored` (3 tests, hidden
  desktop only). Plain `cargo test` never opens a window: 231 pass, 3 ignored.
- Mutations run: 6 guard + 10 dialog + 4 debug-home (ce0a4dd), 10 for 49da92c/4a5bf4b;
  all killed. Equivalent: signing under the header's kind alone (the kind precheck refuses
  first); killed with the precheck also off.
- Open by design (documented in §1.8): an agent can change an attached file after a signed
  chat; the user typing a fingerprint from somewhere other than the phone.
- Merge note: main's checkout has another thread's (api-phone-design) uncommitted edits to
  docs/api-design.md; this branch changes §1.3 step 5, §1.6 (table, rules, check order),
  §1.8 and the §8 0.7.2 test list only.

## Review-072c: FIX-REQUIRED on ce0a4dd (0 HIGH, 4 MED, 3 LOW; review log 1fdbd1d on main)

Fix all of these in new commits on top of api-072b; **don't amend ce0a4dd**. Then
regression tests seen failing on the old code, mutations actually run, the live test, and
a report to the orchestrator. A diff-only re-review covers these fixes plus 49da92c and
4a5bf4b.
- MED native_allow.rs ~384-385 (and ~189-193, ~236), **keystroke redirect**: an agent
  scripting the webview chooses when the dialog opens, so it can ask the user to type
  "OK <fingerprint>" + Enter and open the dialog at the first key. Fix: focus starts on
  Cancel; keys are ignored and the entry cleared until the dialog has been active for at
  least 1 s; clear it again on every re-activation (WM_ACTIVATE) or focus (WM_SETFOCUS);
  Enter in the entry must not submit (only a click or Space on Allow; Allow no longer the
  default button: make Cancel the default). Unit-test the timing check (a pure fn of
  "active since" and now) and run a mutation against it.
- MED ui/app.js ~4132 (also ~4153, ~4158): the pairing view shows the expected fingerprint
  ("Check that X shows this fingerprint…") next to the dialog. Don't show it for phone
  pairings; reword the "It matches: Allow" button and the stale "press Allow there
  yourself" toast.
- MED docs + native_allow.rs header ~12-14: still describe the old button / Cancel default
  / 1.5 s delay somewhere (re-read §1.3 step 5, §1.8, X1 mentions, Appendix entries).
  Rewrite to the final design. Add to §1.8 (and as a red-team item, docs/qa or §2 stage 3
  list): IMO_HARDWARE also covers UIAccess-injected input (a same-user process may get a
  UIAccess token or write memory), so "SendInput never types" isn't always true; fix the
  comment saying so.
- MED native_allow.rs:58: `Handles.cancel` is never read (dead). Remove it, or use it in a
  test (e.g. assert focus starts on Cancel).
- LOW ~164-168: accept only `deviceType == IMDT_KEYBOARD` as well as `IMO_HARDWARE`
  (extend `accepts` and its test; mutation).
- LOW ~322: `off_input_desktop` also refuses a desktop named "Default" (test + mutation).
- LOW config.rs ~202: canonicalize before the debug-home comparison (`\.` tails, 8.3 short
  names); `std::fs::canonicalize` only works for existing paths, so canonicalize when it
  exists, else fall back to the normalized string.

## Live test (approved by the orchestrator, AFTER the fixes)

Rules: hidden desktop only (CreateProcessW lpDesktop = a desktop you create; assert its
name isn't "Default" before launch); CDP on your own 127.0.0.1 port; never trigger the
native dialog (no `decide` grant in client_enroll_confirm); the no-ORCH_HOME run also on
the hidden desktop; kill only your own PIDs; close the desktop after; abort if anything
could reach the user's desktop. Confirm no new claude.exe appears.
Prepared (outside git, in `%USERPROFILE%\orch-072b-mut`, delete when done):
`launch_hidden.py <desk> <exe> [args]` (prints PID; add the "Default" assert),
`cdp.js <port> <expr>` (Runtime.evaluate in the page; use `ipcCall(op, body)`; hook
`window.orchPairing` to capture pairing replies), `phone.py` (P-256 keys via
tests/ref_signer.py: `bundle <install> <challenge>`, `req …`, `intent …`),
`claude-baseline.txt` (claude.exe PIDs before; re-take it, other threads come and go).
`orch-test-home-api\settings.json` points at its fake-claude.cmd (check cli_path right
after launch). Env for the launch: ORCH_HOME=%USERPROFILE%\orch-test-home-api,
WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9461 (port was free).
Plan: pair a phone client with read+stop (no decide) over IPC; signed GET /api/v1/me ->
200; a signed control intent -> 401 bad_signature "paired before 0.7.2's native Allow"
(C3 gate); then the debug exe without ORCH_HOME -> exit 2 with the message.

## Left

- The review-072c fixes above, then a diff-only re-review of them plus 49da92c and 4a5bf4b.
- Live test in `%USERPROFILE%\orch-test-home-api` (settings.json now points at its
  fake-claude.cmd). Pairing is window-only IPC, so it needs the WebView: run the debug exe
  on a hidden desktop with a CDP port, never on the user's desktop. Don't trigger the
  native dialog.
- The user's manual step: in a test instance on their own desktop, pair a phone with
  decide, type the fingerprint the phone shows with the real keyboard, press Allow, and
  check the client is enrolled with `native_allow`; then type a wrong one and check
  "That isn't this pairing's fingerprint" and no enrolment.
