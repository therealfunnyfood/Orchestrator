# Live test: pipelines wave 4, Slices 1-5 (2026-12-05)

What was RUN against a real instance, and what is only unit-tested. Build: `main` at `dd9748b` (debug build).

## Setup (own instance only)

- `target\debug\orchestrator.exe` started on a separate hidden desktop (`CreateDesktopW`, `STARTUPINFO.lpDesktop`),
  below-normal priority, no console. Nothing was shown on the user's desktop.
- `ORCH_HOME` = a new scratch folder; `settings.json` `cli_path` = a fake `.cmd` CLI (checked before any action and
  again after launch). The fake CLI was never called; the instance's only children were conhost and WebView2.
- The scratch workspaces sit outside `ORCH_HOME` (a workspace inside the app's data dir has its files refused as app
  data, by design). Two workspaces, `alpha` and `beta`, each with pipeline `p` (stages `design` → `rights` gate
  check → `listing` gate user; role `writer` bound to a thread of that workspace) and pipeline `w` (stage `a`,
  `output_dir: out/{item}`, item `w1` working).
- Driven by: the window's page over WebView2 remote debugging (`ipcCall`, `sendIpc`, DOM clicks and reads in that
  hidden page, `switchWorkspace`), and edits to the pipeline files as an agent would make them.

## Results

| # | Slice | Check | Result |
|---|---|---|---|
| 1 | S1 | `rights` check `fail` / `warn` / no `check` → cell `kind: "check"` awaiting, `listing` `blocked_by: ["rights"]`; `pass` → no cell, `listing` free | PASS |
| 2 | S1 | Needs you: "p/i1/rights check: fail. Look at the evidence, then override or ask for a redo." (also `warn`, `no result`); none for the passed item | PASS |
| 3 | S1 | Board badges "✗ check failed" / "! check warning" / "✓ check passed" / "? no result"; evidence link to `evidence/report.md`; primary button labelled "Override" | PASS |
| 4 | S1 | Click Override on i1 in the page → cell approved with note `override`, label "check overridden by you", `listing` unblocked, Needs-you n1 closed by the user | PASS |
| 5 | S1 | Evidence file edited after the override → i1/rights awaiting again, `listing` blocked again | PASS |
| 6 | S2 | A settled PNG dropped into `out/w1` → added to `outputs` by the scan; `.part` and dotfile skipped; beta's same pipeline untouched | PASS |
| 7 | S2 | Young file (6 s old at the tick) stayed pending while a settled one beside it was taken; taken on the next tick with the dir mtime unchanged | PASS |
| 8 | S2 | Agent removes an app-added path from `outputs` → not re-added after a tick; board shows "5 found in folder" mark | PASS |
| 9 | S3 | `pipeline_report` save → `.orchestrator/pipelines/reports/p/i1.md` written, same as returned; injected title escaped (`\[x\]\(http…\)`, `\!\[i\]`, `\<script\>`, `\|`, `\#`), no link made | PASS |
| 10 | S3 | Second save overwrites; a client `path` arg ignored; item `con` refused | PASS |
| 11 | S3 | `pipeline_open_folder` on a stage with no `output_dir` and with a bad item id → "can't open that folder" (both refused before the opener; Open folder never clicked) | PASS |
| 12 | S3 | `/api/open` on existing files `a&calc.txt`, `b%PATH%.txt`, `c!x!.txt`, `d,e.txt`, `f;g.txt`, a UNC path (`\\127.0.0.1\c$\…`, editor and reveal) and a comma path (reveal) → 400 "can't open that path"; no editor or Explorer started | PASS |
| 13 | S4 | `pipeline_template {}` lists the 4 templates; "New from template" button present; `product-listing` created as `shop` (design user → rights-check check → listing user, `output_dir items/{item}/<stage>`, no roles) | PASS |
| 14 | S4 | Create `shop` again and create over `p` → "not created: pipeline … already exists", files byte-identical; beta has no `shop` | PASS |
| 15 | S4 | Digest: 1 approval in beta, 2 overrides in alpha, then `digest_now` in alpha → "Pipelines: 1 waits on you · 3 approved since the last digest" (alpha's 3 decisions since its last digest; beta's not counted). First digests at start: alpha 3 wait, beta 4 wait | PASS |
| 16 | S5 | Cast chip "Writer · writer-1" is a button; a role naming beta's thread shows "no thread", no button; click → `openSide("writer-1")` (side pane shows writer-1); nothing sent | PASS |
| 17 | S5 | Status changes of a cell already in the file and a decision → trail events in order; Handoffs list "listing ready for review by lister-1", "you approved listing (window) · 10s later" | PASS |
| 18 | S5 | Beta's trail (same pipeline id) separate: "design started", "design ready for review by maker-b · 1m later"; an agent string `bad agent; rm -rf` dropped; two separate trail files | PASS |
| 19 | S5 | A stage with no entry in the item's `stages` that an agent starts (todo → working) → no "started" event | FAIL (see below) |

## Findings

- **FAIL (MED), P23 first update of a stage isn't recorded.** `src/app/pipeline_trail.rs:176`
  (`let Some(cell) = it.stages.get(&s.id) else { continue };`) skips stages with no entry, so they are never "seen" as
  `todo`. `pipeline::update` creates the entry on an agent's first update to a stage (`src/pipeline.rs:691`), so the
  usual "X started by agent" handoff is treated as a first look and dropped. Live: alpha i3 `listing` (no entry) →
  `working` by lister-1 recorded nothing; beta i3 `design` (entry present) → `working` was recorded. Suggested fix:
  treat a missing entry of a known item as seen `todo` (a new item still records nothing on first look).
- **LOW, P29 report shows a voided decision.** `src/app/pipeline_export.rs:97-99,184-185` list the stored decision
  without checking its fingerprint, so after the evidence edit (check 5) the report still said "Decision: approved"
  for i1/rights while the board showed it awaiting. The digest count (check 15) counts that decision too, which
  matches the plan's wording (decisions with `at > since`).

## Only unit-tested

P28 actually opening Explorer (stub only; the plan's one user click after release), `checked_dir` refusals for
junctions/device names/missing dirs and `shell_safe` comma folders on the open-folder path, the watch's dir and
candidate budgets, symlink/hard-link refusals, removed-set survival across a restart, the 30-event/256 KB trail caps,
trail prune of removed pipelines, report save refusals for a junction `reports/` or a hard-linked target, and the
first-scan single-notification migration case (see the wave-4 test files under `src/app/`).
