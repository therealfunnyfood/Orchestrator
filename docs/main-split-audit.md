# Main split audit (2026-12-10)

Read-only audit. Goal: take the parked 0.9.0 shared-workspaces work off `main` so the next feature
(Brain) can ship on the 0.8.x line. Base for the new main: tag **v0.8.2** (commit `2e32b4f`, tag object `b9c182d`).
Old main tip at audit time: `3cf95b0`. `origin/main` = `5c860f5` (v0.8.0 era, an ancestor of v0.8.2, so the
new main is a fast-forward for origin). `backup/main` = `83d734f` (contains the parked work).

## TL;DR

- `v0.8.1..main` = **161 commits** (80 first-parent). 9 are hotfix-082 commits already inside v0.8.2.
- **SHIP-READY 9**, **PARKED 139**, **UNSURE 2**, **DROP 2** (merges with no content of their own on the new base).
- All 9 SHIP-READY cherry-pick onto v0.8.2 with no dependency on PARKED code; one trivial conflict
  (append-only `docs/review-log-ui.md`, resolved by keeping both sides).
- Backup: **139/139** PARKED commits are reachable from `park-090` and from `backup/park-090` (both `fee9ece`).
- Blocker for Brain on 0.8.x: `docs/plan-brain.md` is written for base = main / ship as 0.10.0, and its slice C1
  edits `src/share/scope.rs` and `src/share/pathrule.rs`, which don't exist on v0.8.2. The plan needs a rebase pass (section 5).

## 1. Classification of `v0.8.1..main`

### Already in v0.8.2 (9, not cherry-picked)
`c73d2ba 234a54d 68647e6 a75c912 c8b123c f03352a ba3c48f 45224e9 2e32b4f` (hotfix-082: image viewer, 0.8.2 release + its logs).

### DROP (2)
- `0c27f49` Merge hotfix-082 (v0.8.2) into main: not needed, the new main starts at v0.8.2.
- `270c4d2` merge rel-081 (0.8.1) into main: v0.8.1 is already an ancestor of v0.8.2.

### SHIP-READY (9), in cherry-pick order
| Commit | Subject | Review |
|---|---|---|
| `63fe684` | docs: plan for UI scroll and small bugs | plan doc, no review line (none needed by the process for plans; flagged) |
| `f02bdff` | ui: CSS overflow and cut-off (S1) | review-ui-bugs FIX-REQUIRED, closed by rereview-ui-bugs **PASS-WITH-NITS** (`docs/review-log-ui.md`) |
| `68e2b84` | ui: Queue, Needs, sweep, Brief keep their place (S2) | same as above |
| `9a1a14d` | ui: Threads render race, overlay scroll (S3) | same as above |
| `a88287f` | docs: review log for ui-bugs (FIX-REQUIRED) | log |
| `fbcba61` | ui: renderManage gen after early return | rereview-ui-bugs **PASS-WITH-NITS** |
| `3c7ed94` | docs: re-review log for ui-bugs (PASS-WITH-NITS) | log |
| `761d56e` | docs: research note, "second brain" | **no review line** (doc only) |
| `3cf95b0` | docs: plan for Brain (task-19) | **no review line** (doc only) |

Plus this audit's own commit (`docs/main-split-audit.md`), doc only.

The ui-bugs commits reached main through merge `fbe0288` (main into share-s1); their own parent chain starts at
`d08628f` (a share-s0 docs commit), but they touch only `ui/app.css`, `ui/app.js`, `ui/pipe_review.js`,
`tests/ui_*.rs` and `docs/`. No added line mentions share/guest/member.

### UNSURE (2): mp-1a KeyWriter hardening (not shared workspaces)
- `4fb23e5` Reapply "Fix rereview2-mp-1a LOW: fail-closed allowlist for KeyWriter" (`src/vault.rs`, reverts `2728518`)
- `9d1276b` Reapply "Fix rereview3-mp-1a MED: KeyWriter allowlist counts and places each allowed line" (`src/vault.rs`, reverts `9e11861`)

These were reverted on rel-081 so 0.8.1 shipped without them, then reapplied on main. They have **no review
line**, and the last review of that chain, rereview4-mp-1a (`docs/review-log-providers.md:14`), is
**FIX-REQUIRED with a HIGH** (`#[derive(Default)]` on KeyWriter passes the scan). `park-090`'s resume notes call
mp-1a "task-9". They do cherry-pick cleanly onto v0.8.2 (test-only scan code in `vault.rs`).
**Recommendation: leave them out of the new main.** They stay reachable on `park-090` and `backup/park-090`;
finish mp-1a as its own task (task-9) with a fresh review before shipping.

### PARKED (139)
Everything else in `v0.8.1..main` that isn't in v0.8.2: share-s0 design revisions and their logs, share S1-S6a,
S2-GW, S2 box, S3, S4, S5/S5b, S6bc, share-merge, share-portfix, share-nits, share-15-6/15-7 logs, and their merges.
Four subjects don't say "share" but are part of it: `1cb2050` (task-15-7 UI rows log), `2f33a3b` + `2bbf231`
(deflake of `src/share/gateway_tests.rs` / `pairing_tests.rs` and its log), `5349b13` + `21a21bf` (guest_tests
fix after the portfix merge). Full list: `git rev-list v0.8.1..main --not v0.8.2` minus the 13 commits above.

## 2. Cherry-pick dry run (done in a throwaway detached worktree at v0.8.2, then removed; no cargo)

