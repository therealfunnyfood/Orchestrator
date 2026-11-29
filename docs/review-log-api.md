# Review log: api

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-11-29 | review-setreq | 6f5759c+69f1a0e | PASS-WITH-NITS | 0.6.8 request_setting_change; nits fixed in 69f1a0e (backfilled)
- 2026-11-29 | review-070 | 0b24c60+49d82a7+a3b4f40+8bac89f+797fa9f+5494569+5f44972 | PASS | 0.7.0 cleared after review fixes (backfilled; hash list inferred from the 0.7.0 commits)
- 2026-11-29 | review-071a | 10791df+23c1c4b | PASS | 0.7.1 core (client registry, pairing, auth, read routes) cleared; its fixes landed in 87aa75c (backfilled)
- 2026-11-29 | review-071b | 87aa75c+a7d0c71+3b658b0 | FIX-REQUIRED | 0.7.1 writes (stop, act, chat, SSE); findings fixed in 40ef83b (backfilled; finding detail not recorded)
- 2026-11-29 | review-071b | 87aa75c+a7d0c71+3b658b0+40ef83b+f4b1471 | PASS-WITH-NITS | 0.7.1 writes after re-review of the fixes (backfilled)
- 2026-11-29 | review-072a | 445ab9a | FIX-REQUIRED | HIGH native Allow key path: focus movable to Allow without hardware (native_allow.rs:129-154,295); HIGH clickjack by moving/enabling the dialog (native_allow.rs:108-127); HIGH native tests inject input on the user's desktop (native_allow/tests.rs:59,88,112); MED fingerprint overlay (§1.8); MED key-path mutation survives + silent skip (tests.rs:72,88); MED dup code (check_grants twice clients_app.rs:262-281, kill scope parse v1_intents.rs:385); 7 LOW (route kind for label, replay before sig, no kill_on test/vectors, attachment swap, revision ids, split attribution, §1.6 doc). Intent strings, verification, C3 and scopes OK. Mutations by reasoning only: 7 of 8 killed. Not built or run.

## Recurring bug patterns
Look here first.
- A safety-critical action reachable over HTTP or MCP instead of wry IPC only.
- Checks done after the body is read, or no per-route body cap.
- Tests that hit a fake path instead of the real router and guard (and no mutation check).
- Duplicated or dead code (MED or higher).
- Native UI guards that trust window state another same-user process can change (enabled, position, focus).
- Tests that drive the real desktop (SendInput, SetCursorPos, topmost windows): never on the user's input desktop.

## HANDOFF
Rewritten by each reviewer on rotation: pending queue in order, open findings, tips.
- Pending: a diff-only re-review of the 445ab9a fixes (the native Allow dialog and its tests); a34ab92, 473163b and
  26732f3 haven't been reviewed in this log yet.
- Open from review-072a: the three HIGHs and three MEDs above. The suggested single fix for both dialog HIGHs and the
  overlay: the user types the fingerprint the phone shows into a native edit field (hardware keystrokes only), and
  enrolment goes ahead only if it matches the bundle's fingerprint.
- Tip: don't run the native_allow tests on the user's desktop; check that they're #[ignore]d or on their own desktop.
