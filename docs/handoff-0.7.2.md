# Handoff: API 0.7.2 (phone-signed intents)

Written 2026-11-29 by the thread building 0.7.2; updated after the rr3 fix (api-072b HEAD after `1b9e996`; waiting for a diff-only rr4). Scope is docs/api-design.md §8 "0.7.2",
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
- **UI tests:** `ORCH_UI_TESTS=hidden cargo test native_allow -- --include-ignored
  --test-threads=1` (14 tests, 5 of them open the dialog, on a hidden desktop only). Plain
  `cargo test native_allow` never opens a window: 9 pass, 5 ignored.
- Mutations run: 6 guard + 10 dialog + 4 debug-home (ce0a4dd), 10 for 49da92c/4a5bf4b;
  all killed. Equivalent: signing under the header's kind alone (the kind precheck refuses
  first); killed with the precheck also off.
- Open by design (documented in §1.8): an agent can change an attached file after a signed
  chat; the user typing a fingerprint from somewhere other than the phone; UIAccess-injected
  input and writes to the process's memory get past the dialog (red-team item in §8 0.7.2).
- Merge note: main's checkout has another thread's (api-phone-design) uncommitted edits to
  docs/api-design.md; this branch changes §1.3 steps 4 and 5, §1.6 (table, rules, check
  order), §1.8, the §8 0.7.2 test list and red-team item, and X1 only.

## Review-072c (review-072a-rr1, log 1fdbd1d on main): all 7 fixed in `4176c40` + `1bc857d`

- `4176c40` (8/n), code: focus starts on Cancel, the default button (`DM_GETDEFID`), and
  Allow is id 101, not IDOK; keys type nothing for 1 s after each activation or entry
  focus (`keys_open`, pure), and each of those clears the entry; a re-activation puts focus
  back on Cancel; Enter in the entry does nothing (`WM_GETDLGCODE` takes it). `accepts`
  needs `IMDT_KEYBOARD` too. Module comment states the UIAccess and memory limits.
  `Handles.cancel` is read by the focus test. `test_desktop_ok` refuses `Default`.
  `same_dir`: canonical when both exist, else lexical. Pairing view: a phone's fingerprint
  isn't shown, button "Continue", toast and main.rs retry message reworded.
- `1bc857d` (9/n), docs: api-design §1.3 steps 4–5, §1.8, §8 tests + red-team item, X1;
  CHANGELOG 0.7.2.