```
63fe684 ok  f02bdff ok  68e2b84 ok  9a1a14d ok
a88287f CONFLICT docs/review-log-ui.md (v0.8.2 appended the review-082-port line at the same spot)
         -> resolved with git merge-file --union (keep both lines)
fbcba61 ok  3c7ed94 ok  761d56e ok  3cf95b0 ok
```
Result vs old main for the shipped paths: `docs/plan-ui-scroll-bugs.md`, `docs/plan-brain.md`,
`docs/research-second-brain.md`, `tests/ui_*.rs` identical; `docs/review-log-ui.md` same lines, only the
review-082-port line sits in a different place; `ui/app.js`, `ui/app.css`, `ui/index.html`,
`ui/test/share_ui.test.js` differ only by the share UI being absent. `src/` has no `share::` / `mod share`.
**Dependencies on PARKED commits: none.** Not run: cargo build/test on the result. The runner must build and
test before moving main.
UNSURE trial: `4fb23e5`, `9d1276b` also apply cleanly on top (not recommended, see above).

## 3. Backup reachability (`git fetch backup` run; it only added `backup/local-snapshot-2026-12-09`)

| Set | park-090 | backup/park-090 (`fee9ece`) |
|---|---|---|
| PARKED | 139/139 | 139/139 |
| UNSURE (2) | 2/2 | 2/2 |
| ui-bugs SHIP-READY (7) | 7/7 | 7/7 |
| `761d56e`, `3cf95b0`, `0c27f49`, this audit | 0 | **0/4 on any backup branch** |
| v0.8.2 tag / `2e32b4f` | n/a | **not on backup** (no `v0.8.2` tag, no branch contains it) |

`park-090` = old main at `83d734f` + 3 park notes commits. The safety tag below covers the four commits not on backup.

## 4. Commands to rebuild main (DO NOT RUN without the user's OK; the user has OKed moving main)

Run from the primary checkout (main is checked out there; the untracked files
`docs/pairing-diag-*.md`, `docs/plan-090-rest.md`, `docs/plan-imgview-082.md`, `docs/plan-killfix-patch.md`,
`docs/share-wiring-audit.md`, `queue/` stay untouched; no stash, no reset --hard).

```sh
# 0. preconditions
git status --short                       # only the untracked files above; no staged/modified files
git fetch backup
AUDIT=$(git log -1 --format=%H main -- docs/main-split-audit.md)

# 1. safety tag of the current main, pushed to backup first (plus the v0.8.2 tag)
git tag main-before-split main
git push backup refs/tags/main-before-split refs/tags/v0.8.2
git ls-remote backup refs/tags/main-before-split   # must print the old main hash

# 2. build the new main in a throwaway worktree
git worktree add -b main-082 ../orch-main-082 v0.8.2
cd ../orch-main-082
git cherry-pick 63fe684 f02bdff 68e2b84 9a1a14d
git cherry-pick a88287f || {             # expected conflict: docs/review-log-ui.md (append-only)
  F=docs/review-log-ui.md
  git show :1:$F > ../b.tmp; git show :2:$F > ../o.tmp; git show :3:$F > ../t.tmp
  git merge-file --union ../o.tmp ../b.tmp ../t.tmp && cp ../o.tmp $F && rm ../b.tmp ../o.tmp ../t.tmp
  git add $F && git -c core.editor=true cherry-pick --continue; }
git cherry-pick fbcba61 3c7ed94 761d56e 3cf95b0 "$AUDIT"
git log --oneline v0.8.2..HEAD            # expect 10 commits
git grep -n "share::\|mod share" -- src   # expect nothing
cargo build -q && cargo test -q 2>&1 | tail -40   # own target dir, hidden, BelowNormal; must be green
cd ../claude-orchestrator

# 3. move main (FF-only for origin: origin/main 5c860f5 is an ancestor of v0.8.2)
git merge-base --is-ancestor 83d734f park-090 && \
  test "$(git rev-parse park-090)" = "$(git rev-parse backup/park-090)" || exit 1   # parked work is safe
git checkout --detach
git branch -f main main-082
git checkout main
git log --oneline -1                      # = main-082 tip

# 4. clean up
git worktree remove ../orch-main-082
git branch -d main-082
```
Notes:
- Don't push the new main to `backup/main`: it isn't a fast-forward of `83d734f`, so it would need a force-push
  (banned). Push it to backup under a new name (e.g. `git push backup main:main-082`) if a backup copy is wanted,
  and ask the user how to retire `backup/main`.
- Pushing to `origin` stays in the normal release flow (it's a fast-forward from `5c860f5`).
- The local branch `release-0.9.0` and the other share branches stay as they are.
- After the move, 0.9.0 resumes by branching from `park-090` and later merging the 0.8.x main into it.

## 5. plan-brain.md: files whose line ranges need re-checking on the new base

The plan's "Code facts" were grepped on main `761d56e` and its "Base and release line" section recommends
base = main, ship as 0.10.0. On v0.8.2 these differ from old main (`git diff --stat v0.8.2 main`):
`src/app.rs` (+81), `src/main.rs` (+121), `src/mcp.rs` (+70, `shared_gate` absent on v0.8.2), `src/config.rs`,
`src/store.rs`, `src/vault.rs`, `ui/app.js` (+747), `ui/app.css`, `ui/index.html`, `Cargo.toml`.
Absent on v0.8.2: `src/share/scope.rs`, `src/share/scope_tests.rs`, `src/share/pathrule.rs`,
`src/share/pathrule_tests.rs` (slice C1, the `SHARED_DENY` additions, M-C3/M-C4/M-C5/M-C6 mutations and the
"skipped for shared ws" branches have nothing to attach to).
Re-check anyway (unchanged by share, but cited by line): `src/app/command_app.rs`, `src/app/needs_app.rs`,
`src/tasks.rs`, `src/web.rs`, `src/uninstall.rs`.
The plan's sections on base, release line, merge order and the ETA table ("waits on 0.9.0 being out") need
rewriting for 0.8.x; the share scoping becomes a follow-up when Brain is merged into 0.9.0.
