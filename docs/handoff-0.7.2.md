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

`cargo test`: 224 pass (12 intent route tests in `src/api/v1_intent_tests.rs`, 4 dialog
tests, C4/C5 in `v1_events.rs`). Mutation checks done by hand: dialog with the hardware
check off fails 2 of its tests; C5 with no held tail fails; C4 without `ws` fails.
`python -I tests/ref_signer.py check docs/api-vectors.json`: 15 intent vectors.

## Left

- Live test in `%USERPROFILE%\orch-test-home-api` (fake CLI; Python phone key signing
  intents).
- The real hardware click on the native Allow: the user's manual step.
