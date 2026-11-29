# Handoff: API 0.7.2 (phone-signed intents)

Written 2026-11-29 by the thread building 0.7.2. Scope is docs/api-design.md §8 "0.7.2",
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
- `src/native_allow.rs`: the dialog (own window class for Allow, `IMO_HARDWARE` only,
  Cancel focused, Allow disabled 1.5 s, closes after 10 min) and `HardwareAllow` (built
  only there; `for_test` under cfg(test)). Tests in `src/native_allow/tests.rs` drive it,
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

## Review-072a: FIX-REQUIRED on 445ab9a (docs/review-log-api.md, ea5db69). Not done yet.

HIGH 3 (tests on the user's desktop) is fixed in 06cf663. Left:

- **HIGH 1, key path:** focus can be moved to Allow without hardware
  (native_allow.rs allow_proc WM_KEYDOWN/KEYUP and the SetFocus in ask).
- **HIGH 2, clickjack:** another process can move or enable the dialog's windows.
- **MED, fingerprint overlay (§1.8).**
- **The fix to adopt for all three (the reviewer's):** the user TYPES the fingerprint their
  phone shows into a native edit field in the dialog that accepts only hardware keystrokes
  (check `GetCurrentInputMessageSource` in the edit's WM_KEYDOWN/WM_CHAR, drop WM_PASTE,
  WM_SETTEXT from others, EM_REPLACESEL, IME/WM_IME_CHAR unless hardware), and enrolment
  happens only if the typed value matches the bundle's fingerprint (`HardwareAllow` built
  only then, compared with `ct_eq`). Then the Allow button is no longer the gate.
  Update docs/api-design.md §1.3 step 5 and §1.8 to match (another thread has uncommitted
  edits in that file: coordinate before committing it).
- **MED:** a key-path mutation survives and there was a silent skip (the skip is gone with
  SendInput; add a test that drives the typed-fingerprint path with posted/sent
  WM_CHAR/WM_SETTEXT/WM_PASTE on the hidden desktop and a mutation that accepts them).
- **MED, duplication:** `check_grants` runs twice in `client_enroll_confirm`
  (clients_app.rs); the kill `scope` parse is duplicated (v1_intents.rs `kill_on` and
  v1_writes.rs `kill_switch`).
- **LOWs:** route kind in the label; replay checked before the signature
  (`intent_verify` returns a stored reply before verifying: verify first); kill_on has no
  test and no vector; attachment swap (chat hashes files after the check: hash once and
  pass the bytes' hashes through); revision ids (`r{len+1}` repeats after the 20-cap
  drain: use a counter); split attribution; the §1.6 doc. Details per item are in the
  review line.

## Left

- The review fixes above, then a re-review.
- Live test in `%USERPROFILE%\orch-test-home-api` (fake CLI per the memory note; Python
  phone key from `tests/ref_signer.py` signing intents). Not run yet.
- The real hardware path on the native dialog: the user's manual step (open
  Settings → Clients in a test instance, pair a phone with decide, type the fingerprint /
  press Allow with the real mouse and keyboard, check the client is enrolled).
