# Dev playbook

How work is planned, built, reviewed, handed off and released here. It copies **another project's process** ("the first project" below: one worktree
per task, fast-forward-only integration, independent review, guard hooks) cut down to a small Rust desktop-app repo,
and keeps what is good from **a second project's playbook** ("the second project": red teams with mutation probes, levels of "verified",
checklists, report and commit formats, the gotchas list; §10–§18). Where the two disagree, the
stricter rule wins.

Sources: the first project's own survey of its process (2026-11-29, KEEP/SIMPLIFY section), the second project's rulebook, and the earlier
version of this page. The first project's task registry (`coord.py`) is **not** copied: our orchestrator app already provides
threads, the Needs-you list, `send_to_thread` and `message_orchestrator`.

**TL;DR**
1. Code is written by Opus at medium. Everything else uses the cheapest model that doesn't change the outcome.
2. `main` plus **one worktree per parallel builder** (`..\orch-<name>`). Fast-forward only. Guards (hooks) make the
   common accidents fail loudly.
3. Every shipped change gets a fresh, read-only Opus review with one verdict word. Security changes also get a red
   team. **No commits on a branch while it is in review.**
4. Every report ends with the same four-line evidence block: tests, clippy, docs, human-check.
5. Reviewers rotate often (about 40% context or 5 reviews); builders rarely. Scratch is per run and deleted. Worktrees
   are removed after merge.
6. **Nothing ever touches the user's screen.** UI/input tests are `#[ignore]` or run on a hidden desktop.
7. Only reviewed commits get released, from `main`, by the release tool.

---

## 1. Roles and models

