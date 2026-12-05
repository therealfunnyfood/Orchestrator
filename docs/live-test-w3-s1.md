# Live test: pipelines wave 3 Slice 1 (P17 batch review, P19 redo chips), 2026-12-05

## Setup (own instance only)

- `target\debug\orchestrator.exe` from the slice worktree, started on a separate hidden desktop
  (`CreateDesktopW` + `STARTUPINFO.lpDesktop`, below-normal priority). Nothing showed on the user's desktop.
- `ORCH_HOME` = a new scratch folder; `settings.json` written with the Write tool, `cli_path` = a fake CLI
  (`--help` lists `--settings`, logs and sleeps). The workspace was paused; the fake CLI log stayed empty and
  the instance's process tree held no `claude.exe` (only its WebView2 children).
- One scratch workspace with pipeline `p`: stage `a` gated "user", items `i1`, `i3`, `i4` (text outputs) and
  `i2` (a PNG), all `review`. The scan raised four Needs-you entries.
- Driven over WebView2 remote debugging in that hidden page: `openPipelines()`, DOM clicks and synthetic
  `keydown` events dispatched on the page's `document` (no OS input).

## Results

- The page bar showed "Review all (4)"; the overlay opened at "Review 1 of 4" (`p · i1 · a`), the text
  output loaded, Approve on.
- `keydown a` with `repeat: true`: nothing happened (still 1 of 4).
- `a` three times: i1, i2 (image loaded first), i3 approved; after each the queue reloaded (4 → 3 → 2 → 1).
  `state.json` `pipeline_decisions`: `p/i1/a`, `p/i2/a`, `p/i3/a` all `approved`, `source: "window"`; their
  Needs-you entries closed; `p/i4/a` stayed open.
- `r` opened the redo form with the eight built-in chips; clicking "Too long" and "Pacing" made the note
  "Too long; Pacing; "; `a` and `n` dispatched on the textarea were ignored. Cancelled.
- `out/i4.txt` swapped on disk, then `a`: the app refused with "outputs changed, review again" (toast), the
  queue reloaded and the entry showed "Changed, review again" with the new text; nothing recorded for i4.

## Not run live (unit-tested only)

- Pick by `1-9` on a choices stage, a refused / unpreviewable file keeping Approve off, `Esc`, `←`/`P`.

## Cleanup

Stopped only the test instance, by PID tree. Deleted the scratch home, workspace, fake CLI and the
launcher/driver scripts.
