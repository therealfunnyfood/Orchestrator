# Brain live E2E (task-19, 0.8.4), 2026-12-11

Branch `brain-int`, source = ed7a43f (later commits on the branch are docs only; `git diff ed7a43f HEAD -- src ui Cargo.toml` empty).
**Verdict: checks 1–4 PASS live; check 5 PASS as built URI only (unit tests, not the live op). 0 real bugs found.**

## Setup (own instance only)

- `cargo build -q` with a private `CARGO_TARGET_DIR`; exe = `<that dir>\debug\orchestrator.exe`.
- Scratch `ORCH_HOME` + scratch workspace `ws-alpha` (both outside the repo). `settings.json` written by `python -c`-style
  script with `os.path.abspath`; `cli_path` re-read after each launch and before any message: the fake `.cmd`.
- Fake CLI = `.cmd` -> python script: `--help` prints `--settings`; per turn it logs argv, copies the system-prompt file and
  MCP config, runs scripted MCP calls (as that session, with its own secret) and prints one `result` line. 4 turns in
  total, all fake; no real `claude` ran.
- Launcher: new desktop (`CreateDesktopW`), `CREATE_SUSPENDED | CREATE_NO_WINDOW | BELOW_NORMAL`, assigned to a Job Object
  it owns (KILL_ON_JOB_CLOSE), then resumed. Run 1 PID 42688, run 2 PID 26712. Stop = re-check exe path + creation time,
  then `TerminateJobObject` only. Both logs: "exe path and creation time match: True / job ended"; PIDs gone afterwards.
  Nothing opened on the user's desktop. No kill by name or tree.
- Driven over WebView2 CDP in the hidden page: `ipcCall(op, body)` for window ops, `fetch` with the page's own token for HTTP.
- Seed (0.8.x shape, no `brain_migrated`): `projects[ws]` brief/rules/tuning/lessons, `lessons`, `dev_lessons`,
  `business_lessons`. Pinned total is tiny (well under budget), so the known wake loop was not triggered.

## 1. Seeded store migrates; pinned notes exist; prompt matches: PASS

- `state.json` after start: `"brain_migrated": 1`.
- IPC `brain_list` ws: Project brief, Project lessons, Project rules, Tuning notes, all `pinned: true`, `source: "import:<hash>"`.
  central: Business lessons (shared), Dev lessons (shared), Lessons about the user (orchestrator), all pinned.
- IPC `brain_note ws rules/project-rules.md`: body `RULE-ONE never force push`, `source import:327c781ae5a2`.
- Orchestrator turn #0, system-prompt file copied by the fake: each old section heading is present with its exact old
  text after it (brief, rules, tuning, lessons about the user, dev lessons, project lessons: 6/6 True). Business lessons
  are correctly absent in a development workspace. A `Brain (saved notes)` tools line is appended.
- `GET /api/brain/list` with the token: **404**.
- After a hard restart (job ended, state.json edited, relaunched) the pinned notes' md5 were unchanged (`md5sum -c` OK):
  migration is idempotent.
- Not done: a byte-for-byte comparison against a prompt from a real 0.8.2 binary (none was built). The comparison is
  per section, against the seeded field text.

## 2. Thread `brain_write`: PASS

Thread `worker1` (fake turn, calls made over MCP as that thread):

| Call | Result |
|---|---|
| write "Build needs the lock" (gotcha) | `saved workspace note gotchas/build-needs-the-lock.md`; file has `source: "thread:worker1"`, `confidence: inferred`, `pinned: false` |
| write with `scope: central` | `error: workers write their own workspace Brain only ... ask the orchestrator to save a central note` |
| write with `pinned: true` | `error: threads can't pin notes; ask the orchestrator to pin it` |
| write title "Project rules" (overwrite a pinned note) | `error: can't replace rules/project-rules.md: it is pinned ...` (file unchanged: last line still `RULE-ONE never force push`) |
| write a PEM private-key-shaped body | `error: refused: this looks like a secret (a private key)` ; `grep -rl PRIVATE` over ws + central Brain: no hit |
| `brain_search "cargo lock"` | finds the new note |
| `tools/list` for the thread | brain tools: `brain_search, brain_read, brain_write` (no `brain_tidy_propose`) |

## 3. Commit toggle rewrites `.gitignore`: PASS

IPC `brain_commit`: default file `*\n`; `on:true` -> `*\n!brain/\n!brain/**\nbrain/.obsidian/\n`, `brain_list.commit` true;
`on:false` -> back to `*\n`, `commit` false (`state.json` `brain_commit: false`). With a hand-edited `# mine\n*\n`,
`on:true` is refused ("has your own rules; the app won't overwrite it") and the file is unchanged.

## 4. Tidy report -> proposal -> apply one ticked item: PASS

- Restart with `brain_tidy_last["ws:<ws>"] = 0`; seeded `facts/old-fact.md` (unpinned). The tick sent the orchestrator one
  report: `Brain tidy report for this workspace's Brain (...). 2 finding(s): - orphan: facts/old-fact.md ... - orphan:
  gotchas/build-needs-the-lock.md ...` (paths and facts only, no note bodies).
- Orchestrator (fake) called `brain_tidy_propose` (archive the lock note, edit old-fact): `proposal n1 is waiting for the
  user (2 item(s)). Nothing changes until they approve.` Before apply, both files unchanged.
