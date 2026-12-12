# Live test: slim-c, review packets (task-29 slice C), 2026-12-12

**TL;DR:** every check in plan §2 C passed on our own instance: review_open → spawn with review=rv-1 → the fake
CLI called review_verdict over its own MCP config. The store, verdict.md, the log line and `[context]` all matched.
A second thread was refused, forged verdict.md files were ignored, and junctions in docs/ and at rv-<n> were refused.
One LOW observation (below): `[context]` says "logged in <log>" even when the log append was refused.

## Setup (own instance only)
- Exe: the `slim-c` debug build, used as built (mtime 14:50:34, 28 s after merge 2992a54; no src/ change since).
- Scratch folder under %TEMP% holding `ORCH_HOME`, the workspace (`ws`, seeded in state.json so the default
  workspace was never used), `outside` (junction targets) and the tools. settings.json was written with `python -c`
  and `os.path.abspath`. `cli_path` was read back after launch and before the first message: it was the fake.
- Fake CLI (Python behind a .cmd): `--help` prints the optional flags. It reads `--mcp-config` and the first
  stdin message, then runs each `LIST` (tools/list) or `CALL <tool> <json>` line of that message over the
  session's own MCP URL and secret. It logs argv, the message and every reply. 15 calls, all to the fake. No model ran.
- Launch: a scratch Python driver created a hidden desktop and started the exe suspended at BELOW_NORMAL inside
  a KILL_ON_JOB_CLOSE job it owned (PID 29424). To stop, it re-checked the exe path and creation time, then ended
  the job ("job ended after exe path and creation time matched"). `tasklist` then showed no PID 29424.
  Orchestrator turns were sent with `ipcCall('send')` over WebView2 CDP in the hidden page. State was read from
  `/api/state` and from state.json. Nothing opened on the desktop.

## Results
| Check | Evidence (fake call #) | Result |
|---|---|---|
| review_open | #0: rv-1 (fresh, log `docs/review-log-e2e.md`) and rv-2 (rereview) opened, CONTEXT.md written (Reads/Does/Writes/Check as documented). A `../outside/...` log was refused. The orchestrator's tools/list has review_open, not review_verdict. | PASS |
| spawn review=rv-1 | #1: `rev1` started, role `reviewer`, `--strict-mcp-config --disable-slash-commands`. Brief starts "Read .orchestrator/reviews/rv-1/CONTEXT.md first". A 2nd spawn `rev1b` with review=rv-1 was refused: "already bound to thread rev1". | PASS |
| review_verdict | #2 (rev1, 7 tools incl. review_verdict): rv-2 refused ("isn't bound to this thread"). rv-1 recorded FIX-REQUIRED: "wrote …/verdict.md; appended to docs/review-log-e2e.md". A second call was refused: "already has a verdict (FIX-REQUIRED); reviewers are single-turn". | PASS |
| store / verdict.md / log / [context] match | store rv-1: closed, bound rev1, FIX-REQUIRED, 4-line text. verdict.md has the same text and the "never read back" header. Log: seed line kept, plus `- 2026-12-12 rv-1 fresh: FIX-REQUIRED on aaa111,bbb222 (e2e, rev1)`. #3 `[context]`: `rv-1 fresh aaa111..bbb222, thread rev1: FIX-REQUIRED (3 more lines), logged in docs/review-log-e2e.md`. | PASS |
| second thread refused | #5: an unbound `intruder` thread has no review_* tool (23 tools). review_verdict on rv-1 (closed) and rv-2 (open) was refused: "only available to a reviewer spawned with spawn_thread review=<id>". | PASS |
| hand-written verdict.md ignored | `PASS` forged in rv-1 before the verdict: replaced by the real one. Forged again after the close, and in open rv-2: #6/#13 `[context]` still show rv-1 FIX-REQUIRED and rv-2 "open, no verdict". | PASS |
| junction at docs/ | `ws/docs` turned into a junction to `outside`. #12 rv-3 verdict recorded (store PASS-WITH-NITS, verdict.md written), log refused: "docs: a link or junction is in the path; nothing was written". The outside file still holds only its seed. | PASS |
| junction at rv-<n> | rv-4 (plan, role `plan-reviewer`) swapped for a junction after open. #11 verdict recorded PASS, and "…/rv-4: a link or junction is in the path; nothing was written". The outside target stayed empty. rv-5 junction planted before review_open: #7 "packet is open in the app, but …/rv-5: a link or junction…". The target stayed empty. | PASS |
| closed-reviewer tip (extra) | #7 send_to_thread rev1: reply carries the "packet is closed … open a new packet" tip. #8 rev1's tool list is unchanged (still 7, incl. review_verdict). | PASS |

## Observation (LOW, not fixed here)
- `[context]` says "logged in <log>" whenever the packet has a log path, even when the append was refused
  (`src/app/reviews_app.rs` review_context, `if p.log.is_empty()`). Repro: in #13, rv-3 reads
  `PASS-WITH-NITS (1 more lines), logged in docs/review-log-e2e.md` although #12's reply said the docs write was
  refused and neither log file has an rv-3 line. The reviewer's tool reply is right; only the orchestrator's summary
  overstates it. Fix: drop "logged in", or keep a store flag for a log write that landed. Reviewer's call.

## Not covered
- A real Claude Code CLI (by design), and the CLI's own handling of `--strict-mcp-config`.
- A shared workspace (tools not offered there) and `batch` refusal: unit-tested only, not run live.
- The 100-closed-packet prune and a restart of the app with packets open.

## Cleanup
Instance stopped (above). Scratch folder and `D:\orch-targets\slim-c` deleted, logged in `.orchestrator/cleanup-log.md`.
