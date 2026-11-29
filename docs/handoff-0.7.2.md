# Handoff: API 0.7.2 (phone-signed intents)

Written 2026-11-29 by the thread building 0.7.2; rewritten at handoff after review-072d rr3 (api-072b; overlay MED open). Scope is docs/api-design.md §8 "0.7.2",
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

## Review-072d rr3 (log 32bafe0 on main): FIX-REQUIRED, 1 MED: OPEN, next builder

Handed off here (builder past ~50% context). Everything else in 0.7.2 is closed (the §1.6
merge and touchpad are fine). **This is round 4**: if the next review still finds a MED in
the dialog, 0.7.2 ships with decide pairing behind a default-OFF flag (below).

- MED native_allow.rs `moved` (~:214), Allow click (~:385), api-design §1.8 (~:455): a
  topmost **click-through** window from another process covers the dialog; the dialog stays
  active, nothing resets; a posted Tab moves focus into the entry, the user's real keys type
  the agent's code, and their real click on the agent's fake "Continue" lands on Allow. The
  reviewer showed it on a hidden desktop (hit test at Allow's centre still returned Allow;
  the typed text survived).
- **The fix asked for ("covered = moved"), fail closed (can't tell = covered):**
  1. A pure-ish `covered(dlg) -> bool`: walk the windows above the dialog
     (`GetWindow(dlg, GW_HWNDPREV)` to the top). Any **visible** window of **another
     process** (`GetWindowThreadProcessId` ≠ ours) whose rect intersects the dialog's
     (`GetWindowRect`, `IntersectRect`) means covered. Any API failure means covered. Also
     covered if the dialog (or entry or Allow) is see-through or shaped: `WS_EX_LAYERED` in
     `GWL_EXSTYLE` (or `GetLayeredWindowAttributes` alpha < 255), or `GetWindowRgn` ≠
     `ERROR` (it has a region). Decide and write down how cloaked windows
     (`DWMWA_CLOAKED`) count; the reviewer's rule says when unsure, covered.
  2. Check it on a 100 ms timer (new id next to `TIMER_EXPIRE`, `SetTimer` next to the
     expiry one in `ask`), **and** in Allow's `WM_LBUTTONDOWN` and `WM_LBUTTONUP`. When
     covered: `restart(Some(now), entry)` (clears the entry, cancels `PRESSED`, restarts
     the 1 s clock) and set a new `COVERED_AT = now`.
  3. Allow's button-up refuses unless not covered now **and** `COVERED_AT` is more than
     1 s ago (or never), so dropping the overlay at the instant of the click doesn't work.
     Reuse `keys_open`-style pure timing (e.g. `keys_open(covered_at, now)` inverted, or a
     tiny `quiet_since` fn) and unit-test it.
  4. Tests (hidden desktop, as the others): another thread on the same hidden desktop makes
     a topmost window over the dialog (WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT,
     alpha 1); check the entry clears within ~200 ms, a test-hardware click on Allow
     while covered and within 1 s after removing it does nothing, and after 1 s plus
     retyping it enrols. **Careful:** "another process" in the check means the overlay
     must come from another process for the real code path (a same-process overlay is
     ignored by design). Either start a helper process on the hidden desktop (like
     `tests/allow_attack.ps1`, e.g. a small PowerShell `Add-Type` window), or add a cfg(test)
     switch that treats this process's non-dialog windows as foreign; prefer the real
     process. Also: `SetLayeredWindowAttributes` / `SetWindowRgn` on the dialog from the
     test → covered. Mutations: each check (timer, button-down check, button-up check,
     the 1 s quiet rule, layered, region, fail-closed default, the other-process filter).
  5. §1.8: write the overlay case honestly (what's checked, the 100 ms window, what's
     still left: e.g. an overlay that doesn't overlap the dialog but mimics it elsewhere is
     just the "typed a dictated code" case).
- **The default-OFF flag (prepare, don't wire in yet):** a window-only setting, e.g.
  `decide_pairing` (bool, default false) in `config::Settings`, added to the user-only
  settings (`app::USER_ONLY_SETTINGS` in Rust, `USER_ONLY_SETTINGS` in ui/app.js:90, so it
  only changes over the `settings_user` IPC op), and a check helper that makes
  `client_enroll_ask` (src/app/clients_app.rs:255) refuse "decide pairing is off" unless
  it's on. Per the orchestrator: prepare it, **don't call it yet**. Watch the playbook's
  dead-code rule: an uncalled helper is a review finding unless the commit says why (or
  it has a test and the call is one line to add).
- Before starting: merge main again (main is at `8c5bd31`, which adds a command-guard
  hook in .claude/settings.json; read it first).

## Not tested

- Real hardware typing and clicking, the 1 s gate with real keys, and the dialog's look
  (Allow is now owner-drawn with DrawFrameControl): the user's manual step below.
- A touchpad click's real device type (IMDT_TOUCHPAD or IMDT_MOUSE; both are accepted).
- The UIAccess route and the stale-origin question (they need input on the user's desktop);
  left to the red team.
- `same_dir` on a `\\?\UNC` path or a junction; the debug-home check run live against the
  installed app's folder spelled another way (skipped: it would start on the real data if
  it failed).

## Left

- **Next builder:** the review-072d rr3 MED above (overlay = moved), then a diff-only rr4;
  prepare the default-OFF decide-pairing flag in case rr4 isn't clean.
- The red team for 0.7.2 (§8 item).
- The user's manual step: in a test instance on their own desktop, pair a phone with
  decide, click the box in the Allow window, type the fingerprint the phone shows with the
  real keyboard, click Allow with the mouse, and check the client is enrolled with
  `native_allow`; then a wrong one ("That isn't this pairing's fingerprint", nothing
  enrolled), Enter (cancels, nothing enrolled), and Tab + Space (Allow is never reached).
- Seen while fixing, not in scope: the older Settings → Phone pairing (`phone_enroll`,
  ui/app.js ~4045) still shows the fingerprint to compare. It's not the `decide` path.
