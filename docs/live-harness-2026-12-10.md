# Live test: harness-fixes (H1, H2, H5), 2026-12-10

**TL;DR:** H2 (threads and orchestrator, across a hard restart), H5 (handoff, pending label, new model) and
H1 (mix 0 → plan, sticky backend, auto→api fallback, mix 0 override) all behaved as planned. One observation (LOW), below.

## Setup (own instance only)
- Debug build of `harness-fixes` at 8777908 (4889a82 plus the doc-comment fix), `CARGO_TARGET_DIR` = a scratch target.
- Scratch `ORCH_HOME`, scratch workspace. `settings.json` written with `python -c` and `os.path.abspath`.
  `cli_path` was checked after each of the 3 launches and before any message: it was the fake every time.
- Fake CLI: `--help` prints `--settings --system-prompt-snapshot`. Each call logs argv, `--resume`, `--model`,
  whether `ANTHROPIC_API_KEY` is set, the first stdin message and the full `--append-system-prompt-file` text.
  A `limit-once` marker makes the next plan run answer with a usage-limit result. A `slow` marker delays the answer.
- Launch: Python launcher. It creates a hidden desktop, starts the exe suspended at BELOW_NORMAL inside a job
  object it owns (KILL_ON_JOB_CLOSE), and records the PID, exe path and creation time. To stop it, it re-checks
  both and only then ends the job. 3 runs (PIDs 31928, 39412, 18480). Each one stopped with "job ended after exe
  path and creation time matched", confirmed gone with `tasklist /FI "PID eq …"`. Nothing opened on the user's desktop.
- Driven with `ipcCall` over WebView2 CDP in the hidden page (`notes_user`, `mix`, `thread_create`, `send`,
  `configure`, `settings_user` with a fake API key). State read from `/api/state` over HTTP.
- The fake logged 20 CLI calls. Every turn went through the fake.

## Results
| Check | Evidence (fake call #) | Result |
|---|---|---|
| H2 thread | t1 #0–#2: new, resume, resume **after app restart**. System prompt byte-identical (sha 44a43ba5…, 3005 B, still RULE-A). | PASS |
| H2 rules block | Rules set to RULE-B after the restart. #3 message starts `[rules updated] … RULE-B … [/rules updated]`, prompt unchanged. #4 has no block. | PASS |
| H2 orchestrator | Brief BRIEF-1. #8 new, #9 resume, restart, #10 resume. Prompt byte-identical #8–#12 (sha 735aa72f…, 9389 B). Brief changed to BRIEF-2: #11 gets `[notes updated] … BRIEF-2 … [/notes updated]`, #12 has none. The frozen prompt keeps BRIEF-1. | PASS |
| H5 handoff | `configure t1 model=claude-haiku-5-5` with a session. #5 is the `[handoff]` request, resuming the old session with no `--model` (old model). #6 is a new session, `--model claude-haiku-5-5`, fresh prompt (RULE-B). #7 resumes it on haiku. | PASS |
| H5 state | While pending: `model ''`, `next_model 'claude-haiku-5-5'`. After: `model 'claude-haiku-5-5'`, `next_model null`. | PASS |
| H5 UI | While pending, the DOM tree meta read `default → haiku after handoff·medium` (ui/app.js:366). | PASS |
| H1 mix 0 | With an API key set and mix 0: t0 #13 ran with no API key (plan), `session_backend plan`. All earlier turns were also plan. | PASS |
| H1 sticky | Mix 1: t2 #14 started on api. Resumed #18 still api, although the split (share 0.33 ≥ 0.1) would now pick auto. | PASS |
| H1 fallback | Mix 1, `limit-once`: t3 #15 plan run was limited. #16 api retry resumed the same session with the "cut off by a usage limit" prompt. `session_backend` = `api`. #17 resumed straight on api (no plan attempt). | PASS |
| H1 mix 0 override | Mix back to 0: t2 #19 resumed on plan (no key). | PASS |

## Observation (LOW, not fixed here)
- After the mix 0 override (#19), t2's stored `session_backend` is still `api`. It is written only when a session
  id first appears (`src/app.rs:1676`) and on fallback (`:1742`). If the mix later goes back to 1–9, that session
  resumes on api after having run on plan. Either intended ("mix 0 is momentary"), or the override should also
  rewrite the stored value. Reviewer's call.
- The first orchestrator turn after a restart (#10) again carries the `[context]` block (mix, timing). It is part
  of the message, not the system prompt, so H2 is unaffected.

## Not covered
- A real Claude Code CLI (by design). `--system-prompt-snapshot off` behaviour is the CLI's own.
- A settings (`[settings updated]`) head change for the orchestrator. Only notes and rules were changed live.
- The orchestrator's own model change (out of scope in the plan).

## Cleanup
Instance stopped (see above). Deleted the scratch home, workspace, fake CLI and tools folder, and the scratch target
(logged in `.orchestrator/cleanup-log.md`).
