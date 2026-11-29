# Dev playbook

How work is planned, built, reviewed, handed off and released here. It copies **Dock** (`D:\dev\Dock`: one worktree
per task, fast-forward-only integration, independent review, guard hooks) cut down to a small Rust desktop-app repo,
and keeps what is good from **Atlas** (`D:\dev\Atlas`: owned areas, red teams with mutation probes).

Sources: Dock's own survey of its process (2026-11-29, KEEP/SIMPLIFY section), Atlas's rulebook, and the earlier
version of this page. Dock's task registry (`coord.py`) is **not** copied: our orchestrator app already provides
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
| **Builder** | **Opus medium** | Dock's rule: any job that writes code uses Opus. **Opus high** for auth, pairing, signing, crypto or IPC-gate code, and after two failed tries at the same approach. Sonnet medium only for doc-only and mechanical edits. |
| **Reviewer** | Opus medium; **Opus high** for auth, pairing, signing, crypto, IPC gate | Fresh thread, read-only. One reviewer on the final tree is enough (Dock's two-stage review is dropped until three or more builders run at once). |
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
  (`cd ..\orch-<name> && git commit ...`; in sh, `cd X || exit 1`, never `cd X;`). Dock's worst "tested main instead of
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
| Commit guard + privacy scan | `tools/hooks/pre-commit` | `src/` or `ui/` committed in the **main checkout** (docs and review logs may go to main); `HANDOFF.md`, `.env`; over 30 files; privacy hits | `ORCH_ALLOW_MAIN_SRC_COMMIT=1`, `ORCH_ALLOW_BIG_COMMIT=1` for one commit |
| Ref guard | `tools/hooks/reference-transaction` | `main` moving anything but forward; deleting `main` or any branch checked out in a worktree | `ORCH_ALLOW_REF_REWRITE=1`, logged to `.git/orch-ref-guard.log`; needs the user's go |
| Push scan | `tools/hooks/pre-push` | privacy hits in unpushed commits | none: fix the commit |
| Command hook | `tools/guard/orch_guard.py` (Claude Code PreToolUse, `.claude/settings.json`) | git/rm/kill accidents (G1–G6), touching the installed app or its data (A1–A3), other workspaces (W1), input injection (I1–I2), editing the guard itself (H6) | `ORCH_GUARD_ALLOW=<rule>` in the command (self-serve, logged); H rules need the user's quoted go via `orch_guard.py allow <rule> --minutes 30 --why "..."`. Log: `.git/orch-guard.log` |
| Release tool | `tools/guard/release.py` | two releases at once; releasing a commit not on `main`; unreviewed commits | none |

Details and the settings snippet are in `tools/guard/README.md`. These are being installed by a separate thread;
until they are, the written rules in §5 are the only protection, so follow them anyway.

Known gaps (the hooks don't see these): git skips `pre-commit` for cherry-pick, revert and rebase, so those are banned
in the shared tree by rule; the command hook runs only when Claude Code runs it. A block message names the rule and
the exact override. **Don't override on reflex:** read why it fired, and say so in your report when you override.

Dock's lessons for guards: keep the hook fast (CPU starvation makes hooks time out and block everyone, so heavy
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
| 5 | **Re-review** | Same or fresh reviewer | After FIX-REQUIRED: **diff-only** review of the fix commits, each earlier finding checked off. |

**No commits while in review.** From the moment a review request goes out until the verdict, the builder commits
nothing to that branch (Dock: two resubmits crossed with accepts and wiped them). New work goes on a new branch or
waits. A changed commit after acceptance needs a new verdict. Fixing after FIX-REQUIRED is the one exception, and the
re-review is diff-only.

**Three-round rule** (Atlas): still FIX-REQUIRED after three rounds? Stop patching. Simplify with a fail-closed rule
or put it behind a default-OFF flag, then review that.

### Mutation check
For every security or isolation test: remove or weaken the guard it protects (one change at a time, in a throwaway
worktree or export). The test must now fail; a surviving mutation is a finding. **Builder and reviewer both actually
run it** and report which mutations they tried, e.g. "18 of 18 killed; R2 (cancel not owner-only) survives -> NIT".
"I reasoned it would fail" doesn't count.

### Verdict words
First line `VERDICT: PASS | PASS-WITH-NITS | FIX-REQUIRED`, then one finding per line:

```
HIGH|MED|LOW  src/file.rs:123 — problem — concrete fix
```

- **PASS**: ship it. **PASS-WITH-NITS**: ship it; nits go in the next commit or the open-items list.
- **FIX-REQUIRED**: at least one HIGH or MED. (Dock's P1/P2 reject, P3 is non-blocking.)
- Red-team reports answer each question **GO / NO-GO** with counts ("0 HIGH, 2 MED, 5 LOW").
- Every review says what was **not** reviewed: files skimmed, tests not run, checked by eye only.

### Review log
One log per area, `docs/review-log-<area>.md` (`-api`, `-app`, `-release`, ...), committed, no names or secrets. The
reviewer commits **only** this file. Parts: **Log** (one line per verdict, e.g.
`- 2026-11-29 | api-071 | 10791df+23c1c4b | FIX-REQUIRED | HIGH pairing approvable over HTTP`), **Recurring bug
patterns** (the next reviewer looks there first), and **HANDOFF** (rewritten at rotation).

### Reviewer rotation and independence
- Rotate at **about 40% context or 5 reviews**. The user's rule (via Dock): hand reviewers off often, builders rarely.
- **Fresh** = a new thread (not a fork), briefed with hashes, spec sections, threat model and earlier findings, but
  **not** the builder's own conclusion.
- No self-review. A red team is never the reviewer of the same slice. Reviewers report only to the orchestrator and
  never merge or release.
- Reviewers are read-only: build and test only in a throwaway worktree or `git archive` export under their own
  scratch dir (§6), never inside a builder's worktree, and commit nothing but their log.

## 4. The evidence block (fixed)

Dock grew about 60 free-form evidence keys and regretted it. We have exactly four. Every builder report, review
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
   fake CLI (see the live-test memory note). Confirm no real `claude.exe` runs. Never launch, stop or change the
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
11. Ask before anything outward-facing beyond the release flow, or hard to undo.
12. Be usage-conscious: grep before reading, run the smallest test while iterating, cheapest model that does the job,
    escalate after two failed tries.
13. Write for the user plainly: TL;DR first, one recommendation. Needs from the user go on the Needs-you list, never
    only in chat.

## 6. Scratch, disk and load

- **Scratch per run:** one folder per run, e.g. `%TEMP%\orch-scratch\<thread>-<date>\` (or `ORCH_HOME` for your test
  instance). Never put scratch inside a worktree or the repo. **Delete it when the run ends** and report the size
  freed. Review exports (`git archive`) go there too.
- **Worktree cleanup after merge:** once your branch is fast-forwarded into `main` and the release (if any) is out,
  from the main checkout run `git worktree remove ..\orch-<name>` (without `--force`: if it refuses, something is
  uncommitted, so look). Then `git branch -d <name>` (the ref guard refuses
  deleting a branch that is still checked out, so remove the worktree first). Never `git worktree prune`, and never delete directories under `.git`.
  `target\` is 1–10 GB per worktree; Dock needed a 370 GB manual cleanup. Cap yourself at **three live worktrees**;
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

Dock keeps this even for a small app and it stopped later threads re-asking or re-interpreting. Rule: when the user
states a requirement, preference or decision, write it down in the same session, **dated, in their words**, in the
matching plan doc (or the expectations file once it exists, see Proposed next). Your own ideas are labelled
"proposed". Relayed notes are marked "as relayed". Never drop or weaken an entry without the user's word. Pass this
rule on in every brief.

## 9. Release

The release owner releases only reviewed hashes, from `main`, via `tools/guard/release.py` (it refuses two releases at
once, commits not on `main`, and unreviewed commits, and runs the release script in a throwaway worktree of that exact
commit). Tag each release `v<x>`. Keep the previous installer; never delete old release assets. Installing on the
user's PC is a separate, user-approved step. Dock's swap pattern (lock, version re-read, never-overwritten
`.previous-<sha>` copies, one rollback command) is the model if we ever ship an in-place exe swap.

## 10. What we kept and what we dropped from Dock

**Kept:** one worktree per attempt, `main` fast-forward only; evidence bound to a commit (now a fixed four-line
block); no self-review; checks run from the base commit's config (`cargo fmt`, `clippy -D warnings`, `test`);
pre-commit and reference-transaction hooks; a PreToolUse guard with self-serve and need-the-user override tiers and a
log; reviewer handoff notes with a RULES block; scratch per run, deleted; own worktree removed after merge; "no commits
while in review"; a disk cap on worktrees; dated quotes of the user's words.

**Dropped (add on first real need):** the SQLite registry and tokens/leases; the records-task chain; a separate
candidate reviewer thread; shared-scope `--paths` claims (add when three or more builders hit one crate);
park/recover/doctor/cleanup commands; Pi and device guards; the agent mailbox; the coordinator approving every guard
change (only live-guard edits go through the orchestrator); Atlas's `owners.json` and private-index committing;
`autoMode` prose and duplicated deny rules.

## Proposed next (not created yet; the orchestrator decides)

1. **`CODEMAP.md`**, short and hand-written at the repo root (Dock also generates a section; we start manual). A
   table "Start with the change you need": change/question -> files and symbols (`src/api/pair.rs::approve`, IPC
   commands, the HTTP router, the guard, the scheduler, `ui/`, release scripts). Rule: adding, moving or removing a
   component, entry point or interface updates its row **in the same commit**; reviewers flag stale rows (MED if it
   would mislead). Agents read the relevant row before broad searches. Maybe 40 lines.
2. **`docs/expectations.md`**, the user's dated words, grouped by topic (UI, API/security, release, process). Entry
   shape: `**Short title (2026-11-29)**: "exact words" (channel, message id)`. Any thread appends in the same session;
   nobody removes or weakens an entry without the user's word. Seed it from decisions already scattered in
   `docs/api-design.md` and the handoffs.
3. **A guard test table.** Once the command hook is live, run Dock's `replay.py` idea: replay recent transcripts
   through the guard, and turn each false positive into a permanent pass-case row in `test_orch_guard.py`.
4. **An install check:** a test or `install-hooks.ps1 -Check` that fails when the hooks aren't installed in the
   current clone (Dock's advice: hooks aren't versioned, so verify them).