| Role | Model, effort | Notes |
|---|---|---|
| **Planner** | Opus medium | Only for features spanning more than one module or touching the API or security model. Writes a plan doc (like `docs/api-design.md`) with a decision table. |
| **Builder** | **Opus medium** | The first project's rule: any job that writes code uses Opus. Spawn builders with `model: claude-opus-5-5` explicitly: the app's `builder` role defaults to Sonnet. **Opus high** for auth, pairing, signing, crypto or IPC-gate code, and after two failed tries at the same approach. Sonnet medium only for doc-only and mechanical edits. |
| **Reviewer** | Opus medium; **Opus high** for auth, pairing, signing, crypto, IPC gate | Fresh thread, read-only. One reviewer on the final tree is enough (the first project's two-stage review is dropped until three or more builders run at once). |
| **Red team** | Opus high, fresh | Only for the security surface (§3, stage 3). |
| **Release owner** | Sonnet medium | Runs the release recipe on reviewed hashes only. Release and docs: Sonnet medium. |
| **Lookups, log scans** | Haiku low, or a sub-agent | "Does this file exist", searches. |

No standing records thread: whoever hears a user decision writes it down (§8).

## 2. Git model and guards

### Layout
- `main` is the integration branch. It only moves **fast-forward**.
- The main checkout (the repo root) holds the user's and the orchestrator's own work. A single
  builder doing docs may commit there.
- **Every parallel builder gets its own worktree:** `git worktree add ..\orch-<name> -b <name>` from the latest
  `main`. All code edits, builds and commits happen there, and `cd` into it **in the same command**
  (`cd ..\orch-<name> && git commit ...`; in sh, `cd X || exit 1`, never `cd X;`). The first project's worst "tested main instead of
  my task" incident was a `cd` that failed before a `;`.
- Landing: rebase or merge the latest `main` into your branch, rerun the checks, get the review, then from the main
  checkout `git merge --ff-only <name>`. If `main` moved, update and re-check; never force it.
- Stage **named paths only**. No `git add -A`, `commit -a`, stash, `reset --hard`, rebase or amend in the shared tree.
  Fix mistakes with a new commit. Before every commit: `git status`, `git diff --cached --stat`, then the privacy
  scan (§5, rule 1).
- Install the hooks in a fresh clone with `tools/install-hooks.ps1` (git hooks aren't versioned; worktrees share the
  main hooks folder, so one install covers all).

### The guards (speed bumps against accidents, not security)

| Guard | File | Stops | Override (deliberate only) |
|---|---|---|---|
| Commit guard + privacy scan | `tools/hooks/pre-commit` | `src/`, `ui/`, `tools/`, `installer/` or `Cargo.*` committed in the **main checkout** (docs and review logs may go to main); `HANDOFF.md`, `.env`; over 30 files; privacy hits | `ORCH_ALLOW_MAIN_COMMIT=1`, `ORCH_ALLOW_BIG_COMMIT=1` for one commit |
| Ref guard | `tools/hooks/reference-transaction` | `main` moving anything but forward; deleting `main` or any branch checked out in a worktree | `ORCH_ALLOW_REF_REWRITE=1`, logged to `.git/orch-ref-guard.log`; needs the user's go |
| Push scan | `tools/hooks/pre-push` | privacy hits in unpushed commits | none: fix the commit |
| Command hook (installed as a PreToolUse hook, project settings) | `docs/guard-proposal/orch_guard.py` (Claude Code PreToolUse) | git/rm/kill accidents (S1–S4), UI tests and input injection (S5–S7), pushes (H1), the installed app or its data (H4, H5), editing the guard itself (H6) | `ORCH_GUARD_ALLOW=<rule>` for S rules (self-serve, logged); H rules need the user's quoted go via `orch_guard.py allow <rule> --minutes 30 --user "..." --by <owner>`. Log: `.git/orch-guard.log` |
| Release tool | `tools/guard/release.py` | two releases at once; releasing a commit not on `main`; unreviewed commits | none |

Details and the settings snippet are in `docs/guard-proposal/README.md`. The hooks back up the written rules in §5;
they don't replace them, so follow the rules anyway.

Known gaps (the hooks don't see these): git skips `pre-commit` for cherry-pick, revert and rebase, so those are banned
in the shared tree by rule; the command hook runs only when Claude Code runs it. A block message names the rule and
the exact override. **Don't override on reflex:** read why it fired, and say so in your report when you override.

The first project's lessons for guards: keep the hook fast (CPU starvation makes hooks time out and block everyone, so heavy
jobs run at low priority); every false positive becomes a permanent pass-case in the guard's tests; changes to the live
guard go through the orchestrator.

## 3. The review pipeline

| # | Stage | Who | Checks |
|---|---|---|---|
| 0 | **Plan** (big features only) | Planner | `docs/<topic>.md`: decisions in a table, definition of done per item, the threat model in two lines, what's out of scope. |
| 1 | **Self-check** | Builder | Evidence block (§4) filled in honestly after the last edit. Staged-diff scan. **Mutation check** on any guard it added. Then commit and send the review request. |
| 2 | **Review** | Fresh Opus reviewer | Correct against the plan (decision tables win; later decisions win). Safety-critical actions only over wry IPC, never HTTP; no guard loosened; fails closed. No secrets or personal names. Diff stays inside the brief's area. Tests exercise the real router and guard, and a regression test was seen failing on the old code. **Duplicated or dead code is at least MED.** New files actually committed (`git show --name-only`). The reviewer works in a **throwaway worktree** at the hash, re-runs the builder's probes, adds mutations of its own, and runs clippy and tests there. |
| 3 | **Red team** | Fresh Opus, high | For changes to API auth, pairing, signing, approvals, the IPC/HTTP split or the token guard. Runs before a flag goes on or a feature ships, and again after a NO-GO. Threat model: an agent running as the same Windows user, holding the shared token, MCP secrets and `instance.json`, able to script the webview. Proves an exploit before calling it one; report and probes go in `docs/qa/`. |
| 4 | **Release check** | Release owner, scripted (`release.py`) | Every commit since the last release tag appears in a review log with PASS or PASS-WITH-NITS, and `cargo test` passes on a clean export of that exact commit, with a timeout. |
| 5 | **Re-review** | Same or fresh reviewer | After FIX-REQUIRED: **diff-only** review of the fix commits, each earlier finding checked off. Brief: the re-review template in §7, never a retold fresh brief. |

**No commits while in review.** From the moment a review request goes out until the verdict, the builder commits
nothing to that branch (the first project: two resubmits crossed with accepts and wiped them). New work goes on a new branch or
waits. A changed commit after acceptance needs a new verdict. Fixing after FIX-REQUIRED is the one exception, and the
re-review is diff-only.

**Three-round rule** (the second project): still FIX-REQUIRED after three rounds? Stop patching. Simplify with a fail-closed rule
or put it behind a default-OFF flag, then review that.

### Mutation check
For every security or isolation test: remove or weaken the guard it protects (one change at a time, in a throwaway
worktree or export). The test must now fail; a surviving mutation is a finding. **Builder and reviewer both actually
run it** and report which mutations they tried, e.g. "18 of 18 killed; R2 (cancel not owner-only) survives -> NIT".
"I reasoned it would fail" doesn't count.

**Reviewers mutate with Bash** (user decision 2026-12-12): the `reviewer` role has Bash but no Edit/Write. Make a
detached throwaway worktree at the reviewed hash (`git worktree add --detach <scratch>\rev-<id> <hash>`), apply each
mutation there with `git apply` from a heredoc with a **quoted** delimiter (`<<'EOF'`, which keeps backslashes and `$`
literal), run the test, then `git -C <scratch>\rev-<id> checkout -- .` before the next one. Remove the worktree at the
end. Never touch the builder's worktree. This is the one documented exception to "backslash files go through Write/Edit"
(§5 rule 16, §16): it applies only to a patch inside a reviewer's throwaway worktree.

### Verdict words
First line `VERDICT: PASS | PASS-WITH-NITS | FIX-REQUIRED`, then one finding per line:

```
HIGH|MED|LOW  src/file.rs:123 — problem — concrete fix
```

- **PASS**: ship it. **PASS-WITH-NITS**: ship it; nits go in the next commit or the open-items list.
- **FIX-REQUIRED**: at least one HIGH or MED. (The first project's P1/P2 reject, P3 is non-blocking.) Any cheat to
  green (§11: weakened assertion, skipped or ignored test, `#[allow]`, hardcoded expectation, loosened gate) is
  FIX-REQUIRED.
- Red-team reports answer each question **GO / NO-GO** with counts ("0 HIGH, 2 MED, 5 LOW").
- Every review says what was **not** reviewed: files skimmed, tests not run, checked by eye only.

### Review packets
Prefer a packet for every review: `review_open`, then `spawn_thread review=<id>`; the reviewer records its verdict
with `review_verdict` and the app writes `verdict.md` and the log line (docs/review-packet-protocol.md).

### Review log
One log per area, `docs/review-log-<area>.md` (`-api`, `-app`, `-release`, ...), committed, no names or secrets. The
reviewer commits **only** this file. Parts: **Log** (one line per verdict, e.g.
`- 2026-11-29 | api-071 | 10791df+23c1c4b | FIX-REQUIRED | HIGH pairing approvable over HTTP`), **Recurring bug
patterns** (the next reviewer looks there first), and **HANDOFF** (rewritten at rotation).

### Reviewer rotation and independence
- Rotate at **about 40% context or 5 reviews**. The user's rule (via the first project): hand reviewers off often, builders rarely.
- **Fresh** = a new thread (not a fork), briefed with hashes, spec sections, threat model and earlier findings, but
  **not** the builder's own conclusion.
- No self-review. A red team is never the reviewer of the same slice. Reviewers report only to the orchestrator and
  never merge or release.
- Reviewers are read-only: build and test only in a throwaway worktree or `git archive` export under their own
  scratch dir (§6), never inside a builder's worktree, and commit nothing but their log.

## 4. The evidence block (fixed)

The first project grew about 60 free-form evidence keys and regretted it. We have exactly four. Every builder report, review
request and release note carries them, in this order, with `n/a` only when truly not applicable (and why):

```
tests:        <command> at <hash>: <n> passed, <n> failed, <n> ignored. Mutations: <n of m killed | none, no guard added>.
clippy:       cargo clippy --all-targets -- -D warnings at <hash>: clean | <warnings>.
docs:         <files updated: playbook / api-design / CHANGELOG / review log / none needed, and why>.
human-check:  <L1..L4> per deliverable. L1 unit-tested · L2 ran in a scratch instance · L3 live but muted ·
              L4 confirmed by the user. "pending: <who/when>" if it needs the user; never invent a trial.
```

A reviewer rejects a missing, empty or stale line (wrong hash). "Pending" is allowed for `human-check` only, and the
report must list it under "NOT tested". Unit-tested-only is reported as exactly that.

## 5. The rulebook core (every thread reads this)

Keep it to one screen.

1. Never commit `.env`, API keys or personal details. Before every commit run the staged-diff scan:
   `git diff --cached | grep '^+' | grep -iE '<the scan pattern in HANDOFF.md>'`, and stop on any hit. Fixtures use
   neutral names. Never commit `HANDOFF.md`. The hooks run the scan too; they don't replace you.
2. Commits end with the `Co-Authored-By:` line from the brief.
3. No history rewrite, no force-push, no deleting old release assets, no pushing anything but the release flow.
4. Test only in your own instance: `target\debug\orchestrator.exe` with `ORCH_HOME` set to a scratch dir and the
   fake CLI: a `.cmd` whose `--help` lists `--settings` (or every turn is refused as "too old"), which logs its
   arguments and sleeps. Write `settings.json` so the backslashes in `cli_path` survive (a broken file silently loads
   defaults and runs the real CLI), and check `cli_path` after launch, before any message. See `docs/live-test-cmd.md`. Confirm no real `claude.exe` runs. Never launch, stop or change the
   installed app or its data; never test in other workspaces. Stop only processes you started.
5. **Never touch the user's screen.** No test or script opens visible windows, moves focus or injects input
   (`SendInput`, `SendMessage`/`PostMessage`, UIA on the user's desktop). UI/input tests are `#[ignore]` by default,
   or run on a separate hidden desktop (`CreateDesktop`). Ask the orchestrator before anything that could show.
6. Safety-critical actions only over wry IPC or signed phone intents, never HTTP or the shared token. Never loosen a
   guard to make a feature work.
7. Edit only your area, in your worktree. Stage named paths only.
8. No "done" or "verified" without the evidence block (§4).
9. Every bug gets a regression test you saw fail on the old code. Every security test survives a mutation check. Look
   for sibling bugs.
10. Reuse before rewriting. Duplicated or dead code is a review finding.
    **No cheating to green** (details in §11): fix the root cause, never weaken or skip a test,
    silence a lint, or loosen a gate.
    **Surgical change:** smallest clean change, only the files needed; flag a brief's flaw in 2 lines before coding.
11. Ask before anything outward-facing beyond the release flow, or hard to undo.
12. Be usage-conscious: grep before reading, run the smallest test while iterating, cheapest model that does the job,
    escalate after two failed tries.
13. Write for the user plainly: TL;DR first, one recommendation. Needs from the user go on the Needs-you list, never
    only in chat.
14. Say exactly how far a thing got (§10 levels). "Unit-tested with fakes" is never "verified"; a feature isn't done
    until its consumer calls it. Disclose every rule you broke; a disclosed mistake is handled, a discovered one costs
    trust.
15. Measure the stated diagnosis before fixing it (the first guess has been wrong often). After two failed tries,
    change approach or ask. Never stop silently: every turn ends with a report or a question.
16. Files containing a backslash, quote or Windows path are written with Write/Edit, never heredoc or `python -c`.
    Kill by PID, never image name. Every subprocess and every held shared resource has a timeout.
17. Long checklists, templates and the gotchas list are in §10–§17. Search §16 for the symptom before debugging, and
    run the §12 checklist before you commit or report.

## 6. Scratch, disk and load

- **Scratch per run:** one folder per run, e.g. `%TEMP%\orch-scratch\<thread>-<date>\` (or `ORCH_HOME` for your test
  instance). Never put scratch inside a worktree or the repo. **Delete it when the run ends** and report the size
  freed. Review exports (`git archive`) go there too.
- **Worktree cleanup after merge:** once your branch is fast-forwarded into `main` and the release (if any) is out,
  from the main checkout run `git worktree remove ..\orch-<name>` (without `--force`: if it refuses, something is
  uncommitted, so look). Then `git branch -d <name>` (the ref guard refuses
  deleting a branch that is still checked out, so remove the worktree first). Never `git worktree prune`, and never delete directories under `.git`.
  `target\` is 1–10 GB per worktree; the first project needed a 370 GB manual cleanup. Cap yourself at **three live worktrees**;
  a builder that finishes removes its own. If you share a `CARGO_TARGET_DIR`, say so in the brief.
- **Load:** heavy builds one at a time, low priority, `-j4` / `--test-threads=4`. Never stress the user's PC.
- **Windows traps:** Git Bash mangles `/tmp`-style paths (`MSYS_NO_PATHCONV=1`); CRLF into sh scripts breaks them
  (LF only); `;` after a failed `cd` keeps going (use `|| exit 1`); backslashes inside heredoc JSON.

## 7. Briefs and handoffs

### Brief (orchestrator to a thread)
Fill every field; write "none" rather than dropping one.

```
Mission:          one sentence, the outcome in the user's terms.
Why / user said:  the user's words, briefly, with the date.
Area:             you own <paths>, in worktree ..\orch-<name>. Do not edit <paths>.
Read first:       docs/dev-playbook.md, HANDOFF.md §<x>, docs/<plan>.md §<y>.
Current state:    HEAD <hash>; released <version>; known open items.
Decided / ruled out: what not to re-investigate.
Deliverables:     1. <item>: done when <predicate>, level L<n>.
Shared resources: release owner yes/no; scratch dir and port.
Hard limits:      read-only / no release / no network / no screen / ...
Model, effort:    Opus medium (code) | Opus high (auth/crypto) | Sonnet medium (docs, release) | Haiku low.
Report:           outcome · commits · evidence block (§4) · NOT tested · open questions + recommendation.
```

### Review briefs (orchestrator to a reviewer)
Spawn every reviewer with `role=reviewer` (`plan-reviewer` for plans), as a new thread each time. With a review packet
(docs/review-packet-protocol.md) the packet's CONTEXT.md carries the fields below; the brief only adds what it lacks. Don't retell this
playbook: the role text and §3 already hold the rules. Fill each field or write "none".

Fresh review:
```
Fresh review of <slice> (<area>). Range: git diff <base>..<head> on branch <name> (worktree <path>).
Plan: docs/<plan>.md §<n> (decisions win). Area: <paths>. Extra checks: <mutations/guards to try, or none>.
Verdict ≤12 lines: PASS / PASS-WITH-NITS / FIX-REQUIRED, then one finding per line (SEV file:line, problem, fix), then NOT reviewed.
```

Diff-only re-review (after FIX-REQUIRED):
```
Diff-only re-review #<n> of <slice>. Range: git diff <fixbase>..<fixhead> on branch <name> (worktree <path>).
Prior findings, check each off as FIXED / NOT FIXED / NEW ISSUE:
  1. <SEV file:line text>
  2. ...
Read only the changed hunks and the callers/tests they touch. Don't re-read unchanged files or the plan, and don't redo
the fresh review. Mutations only for guards the fix touched (Bash, throwaway worktree, §3 Mutation check).
Verdict ≤12 lines: PASS / PASS-WITH-NITS / FIX-REQUIRED, then each prior finding's state, then new findings, then NOT reviewed.
```
A re-review that finds the fix needs a wider look says so in its verdict. It does not widen itself: the orchestrator
decides whether a fresh review follows.

### Worker handoff template
Builders hand off rarely: at about 50% context, when blocked, or before stopping with work in flight. Write the
current state, not the history; check every hash and path as you write it. File: `docs/handoff-<topic>.md`
(committed, no names, no secrets; never `HANDOFF.md`).

```
# Handoff: <area> (<date time>, worker <thread>)
State: <BUILDING | IN REVIEW | FIX-REQUIRED | ACCEPTED | MERGED>. HEAD <hash> on branch <name> (base <hash>).
Worktree: ..\orch-<name>. Scratch: <dir> (delete when done). Tests green after last edit: yes/no.
1. What this area is: the two or three files a newcomer opens first.
2. What is live: released version vs. committed-not-released, and what makes each live.
3. How to run it safely: test command, scratch-instance command, release and rollback steps.
4. In progress: item | level (L1–L4) | very next step.
5. Requests in flight: waiting on / others waiting on us / needs the user.
6. Evidence block (§4) at HEAD.
7. Not verified: claim, and how to verify it.
8. Gotchas found: symptom -> cause -> rule.
9. Shared state left behind: scratch dirs, processes, ports, worktrees (ideally none).
Dated log lines follow, newest last:
## <date>: SUBMITTED <hash> for review.
## <date>: orchestrator: NO further commits until reviewed (§3).
## <date>: ACCEPTED <hash> / MERGED <hash>; worktree removed; scratch deleted (<size>).
```

The successor reads it in full plus this playbook before doing anything. Last message to the orchestrator:
"handoff ready, HEAD <hash>".

### Reviewer handoff template
A reviewer writes this at rotation, in the HANDOFF section of `docs/review-log-<area>.md`, and is replaced.

```
# Reviewer <area>-<n> (<date>)
Took over from <area>-<n-1> (read its RULES and lessons).
## RULES (same as <n-1>, update if changed)
- Fresh read-only Opus; commit only this log; never merge or release; report to the orchestrator only.
- Duplicated logic or newly dead code is AT LEAST MED.
- No commits on a reviewed branch; re-check the branch HEAD hash right before recording a verdict.
- Mutation check: actually run each mutation; report which ones.
- Work only in a throwaway worktree or `git archive` export under scratch <dir>\rev<n>-<id>\; delete after; report size.
- Heavy steps one at a time, low priority; no screen access (UI tests are #[ignore] or hidden-desktop only).
- Verdict format: VERDICT line, HIGH|MED|LOW file:line — problem — fix, and a "NOT reviewed" line.
- Evidence block (tests, clippy, docs, human-check) must be present and match the hash.
## Do-not-review list
- <slice/hash> (reviewed here; a later review of its fix must be a different thread if it's a red team)
## Reviews
### <slice> <hash> (delta since <hash>): <VERDICT>, <n> HIGH, <n> MED, <n> LOW
## Pending queue (in order) / open findings / tips
```

## 8. Recording the user's words

The first project keeps this even for a small app and it stopped later threads re-asking or re-interpreting. Rule: when the user
states a requirement, preference or decision, write it down in the same session, **dated, in their words**, in the
matching plan doc (or the expectations file once it exists, see Proposed next). Your own ideas are labelled
"proposed". Relayed notes are marked "as relayed". Never drop or weaken an entry without the user's word. Pass this
rule on in every brief.

When the user corrects a mistake that keeps recurring, propose a regression test or lint rule that catches it.

## 9. Release

The release owner releases only reviewed hashes, from `main`, via `tools/guard/release.py` (it refuses two releases at
once, commits not on `main`, and unreviewed commits, and runs the release script in a throwaway worktree of that exact
commit). Tag each release `v<x>`. Every release uploads three assets from `dist\`: the installer, `SHA256SUMS.txt`
and `orchestrator.exe.sha256` (the hash of the app exe inside the installer, for apps that pin the installed binary):
`gh release create v<x> dist\Orchestrator-Setup-<x>.exe dist\SHA256SUMS.txt dist\orchestrator.exe.sha256 ...`.
Keep the previous installer; never delete old release assets. Installing on the
user's PC is a separate, user-approved step. The first project's swap pattern (lock, version re-read, never-overwritten
`.previous-<sha>` copies, one rollback command) is the model if we ever ship an in-place exe swap.

## 10. Definition of done and the words for "verified" (adapted from another project's playbook §3, §5)

Write the definition of done **before coding**, and state per item which level it reached. Do not round up.

| Level | Meaning | Shown by |
|---|---|---|
| L0 built | Code written | the diff |
| L1 unit-tested | Tests with fakes pass, incl. a regression test seen failing on the old code | test names, counts |
| L2 real platform | Ran where it will run: real Win32 API read-only, real build, real file system | command and output |
| L3 live, muted | The full path ran in your scratch instance without touching the user (fake CLI, hidden desktop, no sound) | log lines, timings |
| L4 confirmed | The user used it and it worked | the user's word, dated |

A cross-component feature isn't L3 until the **consuming side calls it** (the second project reported "RAM lending done" while
nothing used it). Fakes-only tests have missed something the first live run found, every time: **finish code work
with a live run in your scratch instance, or say plainly that you didn't.**

Words, used exactly: **verified live** (full real path ran, a state check confirmed it) · **verified in code, not
live** (tests pass; nobody used it) · **partly verified** (say which part) · **unverified / estimate** (say what
would verify it). "Verified" never means "my own tests for my own idea of the behaviour pass", never "the command
ran", never "pixels changed". Numbers say measured or estimated, their unit and n; a result against what the user
hoped for is reported as plainly as one for it.

## 11. Engineering and testing standards (adapted from another project's playbook §4, §5, §9)

### Starting a task
1. Read the brief twice; write down deliverables, explicit don'ts and any stop time. If it refers to something you
   can't see ("the queued list"), ask at once.
2. Read the **state**, not just the rules: your area's handoff in full, the plan section and its decision table.
   Decision tables override body text of the same doc; later decisions override earlier ones.
3. `git status --short`, `git log --oneline -8`; note HEAD. Uncommitted files that aren't yours stay untouched.
4. Separate **committed** from **live**: the installed app runs the installed exe, not `target\`; a running process
   runs the code it loaded at its last start.
5. Name the shared resources you need (build slot, port, the test instance) and tell the orchestrator.
6. For a bug, get the real evidence first (log, the exact exchange). Write the definition of done into your plan.
7. Estimates include the live check and any waiting. Dependencies on another thread or the user are listed up front.
   When time or usage runs short, cut scope, never verification, and say what was cut. Near a stop time: stop starting
   things 15 minutes before it, leave the tree committed and nothing half-run. After a usage-limit pause, re-check the
   clock, HEAD and anything you left running.

### Unit tests
- Fakes for every external edge (Win32, UIA, the CLI, the network, the clock). Suites touch nothing on the desktop.
- But run the **real composition**: pass a real config through the real gate, the real router and the real guard, not
  a hand-built result (the second project: a production crash hid because tests passed a gate result instead of running the gate).
- A fake that waits or behaves unlike production is a bug in the test rig.
- **Weaker-author caution:** tests written by a weaker or rushed author can assert the bug. Read what a test claims
  before trusting it, especially one that encodes a quirk as "expected".
- Timing tests poll with a deadline; no fixed sleeps or tight bounds on a loaded machine. If a test fails once,
  rerun it alone: a flake under load and a real race look the same.
- Tests take every path from a temp dir; they never write real state (the user's data, the installed app's dir).
- Vary test text; use property or table tests where input is adversarial (separators, encodings, case, control
  characters, values split across fields) rather than a few examples. Validators use full-match, not "starts with".
- UI tasks: before calling one done, check the rendered DOM in a headless browser, not just the source.

### Regression tests
- Reproduce first and show the new test **fails on the old code** (run against the previous commit or rebuild the old
  module in a temp dir). Replay the exact incident where you can.
- Search for **siblings** of the bug before closing it (the same flaw existed in three loaders once).
- Run the full suite after your **last** edit, not before it.
- **No cheating to green:** never weaken an assertion, skip or `#[ignore]` a failing test (rule 5's UI/input
  tests excepted), add `#[allow]` to silence a lint, hardcode an expected value or loosen a gate; fix the root cause.
  For a bug, write the failing repro test first.
- **Surgical change:** smallest clean change, only the files the task needs, no drive-by refactors. If the brief has a
  flaw or there's a simpler path, flag it to the orchestrator in 2 lines before coding.

### Changing a guard, policy or approval rule safely
1. Count real cases first (logs, audit): which rule, how often, how many false alarms.
2. Replace a blanket rule with a **content check**; never just delete it.
3. For every relaxed case write the **twin that must still be refused or asked**; for every tightened case keep a
   normal request that still passes.
4. When a red-team test fails after your change, **review it; never flip its assertion** (one-at-a-time flipping hid an
   entirely inert check).
5. Replay logged history through the new rule and report the projected effect.
6. Get a fresh red-team pass given the code, not your conclusions (§13).
Never widen a block or approval class to make a feature work; narrow it. Fail closed when unsure.

### Boundaries, compatibility and shared state
- Peers validate strictly: new wire or IPC fields are optional, omitted when unset, and sent only to a peer that
  advertises them. An unsupported request fails with a clear code, never degrades to something unsafe.
- Versions fail closed; plan the upgrade order; add no silent fallback.
- Per-session state resets on reconnect; ids don't restart at 1 (stale "cancelled" ids dropped real replies silently).
- Error codes are a registry: reuse the existing meaning; "unverified" is never reported as done.
- Spec first, then a mock, then a conformance check; verify cross-thread interface docs against the code before
  building on them. Build your half against the documented interface with fakes; never edit the other half.
- Anything that decides silently logs a one-line "why not". Every path that drops, refuses, times out or gives up
  tells the user or leaves a local record. Child-process stderr goes to a log, never to nowhere.
- A changed default does nothing if the user's saved config pins the old value; check and change both.

### Performance, async, diagnosis
- Nothing blocks a UI or async loop thread: blocking IO goes to a worker; every await on the network, a process or
  another service has a timeout and a fallback or an honest error; never call your own process over HTTP from its
  own loop. After a loop-touching change, read the stall/lag watchdog output.
- **Measure the stated diagnosis before fixing it** (the second project found the first explanation wrong at least five times; a
  ten-minute probe beats a refactor in the wrong place). Profile before optimising and log the split, not only the
  total. Read the source or `--help` instead of guessing; check fast-moving dependencies' current release yourself.
- Throwaway diagnostic scripts go in scratch (§6) via the Write tool. Read-only probes of real signals are cheap.
- Bisect commits or flags when "it worked yesterday". When a test fails in the suite but not alone, look for shared
  state before calling it a flake.
- Shadow before switching: log what a new behaviour *would* have done on real traffic, then decide.
- Dry-run anything that installs or reconfigures (`--dry-run`, a spare port, a backup of every config you edit, an
  auto-revert timer before risky changes).
- Fakes, mocks and conformance suites for each external API and each cross-thread interface let two halves be built in
  parallel and make "verified" checkable. Validate that a bench's own predicate is right before blaming the code.

### Honesty in what the app tells the user
Prompt rules don't bind a model; code does. Claims need evidence in the same turn (a result, a fetched page);
"done" needs a tool result; an empty or stripped reply is never sent blank; deterministic code does what models get
wrong (dates, arithmetic, system facts). A new capability extends these checks.

## 12. Checklists (adapted from another project's playbook §11)

### 12.1 Before every commit
- [ ] `git status --short` and `git log -1` just now. Only my named files are staged (`git diff --cached --stat`).
- [ ] Full suite for every crate I touched, run after my **last** edit; counts noted (§4 evidence block).
- [ ] A regression test per bug fixed, and I saw it fail on the old code.
- [ ] Safety change: twin tests still refuse/ask; mutation check run; red-team pass done or explicitly pending.
- [ ] `cargo fmt`, `clippy -D warnings` clean. No `unwrap` on a path that can fail at run time without a reason.
- [ ] No names, secrets, scratch, model or build output, `HANDOFF.md`. Privacy scan on the staged diff is clean.
- [ ] Message written to a file (Write tool) in the §15 format with the Co-Authored-By trailer.
- [ ] Docs, CODEMAP row, API doc or handoff updated **in the same commit** if behaviour, commands or state changed.
- [ ] After committing: `git show --name-only HEAD`, so no new file is missing and nothing extra swept in.

### 12.2 Before a report
- [ ] Each item has its level (L0–L4) and evidence; "NOT tested" is written with what would test it.
- [ ] Committed is separated from live; each "not live" says what makes it live (merge, release, install, restart).
- [ ] Every number says measured or estimated, with n. Decisions for the user are questions with a recommendation.
- [ ] Shared resources released; settings and modes I changed restored; my processes stopped; scratch deleted.
- [ ] Cross-thread notes are in one forwardable block. Rules I broke and false alarms I raised are stated.
- [ ] No secrets, personal data or pasted private text. New gotchas added to §16.

### 12.3 Before asking for a review
- [ ] Branch rebased/merged on the latest `main`; checks rerun there; hashes in the request are current.
- [ ] Brief given to the reviewer has hashes, spec sections, threat model, earlier findings; **not** my conclusion.
- [ ] I will commit nothing to this branch until the verdict.

### 12.4 Before a release
- [ ] Every commit since the last tag is in a review log as PASS or PASS-WITH-NITS; release is from `main`.
- [ ] Clean export builds and `cargo test` passes there; previous installer kept; changelog updated.
- [ ] If an update changes the data format or IPC contract: old data and an old peer were tried, and rollback is one
      command.
- [ ] Installing on the user's PC is **not** part of this; it needs the user's go.

### 12.5 Adding a command, endpoint or tool (API/IPC surface)
- [ ] Unique name; typed, strictly validated arguments (unknown fields rejected); declared effects.
- [ ] Auth/guard branch exists, with tests for the allowed and the refused caller (wry IPC vs HTTP, token vs none).
- [ ] Idempotent or deduplicated; timeout on every await; nothing blocks the UI loop.
- [ ] Errors say why and what to try next. Audit/log line written, with no secrets.
- [ ] A dry-run or muted way to exercise it live exists. API doc and CODEMAP updated.

### 12.6 Adding a protocol/IPC message, field or method
- [ ] Optional, default-absent, omitted when unset; feature advertised and checked by the sender.
- [ ] Old-peer tests: an old client and an old server each still accept what they are sent.
- [ ] Error codes reuse the registry; per-session state resets on reconnect.
- [ ] The guard classifier knows the new action; spec/mock/conformance updated.

### 12.7 Changing a guard or approval rule
- [ ] Real counts pulled. The change is a content check, not a deleted rule.
- [ ] Each relaxed case has a twin that still refuses. Failing red-team tests reviewed, not flipped.
- [ ] History replayed; fresh red-team pass; findings confirmed through the real guard (§13).

### 12.8 Adopting a dependency, model or build
- [ ] Licence read from the LICENSE file (say which); allowed; notice added if anything is copied in.
- [ ] Current release checked today, not from memory; pinned by hash or exact version.
- [ ] Fit measured on the real machine (size, memory, startup); quality vs. the incumbent with n stated.
- [ ] Runs offline/loopback where the app promises that; opt-in; the default changes only on the user's decision.

## 13. Red-team procedure (adapted from another project's playbook §5.4, §4.1B)

1. **Scope:** any change to auth, pairing, signing, approvals, the IPC/HTTP split, the token guard or a sandbox gets
   adversarial tests: a hostile page, a forwarded message, a script holding the shared token, a model that tries the
   bypass. Threat model in the brief (see §3 stage 3).
2. **Fresh context:** a new Opus-high thread given the code and the threat, **not** the author's reasoning. The
   author's own tests missed three live holes that a fresh reviewer found. Never the reviewer of the same slice.
3. **Prove the exploit first.** Demonstrate it against the old code, then close it, then show the exploit fails.
   Confirm each finding end to end through the real guard/router (any model or approver stubbed to "allow").
4. **Mutation probes** (§3): remove each guard one at a time and run the tests. Report "n of m killed" and name the
   survivors.
5. **Enumerate transformation classes** rather than examples: separators, encodings, case, control characters
   (`\r`, NUL, `\n`), values split across fields, alternate spellings of the same key or command.
6. **Order that worked:** a stronger-model review of the diff first, then a separate red team.
7. **Report:** GO / NO-GO per question, counts by severity, each finding as HIGH|MED|LOW `file:line` with a concrete
   fix, probes saved in `docs/qa/`. If the pass was interrupted or partial, say so; never report it as a full pass.
8. Rounds: after a NO-GO the fix gets a diff-only re-review, then a fresh red-team round. Three FIX-REQUIRED rounds
   means simplify or default-OFF (§3).
9. **Check every sink** before a new data path ships (logs, history files, audit, caches, outgoing requests): a hash
   chained or append-only log can't have a leaked value edited out afterwards.

## 14. Working with other threads (adapted from another project's playbook §6)

- **Ownership:** a file outside your area is not yours, even for a one-line fix you are sure about. Write an
  **integration note** (what to change, why, a diff if you have one, how to verify) in your own doc or the report and
  send it through the orchestrator. Don't "tidy" someone else's uncommitted work, and re-check `git log` before raising
  it as a problem: the owner may have just committed. A finished thread's area is yours only when the orchestrator
  says so. (Our layout enforces this with worktrees; the second project's `owners.json` stays dropped.)
- **Shared tree rules (stricter of the first project/the second project):** never `git add -A` / `.`, `commit -a`, stash, `reset --hard|--soft`,
  `checkout --` on files that aren't yours, `commit --amend`, rebase or force-push in the shared tree. If a shared file
  holds another thread's hunks as well as yours, don't commit it; ask. Fix history mistakes with a new commit.
  `.gitignore` and `.gitattributes` belong to nobody: ask before changing them.
- **Shared resources** (the test instance port, the build slot, the user's GPU or screen): say when you take and release
  one, give anything that holds one a **hard time limit** and a subprocess timeout (a hung grounder once held a queue
  for 18 minutes), restore every setting you changed, and note both the original and the restored state in the log.
  Leave the machine as you found it: servers stopped, keep-awake released, temp configs removed, no windows open.
  Back off if the user returns mid-test.
- **Talking to the orchestrator:** message (one or two sentences) when you take or release a shared resource; find
  something that changes another thread's work; are blocked or about to wait more than a few minutes; reach an
  outward or irreversible step (ask first); hit a milestone or will miss an estimate; or the brief conflicts with a
  design decision, a rule or another instruction (state both and which you followed). `for_user=true` only when the
  user must do something now, with exact numbered steps.
- **Delivery problems:** a request that refers to something you don't have: ask, don't guess. A request you already
  finished (duplicates and stale queued items happen): verify point by point, reply "already done" with the hash,
  redo nothing. A message with no text is a non-event. **Your final report may be all the orchestrator reads**: never
  end on an acknowledgement or a progress line when a result is expected.
- **Reading the user's words:** odd behaviour in their logs is a possibly unmet request, not noise. "Just note it" /
  "keep it in the plan" = record, don't build. "Status" wants three lines: done, running, next. Permissions granted
  for their PC are per occasion. They decide fast and take the recommended option: give a recommendation, not a
  survey.
- **Handoff sequence:** reach green tests, commit (WIP on a branch only if red), write the handoff, release every
  resource, say "handoff ready" with HEAD. A handoff states current state, not history; **check hardware, path and
  hash facts against the code as you write them** (the second project's handoff named the wrong GPU). The successor reads it in full,
  then verifies its "live" claim and its "tests green" claim before building on either.

## 15. Reporting and commit messages (adapted from another project's playbook §6.2, §7)

### Final report (orchestrator reads this and relays it)
The second project's reports blurred "built" and "verified" four times; make the difference impossible to miss.
1. **Outcome**, one or two sentences: what is now true.
2. **What changed:** commits (hash, subject), files, commands that altered a machine.
3. **Verification:** per item, the level (§10) and evidence (the §4 block), then explicitly **NOT tested** and what
   would test it.
4. **Live state:** committed vs loaded; what makes each live (merge, release, install, restart, reload).
5. **Open items and decisions:** each decision as a question with your recommendation and the cost of each option.
6. **For other threads:** integration notes in one block.
7. **Resources:** locks/ports released, modes restored, scratch deleted (size).

Rules: lead with the result, no narration of what you tried; numbers carry unit, n and measured/estimated; when
asked for 3 lines, send 3 lines; if the brief's or the orchestrator's diagnosis was wrong, say so with the measurement;
correct your own earlier false alarms; no secrets, personal data or pasted private text (paraphrase briefly).

### Commit messages
- Written to a file with the Write tool (no heredoc mangling), passed with `git commit -F <file>`.
- Subject: `<area>: <what changed>`, with the reason or incident in brackets when it's a fix, e.g.
  `api: pairing approve refuses HTTP callers [review-071 HIGH]`. One logical item per commit. Commit WIP before a
  handoff or hard stop.
- Body: why, what was verified (the evidence block's `tests:` line), what was not.
- Ends with the `Co-Authored-By:` trailer from the brief. Never contains names, secrets or scratch paths.

## 16. Gotchas registry (generic ones, adapted from another project's playbook §10)

Search here for the symptom before debugging. Add a row in your own commit when you find a new trap (additive for every
thread). Format: symptom → cause → rule.

| Symptom | Cause | Rule |
|---|---|---|
| A commit has another thread's files, the next is nearly empty | Two threads committed from one shared index at once, then reset | Worktree per builder; named paths; never reset shared history |
| `\b` became a backspace, `\n` a newline, a path lost `\t`; Edit can't find the string | Heredoc or `python -c` mangled escapes (15+ times, 9 threads) | Write/Edit tools for anything with a backslash or quote |
| A draft was deleted | `rm` chained after a step that failed | Never chain a delete after a step that may fail |
| "Blocked: sleep 60 …" | The harness blocks foreground sleeps | Background the job or a monitor loop |
| A request refers to a list you never got; later it arrives twice | A message queued behind a long turn | Ask at once; on duplicates verify and say "already done" |
| A hung job holds a shared resource for 18 minutes | No timeout on a subprocess | Timeouts everywhere; a guard that restores state |
| Another thread's download or process dies | Kill by image name (`Stop-Process curl`) | Kill by PID only |
| Nobody knows who changed a mode or setting | No record | A note and a log line when you take and restore |
| A "built" feature does nothing | The consuming side never called it | Done means the consumer uses it |
| The user is told a feature is running before any log shows it | "Built" relayed as "live" | Report levels (§10) |
| Users see constant disconnects/restarts | Dozens of dev restarts in a day | One restart per batch of fixes |
| Stored identifiers no longer match the code | Blind find-and-replace of a name | Re-read every replacement; migrate data deliberately |
| A feature is built against a superseded decision | Decisions scattered; body text read instead of the decision table | Decision tables win; flag brief-vs-doc conflicts |
| `UnicodeEncodeError` printing; "garbled" text | cp1252 console | `PYTHONIOENCODING=utf-8`; the console may be the problem, not the data |
| curl prints nothing / fetch fails in Git Bash | Git Bash curl; no network in the sandbox | PowerShell or `curl.exe` |
| "Done" printed after a failed download or step | Exit codes not checked | Check them |
| "Verification PASSED" covered 369 of 942 files | A checksum list was itself partial | Verify independently |
| A wait loop exits early | "ERROR" matched a header line | Match the real error line |
| A stale build was installed | `dist/` older than HEAD | Rebuild before installing |
| A test commit shows the user's edits as ours | `git add` in a real data dir during a smoke test | Smoke tests use their own data and clean up |
| A password and a token appeared in chat | Pasted for convenience | Point to the secrets file; never echo |
| Results file loses rows | Two runs wrote it at once | Merge on save |
| A red-team round is thinner than reported | The reviewer was interrupted | Disclose partial passes |
| Work stops for hours | Usage limit | On resume: clock, deadline, HEAD, health of what was left running |
| A handoff states a wrong fact | Written from memory | Check facts against the code while writing |
| An integration note names functions that don't exist | Written before the code settled | Verify interface docs against the code |
| Research recommended a tool that doesn't fit | Picked from a description | Re-check picks before building |
| Timings 3-5 times too slow | Another thread's load | Run timing benches alone; label "under load" |
| A new file is missing from a commit | A path-spec `git add` skipped an untracked file (cause not established) | Add an explicit file list; read `git show --name-only HEAD` after |
| A directory commit sweeps in caches/build output | Not in `.gitignore` | Name files |
| A name check accepts `"x\n"` | `$` matches before a trailing newline | Full-match every validator |
| A snapshot test passes on one OS and fails on another | CRLF vs LF | Normalise line endings in the test; `.sh` files are `eol=lf` |
| Installed file's hash differs from the committed blob | `git archive` or a copy applied `core.autocrlf` | Compare hashes after install; archive with `-c core.autocrlf=false` |
| Install script: "Cannot bind argument to parameter 'Path'" | `$PSScriptRoot` empty in `param()` defaults on PowerShell 5.1 | Resolve in the body; dry-run install scripts |
| A parser rejects a file PowerShell wrote | PowerShell adds a BOM | Write without a BOM; tolerate one on read; test it |
| `-- -m` or similar parsed as the shell's own parameters | PowerShell argument parsing | Use the stop-parsing token or a script file |
| A background watcher you queued never ran | It died with your session | The next session checks whether the queued thing happened |
| A new default has no effect for the user | Their saved config pins the old value | Check and change both |
| A test or feature passes with fakes, fails live | Fake behaved unlike production, or tests passed a result instead of running the gate | Real composition in tests; finish with a live run |
| A change shipped and nothing got faster / the fallback ran silently | The fast path failed and fell back without a log | Read the log after a perf change; a fallback logs loudly |
| A model/lib contacts the network on load | Library default | Force offline mode; verify each loads offline |
| A helper child never answers its first ping | Pipe/event-loop mismatch on Windows; stderr discarded | Reader thread; child stderr to a log file |
| Two processes appear after a restart | A venv/launcher exe and its child interpreter, or the app respawned during restart | Count and profile the child; wait for the mutex |
| A log grows a line every 30 s | The text changes every tick ("N s ago") | Compare reason kinds, not text |
| Status stream floods | No change detection | Send on real change plus a heartbeat |
| A bench reports false failures | Its predicate watched an event the action never raises | Read the real state in the predicate; check the bench before blaming the code |
| A bench kills its own world | A task closed the fixture it lives in | Reset and isolate fixtures per task |
| A mock lane passes, the real one fails | The mock didn't match what the real lane keys on | Make mocks match; run the lane against the mock alone first |
| Same bug in several places | Copy-pasted code | Search for siblings; fix the shared helper |
| A mutation script's pattern "matches 0 times" in an export | `git archive` wrote CRLF (from `text=auto`) although the blobs are LF, even with `-c core.autocrlf=false` | Normalise `\n` to the file's line ending in the script; count `\r` bytes with `git cat-file blob`, not `grep -c` |
| Guard S5 blocks `cargo test native_allow` (or the full `cargo test`) | It wants the UI opt-in in the command, even without `--ignored` | Prefix `ORCH_UI_TESTS=hidden`; no window opens unless `--ignored` / `--include-ignored` is also given |
| A secret reaches a live feed though every event is redacted | Redaction runs per chunk; a value split across streamed chunks matches in none | Streamed text goes through one stateful scrubber per feed (`events::TurnScrub`); a gap in `n` or a lag stops the turn (fail closed) |
| A scripted replace "matches 0 times" in a worktree file though the text looks identical | The working copy is CRLF (`core.autocrlf=true`); Git Bash `grep -c $'\r'` reported 0 for it | Use the Edit tool, or read with Python `newline=''` and match `\r\n`; check with `repr()`, not grep |
| A free-text cut leaks part of a secret though the text is redacted afterwards | The cut split the value, so the redaction no longer matched | Cut only through `vault::redact_clip`; the `cut_scan_tests` source scan fails on any other cut not on its allowlist |
| A v1 read for workspace B shows workspace A's data | The window's state push (`state_json_in`'s `needs`) is built for the workspace the window shows | Read per-workspace data with an explicit workspace (`needs_json(ws)`); test with a client granted only the other workspace |
| A mutation run sits for 15 minutes on one test | The mutation disabled a loop's only progress step, so the test hangs | Mutate the bound, not the step; the mutation script reports TIMED OUT, never "killed" |
| A reviewer can't apply a mutation (no Edit/Write in the `reviewer` role) | The role is read-only by design; Bash is its only way to change a file | `git apply` with a quoted `<<'EOF'` heredoc in a detached throwaway worktree only (§3 Mutation check); never in the builder's tree |
| A test count includes a test that isn't in your tree | An export and the worktree shared one `CARGO_TARGET_DIR`; cargo ran the binary built from the export | Give each source tree its own target dir, or `cargo clean -p orchestrator` before the run you report |

## 17. Usage-conscious rules (adapted from another project's playbook §8)

- **Read what you need:** the handoff in full; docs by section; code by grep, then the function. Don't re-read a file
  you just edited. One targeted grep beats opening five files.
- Don't re-derive what a doc or another thread measured; cite it.
- **Smallest test that answers the question** while iterating (one file, one test); the full suite once after the last
  edit.
- **Batch:** one release or restart for several fixes, one message for several findings.
- **Background long things** (benchmarks, downloads) and work on the next item; foreground `sleep` is blocked.
- **Cheap diagnosis first:** a read-only look at logs often finds the cause before any code changes.
- **Stop when the definition of done is met.** No unrequested refactors, reviewers or research. If out of assigned
  work in an unattended run: research, review and hardening of existing features, not new features.
- **Escalate instead of spinning:** after two failed attempts at the same approach, change approach or ask. A stuck,
  silent thread wastes more than one that asks.
- Hand off before your context makes you slow or forgetful (builders about 50%, reviewers about 40% or 5 reviews).
- Check conflicts: where the two projects differ, the stricter rule is kept in this book; the main ones are marked
  "(stricter of the first project/the second project)", e.g. no `checkout --` on others' files, scratch outside the repo (the second project allowed
  untracked `.tmp*` folders inside it), reviewer rotation (the first project's 40%/5 over the second project's looser "when large").

## 18. Incident write-ups

When something goes wrong (a leak, a wrongly shipped change, a wiped commit, a wrong "verified"), the thread that found
it writes `docs/incidents/<date>-<slug>.md` within the same session. Facts first; no blame; no names or secrets.

```
# <date> <short title>
Severity: <HIGH|MED|LOW>. Status: <open | mitigated | closed>. Found by <thread/review>, at <hash>.
What happened: <2-4 sentences, in order, with times and hashes>.
Impact: <who or what was affected; was anything leaked or lost; what was NOT affected>.
Root cause: <the mechanism; if the first guess was wrong, say what it was and how it was disproved>.
Fix: <hash>; regression test: <name>, seen failing on <old hash>.
Siblings checked: <where else the same flaw could live, and the result>.
Rule added or changed: <playbook § / guard rule / gotcha row>.
Disclosure: <rules broken, by whom, as disclosed>.
```

Known incidents carried over: two threads committing from one shared index at once (both then reset); a restart
under a running task that replayed it and sent two answers; a blind find-and-replace that broke stored identifiers; a
verified-looking report built only on pixels changing; a stale-id bug that dropped real replies with no log line; a
race between two review resubmits that wiped accepts (the first project). Each produced a rule above.

## 19. What we kept and what we dropped from the first project

**Kept:** one worktree per attempt, `main` fast-forward only; evidence bound to a commit (now a fixed four-line
block); no self-review; checks run from the base commit's config (`cargo fmt`, `clippy -D warnings`, `test`);
pre-commit and reference-transaction hooks; a PreToolUse guard with self-serve and need-the-user override tiers and a
log; reviewer handoff notes with a RULES block; scratch per run, deleted; own worktree removed after merge; "no commits
while in review"; a disk cap on worktrees; dated quotes of the user's words.

**Dropped (add on first real need):** the SQLite registry and tokens/leases; the records-task chain; a separate
candidate reviewer thread; shared-scope `--paths` claims (add when three or more builders hit one crate);
park/recover/doctor/cleanup commands; Pi and device guards; the agent mailbox; the coordinator approving every guard
change (only live-guard edits go through the orchestrator); the second project's `owners.json` and private-index committing;
`autoMode` prose and duplicated deny rules.

## Proposed next (not created yet; the orchestrator decides)

1. **`CODEMAP.md`**, short and hand-written at the repo root (the first project also generates a section; we start manual). A
   table "Start with the change you need": change/question -> files and symbols (`src/api/pair.rs::approve`, IPC
   commands, the HTTP router, the guard, the scheduler, `ui/`, release scripts). Rule: adding, moving or removing a
   component, entry point or interface updates its row **in the same commit**; reviewers flag stale rows (MED if it
   would mislead). Agents read the relevant row before broad searches. Maybe 40 lines.
2. **`docs/expectations.md`**, the user's dated words, grouped by topic (UI, API/security, release, process). Entry
   shape: `**Short title (2026-11-29)**: "exact words" (channel, message id)`. Any thread appends in the same session;
   nobody removes or weakens an entry without the user's word. Seed it from decisions already scattered in
   `docs/api-design.md` and the handoffs.
3. **A guard test table.** Once the command hook is live, run the first project's `replay.py` idea: replay recent transcripts
   through the guard, and turn each false positive into a permanent pass-case row in `test_orch_guard.py`.
4. **An install check:** a test or `install-hooks.ps1 -Check` that fails when the hooks aren't installed in the
   current clone (the first project's advice: hooks aren't versioned, so verify them).
