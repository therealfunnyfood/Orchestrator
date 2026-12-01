# Review log: release

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-11-29 | release-tooling-1 (fresh review, on main) | e114625 | PASS-WITH-NITS | release.ps1 runs tools/release-check.ps1 first and throws on a non-zero exit; -SkipReviewCheck warns loudly. The check fails closed: no tag throws, a commit on no PASS line fails, cargo test runs on a git-archive export of HEAD (not the working tree) in a hidden cmd with a 20-min timeout and taskkill /T. Ran it -ReportOnly on main: it listed the 7 uncleared commits exactly. Checked that Start-Process -PassThru + WaitForExit returns the real exit code on PS 5.1 (cmd /c exit 3 gave 3). 4 LOW, see Review details. NOT reviewed: the backfilled pre-v0.7.1 log lines (outside the gate's range); no full cargo test run of the script on main.
- 2026-11-29 | release-072-merge (fresh review, on main) | 81d5a0c | PASS | Merge of main (6cd0068) into api-072b (f625389). Diff vs first parent is only docs/review-log-{api,app,guard,release}.md and is byte-identical to main's own change since the merge base 8c5bd31 (cmp of the two diffs). Combined diff (`git show --cc`) and `--remerge-diff` are both empty: no conflict resolutions, no evil-merge content. Second-parent diff is api-072b's code, as expected. 1 LOW on the release check, see Review details. NOT reviewed: the parents themselves (covered by their own log lines); no cargo test run (docs-only merge).
- 2026-12-01 | release-next-1 (fresh Opus 5.5 integration review, branch release-next) | abed262 | FIX-REQUIRED | 0 HIGH, 2 MED, 3 LOW. Integration otherwise lossless (merge tree = needs head + one review log; Command-chat code patch-identical to the reviewed commits). Build ok; cargo test 426 pass / 0 fail, twice; node --check ok; no new clippy warnings; privacy scan 0 hits. See Review details.

## Review details

### release-next-1 (abed262, main a90970b + 20): FIX-REQUIRED, 0 HIGH, 2 MED, 3 LOW
What ran: tree diffs vs both reviewed heads; patch-id mapping of the rebased Command-chat commits; `git diff 5238589^1 5238589` and `git diff a55dd74 5238589`; `cargo build`; `cargo test -q` twice (426 passed, 0 failed, 8 ignored, both runs); `node --check ui/app.js`; `cargo clippy --all-targets` (every warning in a changed file blames to a commit already on main); `tools/release-check.ps1 -ReportOnly`; a privacy grep of the added lines and messages of `git log -p main..release-next` (names, emails, host name, home paths, third-party app names, key shapes): 0 hits.
Integration: the two features touch disjoint files (needs: needs_app, store, web, api tests, docs; Command: app.rs, mcp.rs, xws_app, command_app, routes, main, ui). Merge 5238589: first-parent diff is exactly the needs-all-ws feature diff; its tree differs from the reviewed needs head only by docs/review-log-flaky.md. No conflict resolutions. Command-chat code commits are patch-id identical to the reviewed ones (fff76fc, c11bcda, d038ba5, 5524fa3, 2205530) and the cmd files diff empty against the reviewed head.
MED  src/api/v1b2_probe_tests.rs (whole fix) — the flaky-test fix itself is not in release-next: only its review log came over (cherry-pick of the log commit); the 13-line test change is missing, so the flaky test still ships and CHANGELOG.md:9 ("Fixed: the flaky rate-limit test") is false. Fix: merge the flaky branch (keeps the reviewed hash, which the gate needs) or drop the changelog line.
MED  tools/release-check.ps1 gate — `-ReportOnly` fails: 20 commits since v0.7.2-4 have no gate-format PASS line. 11 are this branch's (the feature logs use `###` headings, and the Command-chat commits were rebased to new hashes), 9 are already on main from earlier work. The release thread must add `- date | id | hashes | PASS... |` lines (mapping above) before release.py will run.
LOW  feature interaction — after the merge the Command chat's own Needs-you entries (its home folder is a workspace key) emit `needs_you` / `needs_you_changed` on the v1 stream to clients with read on that key (`"*"` read clients). Probably intended, like its other events, but neither docs/command-orchestrator.md nor api-design says so. Not verified live.
LOW  CHANGELOG.md:7-8 — incomplete: omits create_workspace and the editable draft-brief card, the new `priority` field on `needs_you`, and that the business phone feed now ends its stream when the workspace leaves business mode or the feed is turned off. Wording is otherwise generic and accurate.
LOW  Cargo.toml:3 — still 0.7.2-4 (same as the last tag); the release thread must bump the version (and installer/Cargo.toml) and turn "Unreleased" into the version heading.
NOT reviewed: the features line by line (their own logs cover them); no live run; no full clean-export cargo test via release-check.

### release-tooling-1 (e114625): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW
LOW  tools/release-check.ps1:24 — hash tokens come from the whole PASS line, findings text included, so a hash named in a PASS line's findings ("not reviewed: <hash>") counts as reviewed — take tokens only from the third field (the hash list).
LOW  tools/release-check.ps1:31 — any subject starting "Release <digit>" is exempt whatever it changes — also require that it touches only Cargo.toml, Cargo.lock and CHANGELOG.md.
LOW  tools/release-check.ps1:33 — the docs-only exemption now covers live code: the installed command guard runs from docs/guard-proposal/orch_guard.py (8c5bd31), so guard changes skip the gate — move the guard to tools/guard/ (already planned), or exclude docs/guard-proposal/ from the exemption.
LOW  tools/release-check.ps1:15 — `2>$null` with ErrorActionPreference Stop on PS 5.1 can turn git's stderr into a NativeCommandError, so "no v* tag" shows as a raw exception rather than the message; still fails closed. Also, the gate has no tests.

### release-072-merge (81d5a0c): PASS, 0 HIGH, 0 MED, 1 LOW
LOW  tools/release-check.ps1:30 — `git diff-tree --no-commit-id --name-only -r <merge>` prints nothing for a merge commit, so merges get an empty file list and never get the docs-only exemption (each needs its own PASS line) — diff against the first parent explicitly: `git diff-tree --no-commit-id --name-only -r "$full^1" $full`. Note: the suggested `-m --first-parent` does NOT work on git 2.47.1: diff-tree ignores --first-parent and still prints the diff against every parent (31 files incl. src/ for 81d5a0c, vs the correct 4), so merges would still never be exempt (fails closed, but fixes nothing). Logged only, not fixed.

## Recurring bug patterns
Look here first.
- A safety-critical action reachable over HTTP or MCP instead of wry IPC only.
- Checks done after the body is read, or no per-route body cap.
- Tests that hit a fake path instead of the real router and guard (and no mutation check).
- Duplicated or dead code (MED or higher).

## HANDOFF
Rewritten by each reviewer on rotation: pending queue in order, open findings, tips.
