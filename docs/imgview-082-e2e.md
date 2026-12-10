# imgview 0.8.2 S2c: integration audit + live E2E (2026-12-10)

Branch hotfix-082 (viewer ports c73d2ba 234a54d 68647e6 a75c912, release c8b123c). Tester: Opus, no cargo run.

**Verdict: PASS-WITH-NITS** (1 LOW, below). 74 live checks, 0 failed.

## Integration audit (read, not run unless marked live)

| Entry point | Opens `lightbox()` at | img src route | Route in v0.8.1 web.rs, unchanged? |
|---|---|---|---|
| renderBrief (brief/settings text) | ui/app.js:1408 | md() image → `/file` | web.rs:118 `/file`; yes |
| renderDoc | ui/app.js:2889 (**live**) | `/file?path=` (doc-relative rewrite) | `/file`; yes |
| renderTray | ui/app.js:3052 | `blob:` object URL (app.js:3069), no server route | n/a |
| pipePreview | ui/app.js:4859 (**live**) | `/api/pipelines/{id}/file` (pipeFileUrl, app.js:4831) | web.rs:146; yes |
| pipe_compare.js | ui/pipe_compare.js:60 | `/take` (previous) and `/file` (now) | web.rs:146-147; yes |
| pipe_sheet.js contact sheet | ui/pipe_sheet.js:45, with a set (**live**) | `/api/pipelines/{id}/file`, thumbs `size=thumb`, viewer full size | web.rs:146; yes |

- `git diff v0.8.1 hotfix-082 -- src` touches only src/app/pipe_sheet_tests.rs; web.rs and all handlers are unchanged.
- The served /static/app.js, app.css, pipe_sheet.js, pipe_compare.js, pipe_review.js were byte-compared (live)
  with the worktree files: identical.
- Keys: wire() keydown (app.js `if (ivOpen() && (ivKey(e) || !ctrl)) return;`) gives every plain key to the viewer
  while it is open; pipeReviewKey (pipe_review.js:226, capture phase) returns first on `ivOpen()`. Lightbox z-index 70
  is above .pipe-review 45 (live: elementFromPoint on the stage hit the viewer over the review).
- Not live: renderBrief, renderTray and pipe_compare (code path read only).

## Live setup (own instance only)

- Exe: orch-hk-082\target\debug\orchestrator.exe (built by S1 23:50 12-09) copied to a scratch folder;
  SHA-256 fd566812…7340b identical to the source; it embeds the hotfix-082 `|| ivOpen()` guard and "0.8.2".
- Started with CreateProcessW on a new desktop (CreateDesktopW + STARTUPINFO.lpDesktop), CREATE_NO_WINDOW,
  BELOW_NORMAL, suspended → assigned to a Job Object (KILL_ON_JOB_CLOSE) owned by the launcher → resumed.
  PID 8980, ExecutablePath = the scratch copy, CreationDate 2026-12-09T23:59:32.58-05:00, priority 6.
  Stopped only by TerminateJobObject at 00:03:55; PID 8980 gone afterwards. Nothing showed on the user's desktop.
- Scratch ORCH_HOME; `cli_path` = fake .cmd (checked after launch); the fake CLI log holds only `--help`.
- Driven by Playwright (playwright-core 1.57) with chrome-headless-shell, viewport 1280x800 (viewer stage 1280x762),
  real mouse/keyboard events into that headless page. Screenshots stayed in scratch (deleted).
- Scratch workspace (outside ORCH_HOME): out/tall.png 400x6000, wide.png 8000x300, big.png 6000x6000, small.png;
  view.md with the 3 images + small.png inside a link; pipeline `p`, stage `frames` (gate user, status review):
  i1 = all 4 (contact sheet), i2 tall, i3 wide, i4 big.

## Live results (DOM numbers; each row ran for doc, pipeline preview and contact sheet = 9 opens)

| Image | Fit on open: scale, %, img rect in stage [l,t,r,b] | Pan check zoom | 4 edges reached (img edge px) |
|---|---|---|---|
| tall 400x6000 | 0.127 = 762/6000, "13%", [614.6, 0, 665.4, 762] | 477% | top 0, bottom 762, left 0, right 1280 |
| wide 8000x300 | 0.16 = 1280/8000, "16%", [0, 357, 1280, 405] | 305% | same |
| big 6000x6000 | 0.127, "13%", [259, 0, 1021, 762] | 100% | same |

- Buttons + / − / 100% / Fit: scale ×1.25, back, exactly 1 ("100%"), back to fit; the % label equals
  round(scale×100) after every step (e.g. wide 16% → 20% → 16% → 100% → 16%). All 9 opens.
- Ctrl+wheel (deltaY −100 / +100) at the centre: ×e and back (tall/big 13% → 35% → 13%, wide 16% → 43% → 16%).
- Plain wheel pans to all 4 edges (above). Mouse drag (−300, −200) moves exactly that (wide: y clamps at
  −153.5 = bottom edge); an over-drag of +2000 clamps at (0, 0); the viewer stays open after drags.
- Single image (doc, preview): ← pans by 80 px (e.g. x −627 → −547) and stays on the same image.
- Contact sheet: thumbs load via `/api/pipelines/p/file … size=thumb`; viewer src is full size; caption
  "1 / 4 · out/tall.png"; → gives "2 / 4 · out/wide.png", ← back. Esc closes the viewer, the sheet stays.
- Doc: Esc closes the viewer and the doc tab stays; small.png inside `<a href>`: the viewer opens, page URL
  unchanged, 0 popups; a click on the bare backdrop closes.
- Review underneath (Review all (4), item i1, viewer opened from its preview): keys → ← n p a r 1 with the viewer
  open: PR.i stays 0, review still open, queue still 4 (no approve/redo), "1" set the viewer to 100%.
  Esc: viewer closed, review open, PR.i 0. Control: → afterwards moves the review to item 2; Esc then closes it.

## Finding

- **LOW, ui/app.js:2833 with ui/app.js:2810.** For an image already in the cache, `lightbox()` fits at once
  (`img.complete`), then the async `load` listener (`ivFitView`) fits again and drops any zoom/pan made in between.
  Live repro: review preview → viewer → "1" pressed right away stayed "13%" (keydown defaultPrevented = true);
  the `load` event fired 0 times before the key, once within 800 ms; "1" after that gave "100%". Only a quick first
  action is lost. Fix idea: in the load handler skip the refit when this src was already fitted with its natural size.
  The E2E above waits 800 ms after each open, so its numbers are not affected by this.
