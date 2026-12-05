# Live test: pipelines wave 3 Slice 4 (P25 stalled stage, P30 archive) (2026-12-05)

What was RUN against a real instance, and what is only unit-tested. Build: branch `w3-s4` (debug build).

## Setup (own instance only)

- `target\debug\orchestrator.exe` started on a separate hidden desktop (`CreateDesktopW`, `STARTUPINFO.lpDesktop`),
  below-normal priority. Nothing was shown on the user's desktop.
- `ORCH_HOME` = a new scratch folder; `settings.json` `cli_path` = a fake `.cmd` CLI (checked before any action).
  The instance started no `claude.exe` (no child processes besides conhost and WebView2), and the fake CLI was
  never called.
- Two scratch workspaces, `alpha` (shown) and `beta`, both with pipeline `p` (stages `draft` gate check,
  `polish` gate user; items i1 finished, i2 draft working, i3 polish awaiting review). `state.json` seeded
  `alpha|p` with 3 runs of `draft` at 60 s; beta has no runs.
- Driven by: the window's page over WebView2 remote debugging (`ipcCall`, DOM clicks and reads in that hidden
  page), and edits to the pipeline files as an agent would make them.

## Results

| # | Check | Result |
|---|---|---|
| 1 | Archive the awaiting item i3 (`ipcCall("pipeline_archive")`) | PASS: refused, "i3 isn't finished …" |
| 2 | Archive i1 with its Archive button | PASS: `extras.status.archived = ["i1"]`, row has `.pipe-archived`, hidden; page bar shows "1 archived · show" |
| 3 | Search "Finished" | PASS: i1 shown (`.pipe-show-archived`), i2 hidden |
| 4 | i2 working past 3× the median, counted from the app's first look | PASS: one heads-up in alpha, "p/i2/draft has been working 3m; it usually takes 1m.", board badge "⏳ stalled" on i2/draft; beta (same pipeline id, cell working) has none |
| 5 | Set i2 draft done in the file | PASS: heads-up closed by the app ("no longer working") |
| 6 | Set i1 draft back to working in the file | PASS: `archived = []`, row no longer `.pipe-archived` |

## Decisions (from the user, 2026-12-05)

- P30: a skipped user-gated stage counts only as skipped, never as approved; a done user-gated stage must be
  approved (or picked) by the app's decisions. Archive stays a window-only user action. Tests:
  `a_skipped_user_gated_stage_counts_as_skipped`, `a_done_user_gated_stage_must_be_approved`.
- P25: a cell already working at the app's first look (after a restart, a new file) counts from that first look
  (`Store::pipeline_first_look`, in memory), so its heads-up comes one full threshold later. Only the app's clock,
  never the file's `started`. Test: `a_first_look_cell_counts_from_the_first_look_not_the_files_started`.

## Only unit-tested

Dismissed not re-raised for the same start, the 20-open cap, prune of removed pipelines, stage-label injection,
unknown/stale ids, caps, old state loading (see `src/app/pipeline_status_tests.rs`).
