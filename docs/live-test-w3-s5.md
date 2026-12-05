# Live test: pipelines wave 3 Slice 5 (P14 contact sheet), 2026-12-05

## Setup (own instance only)

- `target\debug\orchestrator.exe` from the w3-s5 worktree, started on a separate hidden desktop
  (`CreateDesktopW` + `STARTUPINFO.lpDesktop`, below-normal priority). Nothing showed on the user's desktop.
- `ORCH_HOME` = a new scratch folder; `cli_path` = a fake CLI (`--help` lists `--settings`, logs and sleeps).
  The fake CLI log showed only `--help`; the instance's process tree held no `claude.exe` (only WebView2).
- Scratch workspace, pipeline `p`, stage `frames`: item `i1` with 12 PNG outputs, item `i2` with 3.
- Driven over WebView2 remote debugging in that hidden page: `openPipelines()`, DOM clicks and synthetic
  `keydown` events on the page's `document` (no OS input). The driver set the thumbs to `loading = "eager"`
  after the sheet opened (the hidden desktop's page doesn't scroll), so all 12 load.

## Results

- One "Contact sheet (12)" button, on `i1 · frames`; none on `i2` (3 images, under the minimum of 4).
- The sheet showed 12 thumbs, 12 decoded, none refused; every `src` was `/api/pipelines/p/file?…` with
  `item=i1`, `stage=frames`, `size=thumb`; labels `f01.png`…`f12.png`. The only button in the preview box: Close.
- Click on thumb 3: lightbox "3 / 12 · out/f03.png", full image (no `size=thumb`, 64 px wide), buttons ← → Close.
  `→` 4/12; `←` ×2 2/12; `←` ×2 wraps to 12/12; `Esc` closed it. A `→` dispatched after closing wasn't
  handled (`defaultPrevented` false) and the sheet didn't change.

## Not run live

- A refused thumb ("can't show") and a failed full image in the lightbox (unit tests cover the server side).

## Cleanup

Stopped only the test instance, by PID tree. Deleted the scratch home, workspace, fake CLI and the
launcher/driver scripts (logged in `.orchestrator/cleanup-log.md`).