- Tests added: `keys_type_only_after_a_second`, `test_dialogs_never_open_on_default`,
  `native_allow_resists_keystroke_redirection` (14 checks; keys counted as hardware by the
  cfg(test) `TEST_KEYS_ARE_HARDWARE`, set under the tests' lock), `native_allow_enrols_after_
  a_second_with_the_right_fingerprint`, the Enter test checks the status line, device types,
  `a_debug_build_needs_its_own_home_on_disk` (`\.`, `..`, `\\?\`, case, 8.3 when on).
- Mutations, each one string replacement, run and then reverted: **17 of 17 killed.** T1–T6
  (timing fn and its wiring: always open, 0 s threshold, no check in WM_KEYDOWN, no restart
  on WM_ACTIVATE, none on WM_SETFOCUS, deactivation leaves keys on), F1–F2 (focus starts on
  the entry; re-activation doesn't refocus Cancel), E1–E3 (Allow default; entry doesn't take
  Enter; the old IDOK Enter), K1 (device type ignored), D1 (Default allowed, run without
  window tests), C1–C4 (old string compare; no canonical compare; `..` not applied; `\\?\`
  kept). The old behaviour of every fix is one of these mutations; the new window tests
  can't compile against ce0a4dd itself (they use the new test hooks).
- Targeted runs after the last edit: `config::` 4, `client` 17, `api::` 69,
  `native_allow` 14 with `--include-ignored` on hidden desktops: all pass. The full
  `cargo test` was not run.

## Live test (done 2026-11-29, L2, hidden desktops only)

The debug exe of `1bc857d` on new hidden desktops (`OrchLive-…`; the launcher refuses
`Default` and any built-in or foreign name, refuses a name that already exists, and checks
the created desktop isn't the input desktop), ORCH_HOME `%USERPROFILE%\orch-test-home-api`
(cli_path checked: its fake-claude.cmd), CDP 127.0.0.1:9461:
- phone pairing over IPC: the pairing view shows the new banner and a "Continue" button, and
  the fingerprint is nowhere in the page (text or HTML); confirm with read+stop on `*` (no
  decide, so no native dialog) -> client enrolled, `native_allow: false`;
- signed `GET /api/v1/me` and `/api/v1/workspaces` -> 200;
- signed control intent (pause outbound) -> 401 `bad_signature` "this phone was paired
  before 0.7.2's native Allow" (C3);
- the debug exe without ORCH_HOME, also on a hidden desktop -> exit 2 with the message;
- claude.exe: 14 before, 14 after, none new. Only my PIDs were killed; all three hidden
  desktops are gone afterwards; the installed app was not touched.
- Oddity: the first launch exited within 8 s without logging (cause unknown, its output
  wasn't captured); an identical second launch ran normally.
- The scratch home now holds the client `live-test-phone` (read+stop). The prepared scripts
  in `%USERPROFILE%\orch-072b-mut` were deleted after the run.

## Review-072d (log 93417b4 on main): FIX-REQUIRED, 1 MED + 1 LOW, fixed in `2cda025`

Round 3 on the dialog, so the three-round rule: the simple fail-closed fix.
- MED (any process could move focus into the entry and BM_CLICK Allow): Allow is now its
  own window class (not a BUTTON, not a tab stop) and submits only on a button-down then
  button-up on itself whose source is `IMDT_MOUSE`/`IMDT_TOUCHPAD` + `IMO_HARDWARE`
  (`accepts_click`). BM_CLICK, WM_COMMAND, Space/Enter and UIA Invoke do nothing. Any move,
  resize, show or hide of the dialog, entry or Allow clears the entry and restarts the 1 s
  clock (otherwise a click that acts would reopen the move clickjack). Only a hardware
  click focuses the entry. Touch and pen can't press Allow (fail-closed; the brief said
  mouse, touchpad added so laptops work).
- LOW: `restart` skips InvalidateRect on a null entry.
- Tests: `only_hardware_clicks_are_accepted`, `native_allow_acts_only_on_a_hardware_click`
  (8 checks), attack test asserts the status line stays empty. Mutations: 12 of 12 killed
  (P0 WM_COMMAND submits again; P1 click always hardware; P2/P3 device/origin unchecked;
  P4 up without down; P5 up off the button; P6 up source unchecked; P7/P8 moves don't
  clear; P9 only show/hide count; P10 posted click focuses the entry; P11 Allow a tab stop).
  No test for the LOW (a desktop-wide repaint isn't observable from the test).
- Then main was merged in (`docs/api-design.md`: 2 conflicts in §1.6, both sides kept).

## Review-072d rr3 (log 32bafe0 on main): FIX-REQUIRED, 1 MED: fixed in `70c550a`, needs a diff-only rr4

Main `8c5bd31` was merged in first (`4cb70db`). **This is round 4**: if rr4 still finds a
MED in the dialog, 0.7.2 ships with decide pairing behind the default-OFF flag (below).

- MED (a click-through topmost overlay from another process covers the dialog and nothing
  resets): **covered = moved, fail closed.** `native_allow.rs`: `covered(dlg)` reads the
  facts, the pure `is_covered(own, above, me)` decides. Covered when a visible window of
  another process that DWM doesn't report as cloaked overlaps the dialog (anywhere above it
  in z-order, `GW_HWNDPREV` to the top), or the dialog, entry, Allow, warning or status line
  is hidden, has `WS_EX_LAYERED`/`WS_EX_TRANSPARENT`, or has a window region. Unknown
  (failed walk, pid 0, rect, style, region or cloak state unknown, over 4096 windows) is
  covered. Cloaked windows don't count (DWM doesn't draw them); cloak unknown counts.
  `check_cover` runs on a 100 ms timer (`TIMER_COVER`), on every entry `WM_KEYDOWN` (so a
  starved timer doesn't help) and on Allow's button-down and button-up; covered clears the
  entry and the press, restarts the second, sets `COVERED_AT`, and the status line says
  "Something is covering this window..." (only on a change). Button-up also needs
  `quiet(COVERED_AT, now)`: nothing covered it in the last second (says so if not). The
  quiet rule is defence in depth: the keys' 1 s gate already implies it, so the test uses
  `test_set_typed` to show it holds alone.
- Sibling, agreed with the orchestrator: the warning and status STATICs are subclassed
  (`text_proc`): other processes' `WM_SETTEXT` is ignored (`OWN_TEXT` is set only around
  this file's own `set_status`), and moving or hiding them counts as moved. The dialog drops
  `WM_SETTEXT` (title). If the subclass can't be set, the dialog closes. Painting over the
  pixels (`GetDC`) is a documented limit, not fixed.
- Tests (hidden desktop only): `native_allow_treats_a_cover_from_another_process_as_a_move`
  (a real other-process overlay, `tests/allow_overlay.ps1`, topmost, layered, transparent,
  noactivate, alpha 1; cleared within 300 ms by the timer alone; this process's own window
  doesn't count), `native_allow_checks_for_a_cover_on_keys_and_clicks` (timer off via
  `TEST_NO_COVER_TIMER`: each of key, down and up alone; layered, region, entry
  click-through, hidden warning), the attack test also rewrites the title, warning and status
  from another process. Pure: `covered_fails_closed`, `allow_needs_a_quiet_second_after_a_cover`.
  `Helper` in tests.rs starts a script on the hidden desktop (both scripts use it).
- Docs: api-design §1.3 step 5, §1.8 (overlay next to the dialog, pixels, a cover shown
  only between checks), §8 red-team item, X1; CHANGELOG; module comment.
- Mutations: **24 of 25 killed**, each actually run in a `git archive` export of `1b9e996` (scratch, own target dir; UI ones with the hidden-desktop tests): M1 no cover timer, M2/M3/M4 no check on key / button-down / button-up, M5 no quiet second, M6 layered / M7 click-through / M8 region / M14 hidden own window / M19 warning left out of own windows not counted, M9 failed walk / M10 unknown rect / M11 unknown cloak / M21 unknown style not covered, M12 other-process filter inverted, M13 dropped (own windows count), M15 warning and status take any WM_SETTEXT, M16 title takes it, M17 subclass not installed, M18 hiding the warning isn't a move; F1 decide_pairing not window-only, F2 helper always on, F3 default on, F4 setting never stored. **Survivor: M20** (the walk ignores `GetLastError` after a null `GetWindow`): no test can make the walk fail partway; LOW, a fail-closed branch only fault injection would reach.

## Default-OFF decide pairing (prepared in `1b9e996`, not wired in)

- `Settings.decide_pairing` (bool, default false) in config.rs; window-only
  (`app::USER_ONLY_SETTINGS` and ui/app.js `USER_ONLY_SETTINGS`, so only the `settings_user`
  IPC op changes it); in `settings_json`; not in setreq's `setting_apply` list.
- `App::decide_pairing_on()` (clients_app.rs) refuses while off. **Not called**, per the
  orchestrator. To ship it: add `self.decide_pairing_on()?;` as the first line of
  `client_enroll_ask`, remove its `cfg_attr(..., allow(dead_code))`, add a checkbox in
  Settings that calls `saveSettings({decide_pairing})` (it already goes over IPC), and a
  test that `client_enroll_ask` refuses while off.
- Tests: `decide_pairing_is_off_until_the_window_turns_it_on`,
  `the_shared_token_cant_turn_on_decide_pairing` (web.rs, real router + shared token).
- Limit: like every setting, it lives in settings.json, which a same-user agent can edit;
  the flag only keeps it off the HTTP/MCP route. Binding it (like `native_allow` in the
  audit record) would be a separate decision.

## Not tested

- The cover check on the user's real desktop: whether shell windows above a topmost dialog
  (tooltips, toasts, overlay tools such as screen recorders) make it report covered there.
  Fail closed means the worst case is a dialog that keeps clearing; the status line says why.
  Only a real-desktop run shows it (part of the user's manual step).
- `GetDC` painting over the dialog: documented, not probed.

- Real hardware typing and clicking, the 1 s gate with real keys, and the dialog's look
  (Allow is now owner-drawn with DrawFrameControl): the user's manual step below.
- A touchpad click's real device type (IMDT_TOUCHPAD or IMDT_MOUSE; both are accepted).
- The UIAccess route and the stale-origin question (they need input on the user's desktop);
  left to the red team.
- `same_dir` on a `\\?\UNC` path or a junction; the debug-home check run live against the
  installed app's folder spelled another way (skipped: it would start on the real data if
  it failed).

## Left

- **Next:** a diff-only rr4 of `70c550a` + `1b9e996` (Opus high). If it finds a MED in the
  dialog, wire the flag in (one line, see above) and ship 0.7.2 with decide pairing off.
- The red team for 0.7.2 (§8 item).
- The user's manual step: in a test instance on their own desktop, pair a phone with
  decide, click the box in the Allow window, type the fingerprint the phone shows with the
  real keyboard, click Allow with the mouse, and check the client is enrolled with
  `native_allow`; then a wrong one ("That isn't this pairing's fingerprint", nothing
  enrolled), Enter (cancels, nothing enrolled), and Tab + Space (Allow is never reached).
- Seen while fixing, not in scope: the older Settings → Phone pairing (`phone_enroll`,
  ui/app.js ~4045) still shows the fingerprint to compare. It's not the `decide` path.
