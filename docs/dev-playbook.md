# Dev playbook

How work is planned, built, reviewed, handed off and released in this repo. It takes after the two workspaces that
run the most threads on this machine:
- **Atlas** (`D:\dev\Atlas`): one shared checkout, owned areas, advisory locks, standing Opus reviewers with one log
  per area, red teams with mutation probes.
- **Dock** (`D:\dev\Dock`): one worktree per task, a SQLite task registry (`tools/coord.py`), two-stage independent
  review, fast-forward-only integration.

Sources: their rulebooks, handoffs and tools; a direct reply from each project's orchestrator (2026-11-29); and the
model/effort of about 470 threads in the Orchestrator's thread list. Where this page says "there", it means those two.

**TL;DR**
1. Code is written by Opus at medium. Everything else uses the cheapest model that doesn't change the outcome.
2. Big features start with a plan doc. Every shipped change gets a fresh, read-only Opus review that returns one
   verdict word. Security changes also get a red team.
3. Security tests must fail when their guard is removed (mutation check). Both projects caught Sonnet-written tests
   passing leaky code.
4. Reviewers rotate at about 40% context or 5 reviews. Builders rarely hand off. No one reviews their own work.
5. Only reviewed commits get released, from `main`, fast-forward only. The release step is a script plus a Sonnet thread.

---

## 1. Roles

### What they use there

| Role | Atlas | Dock |
|---|---|---|
| **Planner** | Opus medium. Writes `docs/plans/<topic>.md` before any coder starts. | (part of the builder; decisions go in `docs/engineering.md`) |
| **Builder** | Its orchestrator says Sonnet medium by default, and Opus medium for SEC slices (crypto, auth, policy floor, safety gates, kill switch, isolation tests). A Sonnet builder hands unsafe/FFI work to an Opus subagent and escalates to Opus after 2 failed tries. Note: `AGENT_RULEBOOK_CORE.md` says "all code is written by Opus at medium effort or higher", and the thread list shows Opus medium as the most common builder (about 117 Opus vs. 57 Sonnet threads). | Opus medium; Opus high for risky work and for installs on the user's PC or Pi. Their rule: **any job that writes code uses Opus.** |
| **Submission reviewer** | A dedicated Opus medium thread per area. Opus high for SEC slices with unsafe Win32, privacy gates or auth authority. | Opus medium for code; Sonnet high for docs and records. |
| **Candidate reviewer** | (none: one tree) | Sonnet high, every time (22 of 22 threads). It follows a mechanical recipe and costs about $0.2–1 a review. |
| **Red team** | Always Opus, always fresh. High for safety gates, approvals and signing. | (part of the submission review) |
| **Deploy / release owner** | Sonnet medium. Holds the `atlas-deploy` lock, deploys only reviewed commits, and tags each deploy (`deployed/atlas-<date>`). | The builder integrates its own accepted candidate, then pushes the mirror ff-only. |
| **Records** | (each thread writes decisions into its plan or handoff) | Dedicated thread, Sonnet high. The user's words go verbatim into `docs/expectations/*.md`. |
| **Docs, small fixes** | Sonnet low or medium. | Sonnet high. |
| **Watchers, surveys, lookups** | Haiku, rarely. | Haiku high (some low). |

### What we use

| Role | Model, effort | Notes |
|---|---|---|
| **Planner** | Opus medium | Only for features that span more than one module or touch the API or security model. It writes or extends a plan doc (like `docs/api-design.md`) with a decision table. |
| **Builder** | **Opus medium** | Follows Dock's rule and Atlas's rulebook: this is security-heavy Rust (auth, pairing, IPC/HTTP split), so we don't default to Sonnet for code. Use Sonnet medium for doc-only and mechanical edits. Use Opus high only after two failed tries at the same approach. |
| **Submission reviewer** | Opus medium; **high** for auth, pairing, signing or IPC-gate changes | Fresh thread, read-only. |
| **Candidate check** | A script, run by the release owner | Dock's own advice for a small app: make it a script, not a thread (§2, stage 4). |
| **Red team** | Opus high, fresh | Only for the security surface (§2, stage 3). |
| **Release owner** | Sonnet medium | Runs the HANDOFF.md release recipe on reviewed hashes only. |
| **Records** | none standing | The builder records the user's decisions verbatim in the plan doc, in the same commit. |
| **Lookups, checks** | Haiku low, or a sub-agent | Searches, log scans, "does this file exist". |