- Card `n1` kind `brain_tidy`: `/api/needs` and `/api/state` carry only `{hash, notes, op, titles}` per item.
  Markers `OLD-BODY-TEXT-MARKER`, `NEW-BODY-TEXT-MARKER`, `Run cargo one at a time` appear in neither response
  (needs: 0 hits). `/api/state` does contain `RULE-ONE` / `BRIEF-ONE`, but at `.project.brief`, `.project.rules` and
  the thread's frozen prompt: the old fields, which 0.8.x already showed; not the tidy card.
- Window op `brain_tidy_diff {id:n1}` returns the old/new text (redacted) for both items.
- HTTP `POST /api/brain_tidy_apply`, `/api/brain/tidy`: **404**.
- `brain_tidy_apply` with a made-up hash: `deadbeef isn't an item of this card`. Then with only the archive item's hash: ok.
  Result: `gotchas/build-needs-the-lock.md` moved to `brain/archive/`, `log.md` line `archived ... to archive/...`;
  `facts/old-fact.md` untouched (still OLD-BODY); its hash is in `brain_tidy_rejected`. A second apply: `n1 is already done`.
- The apply sent the orchestrator one follow-up turn ("[the user decided the Brain tidy]"). 60+ s later still 4 fake
  calls in total: **no repeated reports or turns** (known wake loop needs an over-budget seed; not triggered).

## 5. "Open in Obsidian": built URI only

- **The live op `brain_open` was NOT called.** An `obsidian` URL handler is registered on this machine
  (`reg query HKCU\Software\Classes\obsidian` found it), so the real op would launch the user's Obsidian.
- `cargo test -q obsidian` (private target dir): **5 passed, 0 failed** (`brain_obsidian_uri_encodes`,
  `brain_obsidian_uri_refuses_outside_paths`, `brain_obsidian_uri_none_refuses_a_linked_parent_folder`,
  `obsidian_open_records_only_an_obsidian_uri` with the recording stub, `real_opener_is_hidden_rundll_and_checks_the_uri`).
- URI shape (`src/brain.rs:858-866`, percent-encoded, forward slashes) for the scratch vault, computed by the same rule:
  `obsidian://open?path=C%3A%2FUsers%2F...%2Fws-alpha%2F.orchestrator%2Fbrain` (note: `...%2Fbrain%2Ffacts%2Fold-fact.md`).
  The live app's own URI output was not captured.

## Not tested

- UI clicks (cards, Brain tab, toggles) were not clicked; ops were called directly over IPC as the page does.
- Real Obsidian launch; real claude turns; central-scope tidy; phone path for the tidy card; the over-budget wake loop (known).

## Cleanup

Job ended twice (above). Scratch home, workspace, fake CLI, tools, the private target dir and build/test logs deleted;
logged in `.orchestrator/cleanup-log.md`.

## Re-check: over-budget path on the merged build (2026-12-12): PASS

Build: brain-int `e40b6b2`/`aead8b8`, `target\debug\orchestrator.exe` built 00:08 (not rebuilt; a copy was run, sha256 8c00e617c5c2…).
Same harness as above (scratch `ORCH_HOME`, fake CLI, hidden desktop, BelowNormal, own Job Object; PID 42268, stopped by
ending the job after the exe path + creation time matched; PID gone). Obsidian never launched. `cli_path` checked = fake before any message.

Seed: migrated workspace Brain plus 3 pinned notes of 7000 chars each (`Alpha big`, `Beta big`, `Gamma big`), body starting
`ZEBRA-MARKER-7731`. The 4 migrated mirrors plus the first two big notes fill the 4500-token budget, so `Gamma big` is left out.
Run 00:11:25–00:16:30 (about 5 min, 8+ ticks of 30 s). Orchestrator turns counted from the fake CLI's call log (one file per turn):

| Phase | Turns (fake CLI) | Tidy reports | Heads-up Needs |
|---|---|---|---|
| 3 user turns at 00:11:25, 00:12:15, 00:13:05 (2 m 34 s watched, no more) | 4 = 3 user + 1 report | **1** (000:11:38; `over_budget`, "about 5283 tokens; the budget is 4500") | **1** (n1): title `1 pinned workspace note(s) left out of the prompt`, details `Left out: Gamma big.` |
| After the final wait: no new turns appeared between 00:13:59 and the next step | still 4 | still 1 | still 1 |
| Step 5: add pinned `Delta big` (state changes to {Delta, Gamma}), 1 user turn at 00:14:06, wait about 75 s + 65 s | 6 = +1 user +1 report | **2 total** (second at 00:14:08: "about 7036 tokens") | **2 total** (n2): `2 pinned workspace note(s) left out ...`, `Left out: Delta big, Gamma big.` |

- No repeated turns: the 30 s ticks after each report started nothing (turn count stayed 4, then 6, over the extra waits).
- The marker: `ZEBRA-MARKER-7731` is absent from both heads-up Needs (checked on the whole Need JSON), from both tidy reports sent
  to the orchestrator, and from the transcripts (`grep -c` = 0). Reports and heads-ups carry paths/titles and token counts only.
- `state.json` holds one `brain_over_seen` entry for the workspace scope (`bea5efa780d0`), replaced by the new state's hash.
- The known loop is fixed on this build. Not tested: the central scope, a state that ends (unpin back under budget, then over
  again), a restart with the same over-budget state.
- Cleanup: scratch folder and the instance's own prompt files deleted.
