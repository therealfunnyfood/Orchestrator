# Review log: release

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-11-29 | release-tooling-1 (fresh review, on main) | e114625 | PASS-WITH-NITS | release.ps1 runs tools/release-check.ps1 first and throws on a non-zero exit; -SkipReviewCheck warns loudly. The check fails closed: no tag throws, a commit on no PASS line fails, cargo test runs on a git-archive export of HEAD (not the working tree) in a hidden cmd with a 20-min timeout and taskkill /T. Ran it -ReportOnly on main: it listed the 7 uncleared commits exactly. Checked that Start-Process -PassThru + WaitForExit returns the real exit code on PS 5.1 (cmd /c exit 3 gave 3). 4 LOW, see Review details. NOT reviewed: the backfilled pre-v0.7.1 log lines (outside the gate's range); no full cargo test run of the script on main.

## Review details

### release-tooling-1 (e114625): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW
LOW  tools/release-check.ps1:24 — hash tokens come from the whole PASS line, findings text included, so a hash named in a PASS line's findings ("not reviewed: <hash>") counts as reviewed — take tokens only from the third field (the hash list).
LOW  tools/release-check.ps1:31 — any subject starting "Release <digit>" is exempt whatever it changes — also require that it touches only Cargo.toml, Cargo.lock and CHANGELOG.md.
LOW  tools/release-check.ps1:33 — the docs-only exemption now covers live code: the installed command guard runs from docs/guard-proposal/orch_guard.py (8c5bd31), so guard changes skip the gate — move the guard to tools/guard/ (already planned), or exclude docs/guard-proposal/ from the exemption.
LOW  tools/release-check.ps1:15 — `2>$null` with ErrorActionPreference Stop on PS 5.1 can turn git's stderr into a NativeCommandError, so "no v* tag" shows as a raw exception rather than the message; still fails closed. Also, the gate has no tests.

## Recurring bug patterns
Look here first.
- A safety-critical action reachable over HTTP or MCP instead of wry IPC only.
- Checks done after the body is read, or no per-route body cap.
- Tests that hit a fake path instead of the real router and guard (and no mutation check).
- Duplicated or dead code (MED or higher).

## HANDOFF
Rewritten by each reviewer on rotation: pending queue in order, open findings, tips.