## 2. The review pipeline

### Stages

| # | Stage | Who | Checks |
|---|---|---|---|
| 0 | **Plan** (big features only) | Planner | `docs/<topic>.md`: decisions in a table, definition of done per item, the threat model in two lines, what's out of scope. |
| 1 | **Self-check** | Builder | `cargo test` green after the last edit. Staged-diff scan (§4). Each deliverable at a stated level: L1 unit-tested · L2 ran in a scratch instance · L3 live but muted · L4 confirmed by the user. **Mutation check** on any guard it added (see below). Then commit and send the review request. |
| 2 | **Submission review** | Fresh Opus reviewer | Correct against the plan (decision tables win, later decisions win). Safety-critical actions only over wry IPC, never HTTP; no guard loosened; fails closed. No secrets or personal names. The diff stays inside the area the brief named. Tests exercise the real router and guard, and a regression test was seen failing on the old code. **Duplicated or dead code is at least MED** (Dock rates it P2, which means reject). New files actually committed (`git show --name-only`). The reviewer works in a **throwaway worktree** at the hash, re-runs the builder's probes, and adds mutations of its own. |
| 3 | **Red team** | Fresh Opus, high | For changes to the API auth, pairing, signing, approvals, the IPC/HTTP split or the token guard. Runs before a flag goes on or a feature ships, and again after a NO-GO. Threat model: an agent running as the same Windows user, holding the shared token, MCP secrets and `instance.json`, able to script the webview. It writes probes, proves an exploit before calling it one, and keeps the report and probes in `docs/qa/`. |
| 4 | **Candidate check** | Release owner, scripted | The tree being released is what was reviewed: every commit between the last release tag and `HEAD` appears in the review log with PASS or PASS-WITH-NITS, and `cargo test` passes on a clean `git archive` export. If branches were merged, `git merge-tree --write-tree <base> <branch>` equals the released tree. Give the script a timeout (Dock's suggestion) so a hung build can't hold the release. |
| 5 | **Re-review** | Same or fresh reviewer | After FIX-REQUIRED: a **diff-only** review of the fix commits. Each earlier finding is checked off one by one. A changed commit after acceptance needs a new verdict. |

**Three-round rule** (Atlas): if a slice is still FIX-REQUIRED after three rounds, stop patching. Simplify it with a
fail-closed rule or put it behind a default-OFF flag, then review that.

### Mutation check
Both projects learned this the hard way: Sonnet-written security tests twice passed leaky code. So, for every
security or isolation test:
- Remove or weaken the guard it protects (one string replacement at a time, in a throwaway worktree or export).
- The test must now fail. A mutation that survives is a finding.
- The review log line gives the counts, e.g. "18 of 18 killed; R2 (cancel not owner-only) survives -> NIT".

### Review request (builder to orchestrator)

```
REVIEW REQUEST: thread <name> · hashes <a>..<b> · plan docs/<topic>.md §<x> · risk area <auth | IPC | UI | ...>
Levels reached: <item: L1/L2>. Mutations: <n of m killed>. Not tested: <...>.
```

### Verdict words
First line `VERDICT: PASS | PASS-WITH-NITS | FIX-REQUIRED`, then one finding per line:

```
HIGH|MED|LOW  src/file.rs:123 — problem — concrete fix
```

- **PASS**: ship it.
- **PASS-WITH-NITS**: ship it. Nits go in the next commit or the open-items list, with no re-review.
- **FIX-REQUIRED**: at least one HIGH or MED. Fix it, then a diff-only re-review.
- Red-team reports answer each question with **GO / NO-GO** and counts ("0 HIGH, 2 MED, 5 LOW").
- Every review says what was **not** reviewed: files skimmed, tests not run, checked by eye only.
- (Dock's equivalent: accept/reject with P1–P3. P1 or P2 rejects. We use Atlas's words because they're readable at
  a glance.)

### The review log
Use one log per area, `docs/review-log-<area>.md` (e.g. `-api`, `-ui`, `-core`), as Atlas does with
`docs/handoff/reviewer-<area>.md`. It is committed, with no names and no secrets. The reviewer commits **only** this
file. It has three parts:
1. **Log**: one line per verdict.
   `- 2026-11-29 | api-071 | 10791df+23c1c4b | FIX-REQUIRED | HIGH pairing approvable over HTTP; MED bad-sig counter unbounded`
2. **Recurring bug patterns**: grown by each reviewer; the next one looks there first. Starting entries: a
   safety-critical action reachable over HTTP or MCP; checks after the body is read, or no per-route body cap; tests
   that hit a fake path instead of the real router and guard.
3. **HANDOFF**: rewritten by each reviewer as it rotates. Pending queue in order, open findings, tips.

### Rotation and fresh context
- A reviewer rotates at **about 40% context** (Atlas: that's 1–3 big reviews) or **about 5 reviews** (Dock: 5–8).
  Before it goes, it rewrites the log's HANDOFF section. The next one is `review-<area>-<n+1>`.
- The user's rule from Dock: **hand reviewers off often, builders rarely.** Reviewers carry little state and stay
  sharp when fresh. Builders lose context when handed off mid-task.
- **Fresh** means a new thread (not a fork), briefed with the hashes, the spec sections, the threat model and earlier
  findings, but **not** the builder's own conclusion.
- **Independence:** never review your own work. A red team is never the submission reviewer of the same slice
  (Dock's version: whoever reviewed a submission can't review its candidate).
- Reviewers are read-only: they build and test only in a throwaway worktree, which is deleted afterwards, and they
  commit nothing but their log.

## 3. Coordination

Most work here is one builder at a time on `main`. Use the lightest tool that prevents the clash you actually have.

| Problem | Atlas | Dock | Here |
|---|---|---|---|
| Who edits what | `tools/agent/owners.json` maps paths to areas. Others send an integration note through the orchestrator. Shared files are serialised through the orchestrator. | Path claims per task (`claim --paths`), `exclusive_scopes`. | The brief names the area ("you own `src/api/**`; don't edit `ui/`"). Shared files (`Cargo.toml`, `src/main.rs`, `CHANGELOG.md`) are edited by one thread at a time, and the orchestrator decides which. |
| Shared resources | `tools/agent/lock.py` leases with a TTL and a history file. | Leases with `renew --lease`; `park` while waiting on the user. | Two: **the release** and **test ports / scratch `ORCH_HOME`**. Each thread uses its own scratch dir and port. If it's ever needed, a single lock file with an expiry time under `.git/` is enough (Dock's advice). |
| Parallel builders | One tree; `commit-only.sh` commits whole named files through a private index with compare-and-swap. | One `git worktree` per attempt; `main` is never checked out by builders. | **A worktree per parallel builder** (`git worktree add ../co-<task> -b <task>`). It lands on `main` with `git merge --ff-only` after rebasing the *task* branch onto the latest `main`. A single builder stays on `main`. |
| Committing | Never `git add -A`, `commit -a`, `stash`, `reset`, `amend` or `rebase` in the shared tree. | Commit only inside your own worktree, `cd`'d in the same command; a hook refuses main-checkout commits. | Stage **named paths only**. No `-A`, no amend, no stash, no force-push, no history rewrite on `main`. Fix mistakes with a new commit. |
| Shipping | The deploy owner builds a worktree of **reviewed commits only**, so unreviewed HEAD work never ships, and tags each deploy. Preflight scripts run first. | `prepare` → candidate review → `integrate` (compare-and-swap) → ff-only push → ff the root checkout. | The release owner releases only hashes the review log passed (stage 4). If unreviewed commits sit on top, it releases from a worktree at the last reviewed hash. The tag `v<x>` marks each release. |
| Live hardware, the user's apps | Never touch the user's real apps or devices in dev; QA uses fakes. | Guard tools (`tools/guard/swap_exe.py`, `pi.py`) for every swap or restart. | Already a rule: test only in `target\debug\orchestrator.exe` with a scratch `ORCH_HOME`. Never touch the installed app. |

In one line: **one owner per area, a worktree per parallel builder, one release owner, named-path commits, reviewed
hashes only, fast-forward only.**

## 4. The rulebook core (every thread reads this)

Keep it to one screen. Atlas, starting over, would keep its core page short and put three rules in from day one: the
mutation rule, "QA never touches real devices", and strict ownership. All three are here.

1. Never commit `.env`, API keys or personal details. Before every commit, run the staged-diff scan from HANDOFF.md
   and stop on any hit. Test fixtures use neutral names. Never commit HANDOFF.md.
2. Commits end with the `Co-Authored-By:` line from the brief.
3. No history rewrite, no force-push, no deleting old release assets.
4. Test only in your own instance: `target\debug\orchestrator.exe` with `ORCH_HOME` set to a scratch dir. Never
   launch, stop or change the installed app or its data. Stop only processes you started.
5. Safety-critical actions only over wry IPC, never HTTP. Never loosen a guard to make a feature work.
6. Edit only your area. Stage named paths only.
7. No "done" or "verified" without evidence. State the level (L1–L4). "Unit-tested only" is reported as exactly that.
8. Every bug gets a regression test that you saw fail on the old code. Every security test survives a mutation check.
   Look for sibling bugs.
9. Reuse before rewriting. Duplicated or dead code is a review finding.
10. Ask before anything outward-facing beyond the usual release flow, or hard to undo.
11. Be usage-conscious: grep before reading, run the smallest test while iterating, use the cheapest model that does
    the job, stop when done, escalate after two failed tries at the same approach.
12. Write for the user plainly: TL;DR first, one recommendation. Record the user's decisions in their own words.

### Writing a brief
Adapted from Atlas's `tools/agent/templates/thread-brief.md`. Most friction there traced back to a brief that left
one of these implicit. Fill every field, and write "none" rather than dropping one:

```
Mission:          one sentence, the outcome in the user's terms.
Why / user said:  the user's words, briefly, with the date.
Area:             you own <paths>. Do not edit <paths>.
Read first:       docs/dev-playbook.md §4, HANDOFF.md §<x>, docs/<plan>.md §<y>.
Current state:    HEAD <hash>; released <version>; known open items.
Decided / ruled out: what not to re-investigate.
Deliverables:     1. <item>: done when <predicate>, level L<n>.
Shared resources: release owner yes/no; scratch dir and port.
Hard limits:      read-only / no release / no network / ...
Model, effort:    Opus medium (code) | Sonnet medium (docs, release) | Haiku low (checks).
Report:           outcome · commits · verification per item with level · NOT tested · open questions + recommendation.
```

Reviewer briefs add: the exact hashes (`git show <hash>`), the spec sections, the threat model, a numbered "look
hardest at" list, and earlier findings that must now be closed. Leave out the builder's opinion of its own work.

## 5. Handoffs

**When**
- Reviewer: at rotation (§2). Rewrite the HANDOFF section of the area's review log.
- Builder: at about 50% context (Atlas), when blocked, or at a release boundary. Hand off before the context gets
  large, with tests green and everything committed.
- Everyone: before stopping with work in flight.

**Format.** Use `docs/handoff-<topic>.md`. Write the current state, not the history, and check every hash and path as
you write it. Adapted from Atlas's `tools/agent/templates/handoff.md`:

```
# Handoff: <area> (<date time>)
From <thread> to its successor. HEAD <hash>. Tests: cargo test <n> green (after last edit: yes/no).
1. What this area is: the two or three files a newcomer opens first.
2. What is live: released version vs. committed-not-released, and what makes each live.
3. How to run it safely: test command, scratch-instance command, release and rollback steps.
4. In progress: item | state (L1–L4) | very next step.
5. Requests in flight: waiting on / others waiting on us / needs the user.
6. Not verified: claim, and how to verify it.
7. Gotchas found: symptom -> cause -> rule.
8. Shared state left behind: scratch dirs, processes, ports (ideally none).
```

The successor reads the handoff in full, plus §4 here, before doing anything. The last message to the orchestrator
is "handoff ready, HEAD <hash>".

## 6. What to adopt here, ranked

| # | Adopt | Why | Effort |
|---|---|---|---|
| 1 | **Mutation check for security tests** (builder runs it; reviewer re-runs it and adds its own). | The cheapest way to catch a test that passes leaky code. Both projects hit this, and our API auth and IPC gates are exactly that kind of code. | About 20–40 min per security slice; a small `sed`-style script per slice. |
| 2 | **Fresh Opus reviewer per code change, fixed verdict format, per-area review log** with recurring patterns and a HANDOFF section. Reviewer commits only its log. Diff-only re-reviews. | Both projects keep this even at small scale. It makes verdicts comparable and carries reviewer knowledge forward. | 15 min to create `docs/review-log-api.md` and put the format in reviewer briefs. |
| 3 | **Release only reviewed hashes**: a stage-4 script that checks every commit since the last tag has a PASS line, then runs `cargo test` on a clean export, with a timeout. | Atlas's "unreviewed HEAD never ships". It replaces Dock's candidate reviewer with a script. | About 1 h for a PowerShell script called from `release.ps1`. |
| 4 | **Model by role**: Opus medium for all code and reviews (high for auth/pairing/signing); Sonnet medium for release, docs and research; Haiku low for lookups. Escalate after 2 failed tries. | Dock's rule ("code uses Opus") plus "keep usage low" for everything else. | None. |
| 5 | **Red team for the security surface**, before a flag goes on or a feature ships and after a NO-GO, with probes kept in `docs/qa/`. Three-round rule: then simplify fail-closed or default-OFF. | A normal review catches design gaps. Probes prove "an agent can't do this". | One extra Opus-high thread per security release. |
| 6 | **Brief template and REVIEW REQUEST line** (§2, §4), with L1–L4 levels and "NOT tested" in every report. | Most wasted turns there came from implicit briefs. Levels stop "done" meaning "compiles". | None: the orchestrator pastes them. |
| 7 | **Reviewer rotation** at about 40% context or 5 reviews; builders hand off rarely, at about 50%. | Both projects converged on it. | None. |
| 8 | **Plan doc first** for multi-module or security features (already done for the API in `docs/api-design.md`). | Lets a builder and reviewer judge against the same decision table. | Already practised. |
| 9 | **Worktree per parallel builder, ff-only to `main`**; orchestrator serialises shared files. | Only needed when two builders run at once. | About 10 min per use; no tooling. |
| 10 | **Record the user's decisions verbatim** in the plan doc. | Dock keeps this even for a small app. It stops later threads re-asking the same thing or re-interpreting the answer. | None. |

### Overkill for a single-user Rust desktop app
Dock's own orchestrator flagged the first three.
- **Two-stage review with a separate candidate reviewer thread.** Make the candidate stage a script (adoption 3).
- **Dock's SQLite registry, tokens and leases** (`claim`/`submit`/`prepare`/`integrate`). Plain branches, the review
  log, and at most one lock file are enough. Revisit only if three or more builders regularly run at once.
- **Records through the full pipeline, or a standing records thread.** User decisions are few. They go in the plan
  doc in the same commit.
- **Atlas's `owners.json` + `check_commit.py` + private-index `commit-only.sh`.** These exist because many threads
  commit in one shared checkout. Named-path staging and worktrees cover us. Add an owners table only if two builders
  overlap regularly.
- **Hardware locks with TTLs** (GPU, camera, Pi) and the Dock guard tools for the Pi and exe swaps. We have no live
  hardware. The "own scratch instance only" rule is our guard.
- **Ref-guard hooks and a machine-wide command-blocking hook.** "No force-push, no rewrite", plus GitHub branch
  protection if ever needed, covers it.
- **A 120 KB rulebook with a gotchas registry and CODEMAP freshness checks.** Keep §4 to one screen. Add a gotcha to
  HANDOFF.md only when a real incident costs time.
