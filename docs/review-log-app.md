# Review log: app

One log per area (see dev-playbook.md §2). Reviewers commit only this file. No names, no secrets.
The release check (tools/release-check.ps1) counts a commit as reviewed only if its short hash is on a log line whose
verdict field is exactly PASS or PASS-WITH-NITS.

## Log
Format: `- date | review id | short hashes (joined with +) | VERDICT | findings`
- 2026-11-29 | app-stall-1 | b557a8e+3776d41 (rebased as b4a9e8a+b6d6c9a, range-diff identical) | PASS-WITH-NITS | Security OK: every privilege check (paused-queue pick, inject, lesson note, owe_reply, client fork guard) still reads `sender`; `acts_as` is set only by the app (schedule_resume, weekly gate), Queued has no Deserialize, so no client/agent can set it. LOW src/app.rs:1677 orchestrator scheduled-run notify still uses msg.sender=="schedule" (a resumed scheduled orchestrator run never notifies) -> role(); LOW src/app.rs:1177/1602/1021 resumed-handoff read-only tools and dup-handoff check untested (mutation to `sender` survives by eye) -> fake CLI logs args, assert --tools Read,Glob,Grep; LOW src/app.rs:3783 weekly gate: targets are busy so it is usually injected and acts_as is dropped; untested, acceptable. Not run: build, tests, mutations (brief said no build); report/handoff mutations at 1294/1286/772 judged killed by eye. Old {key: at} format covered by unit test. Prompt lines short, swap keys untouched. Diff scan clean.
- 2026-11-29 | app-stall-2 (diff-only re-review) | 30c7b0b (on 709826a+6e31b42; range-diff vs b557a8e+3776d41: both `=`) | PASS-WITH-NITS | Earlier nits: (1) src/app.rs:1679 alert now uses role(), continuation named "routine, continued after a usage limit" -> closed; (2) fake CLI logs args, thread+orchestrator handoff tests assert --tools Read,Glob,Grep on cut-off handoff and continuation and normal tools after, second-handoff refusal test in paused business ws -> closed. Ran `cargo test resume_tests` (separate target dir): 5/5 pass. Mutations run (role()->sender): M1 :1023 refusal killed (resume_tests.rs:160), M2 :1179 thread tools killed, M3 :1604 orch tools killed, M4 :1679 alert SURVIVES. LOW src/app.rs:1679 — scheduled-run alert for a continued run is untested (M4 survives; not a security guard) -> add a test that a continued schedule-role orchestrator turn calls notify, or accept. Not run: full cargo test, --ignored, clippy. Weekly-gate nit (:3784) unchanged, still accepted. Diff scan clean.

## Recurring bug patterns
Look here first.
- A safety-critical action reachable over HTTP or MCP instead of wry IPC only.
- Checks done after the body is read, or no per-route body cap.
- Tests that hit a fake path instead of the real router and guard (and no mutation check).
- Duplicated or dead code (MED or higher).

## HANDOFF
Rewritten by each reviewer on rotation: pending queue in order, open findings, tips.
