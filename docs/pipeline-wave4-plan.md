# Content pipelines wave 4: build plan (automation + export)

TL;DR: one seam commit (S0, Opus HIGH: three new window-only IPC ops, the route table, the scan and
decide hooks, and the one shared folder check `checked_dir`/`shell_safe`, built and tested in S0) on main, then five slices, **at most three at a time**: round A = Slices 1, 2, 3 (all
Opus HIGH: gate semantics, file-system watch, desktop opener + disk export); round B = Slices 4, 5
(Opus medium). Base: main 2b83ad5 (0.7.8). Design: docs/content-pipeline-design.md §1 (P3, P4, P20,
P22, P23, P26, P28, P29), §3, §4.

**No slice runs anything.** P20 checks are agent-reported verdicts with an evidence file (the manifest
already has `check: {result, evidence}`); the app never executes a check. That keeps this wave out of
exec-gate work (see Slice 1 and Q1). If the user later wants app-run checks, that is its own design.

## Code these build on (main 2b83ad5)

- `src/pipeline.rs`: `Stage.output_dir` (83), `StageState.check` (133), `Check {result, evidence}`
  (156), `GATES` (36: user, check, auto), `CHECK_RESULTS` (37: pass, fail, warn), `check_id` (181),
  `check_path` (190), `base_dir` (213), `resolve` (225), `update` (537; private `LOCK` at 41).
- `src/pipeline_decide.rs`: `effective` (160), `ready` (326), `state` (332), `Cell` (343),
  `cells` (359; user gate only at 367; `blocked_by` counts only user-gated needs at 384-386, so today
  a failed `check` stage blocks nothing), `stage_outputs` (299).
- `src/pipeline_preview.rs:92` `listed` (outputs, choice paths, check evidence), the segment rules
  (~80-88), `open`/`open_plain`. `src/api/v1_media.rs` `served_dirs`, `Checked`.
- `src/app/pipeline_app.rs`: `pipeline_scan` (81-148; `pipeline_observe` 87, `pipeline_stall_scan`
  88, `pipeline_stall_prune` 119, `pipeline_notify` 147), `decide_checked` (188; "user" only at 199),
  `decide_record` (225-243). `pipeline_view.rs:14` `pipeline_extras`. `pipeline_status.rs:171`
  `pipeline_finished`. `pipeline_cast.rs:24` (role → thread, this workspace only).
- `src/app/digest_app.rs:73` `send_digest` (returns early when nothing is held; `digest_text` at 86).
  `src/digest.rs:104` `digest_text` (pure).
- IPC: `src/main.rs:787-791` pipeline arms via `pipeline_ipc`; `USER_OPS` 126. `src/api/routes.rs`
  rows 308-329, never-a-route list 401. Seal tests `src/mcp.rs:1835-1864`; UI file list 1714.
- UI: `ui/app.js:4395` `PIPE_HOOKS {head, cell, item, page, redo}`; `pipeBoard` 4475; `pipeCell`
  4516; `pipePreview` 4658; `openSide(key)` 2542 (opens a thread in the side pane). Modules
  `ui/pipe_*.js` (`web.rs:32-33`, 102-103; `ui/index.html:137-138`). `ui/pipe_items.js:68` `pipeCard`
  (P7 timeline card). CSS anchors `ui/app.css:812-886`, last `/* pipe: sheet */` at 886.
- **Do not use** `POST /api/open` (`web.rs:453`, token route that runs `explorer.exe`, or `cmd /c code
  -g <path>` at 465-468, on any existing client path): P28 gets its own sealed op, and S3 also fixes
  that route (LOW-14 of docs/review-plan-w4.md).
- `src/app/pipeline_takes.rs:116` `write_take` pairs each output with the hash `decide_checked` took
  (fewer hashes than outputs: no take), so `Checked.out.hashes` must stay output-aligned (S1).
- `src/app/pipeline_cast.rs:53` `pipeline_notify` already sends ONE notice per workspace per scan for
  all entries it raised; Needs-you entries are one per cell.

## S0: seam commit (on main first; Opus HIGH, M, ~3 h incl. review)

No behaviour change except the protocol/tool wording. Removes every shared-file collision. Revised
after docs/review-plan-w4.md (c87d3f7, FIX-REQUIRED): every finding is folded in below.
1. **UI modules** (header comment only): `ui/pipe_check.js` (S1), `ui/pipe_watch.js` (S2, may stay
   near-empty), `ui/pipe_export.js` (S3), `ui/pipe_start.js` (S4), `ui/pipe_trail.js` (S5).
   `include_str!` + `/static/` routes beside `web.rs:32-33`/102-103, `<script>` tags after
   `index.html:138`, all five in the `mcp.rs:1714` list. CSS anchors after `app.css:886`:
   `/* pipe: check */`, `/* pipe: watch */`, `/* pipe: export */`, `/* pipe: start */`,
   `/* pipe: trail */`, 3 blank lines apart.
2. **Hooks** in `ui/`: `PIPE_HOOKS.card = []`, called by `pipeCard` (`pipe_items.js:68`) with
   `(cardEl, {pid, item, one})` after the card is built; `PIPE_HOOKS.empty = []`, called by
   `renderPipelines` when the workspace has no pipeline (the P4 starter list lives there).
3. **Server stubs** (`pub(super)`, empty bodies; `mod` lines in `src/app.rs:42-51`):
   - `src/app/pipeline_watch.rs`: `pipeline_watch(&self, ws, id, &m) -> Option<Manifest>` (None);
     called in `pipeline_scan` **before** `pipeline_observe` (87); `Some(m2)` replaces `m` for the rest
     of that pipeline's scan. `src/pipeline.rs`: `pub(crate) fn add_outputs(ws, id, adds:
     &[(String, String, Vec<String>)]) -> Result<Option<Manifest>, String>` (Ok(None)), under `LOCK`.
   - `src/app/pipeline_export.rs`: `pub fn pipeline_open_folder(self: &Arc<Self>, _w:
     &crate::WindowSeal, args) -> Result<Value, String>` and `pub fn pipeline_report(self: &Arc<Self>,
     _w: &crate::WindowSeal, args) -> Result<Value, String>` (Err "not built yet"); `type Opener =
     fn(&Path) -> Result<(), String>`; `fn opener() -> Opener` (real one under `cfg(not(test))`, a
     recording stub under `cfg(test)`: tests can never reach `explorer.exe`).
   - `src/pipeline_templates.rs` (`mod` in `main.rs` beside 29-31): `pub fn list() -> Value` (`[]`),
     `pub fn args(id, pipeline_id, title) -> Option<Value>` (None). `src/app/pipeline_start.rs`:
     `pub fn pipeline_template(self: &Arc<Self>, _w: &crate::WindowSeal, args)` (Err). `src/pipeline.rs`:
     `pub(crate) fn create(ws, args) -> Result<..>` = `update` that refuses an existing id **under the
     same LOCK hold** (a template never merges into or overwrites a pipeline). Implemented in S0, with
     tests: existing id refused, file unchanged; caps and validation as `update`.
   - `src/app/pipeline_trail.rs`: `pipeline_trail_observe(&self, ws, id, &m)` (after
     `pipeline_stall_scan`, 88), `pipeline_trail_decision(&self, c: &Checked, d: &Decision)` (called
     in `decide_record` with `&d` BEFORE the store insert at 228 moves it; the trail write itself is
     cheap and after the lock is dropped), `pipeline_trail_prune(&self, ws, &good)` (beside
     `pipeline_stall_prune`, 119), `pipeline_trail(&self, ws, id, &m) -> Value` (Null).
     `pipeline_extras` gains `trail`.
   - `src/app/pipeline_digest.rs`: `pipeline_digest_line(&self, ws, since: f64) -> Option<String>`
     (None); `send_digest` appends it to `body` (`"{body}\n{line}"`) after `digest_text`, never for an
     empty digest.
   - Test stubs (empty `#[cfg(test)]` modules, one owner each): `pipeline_check_tests.rs` (S1,
     `src/`), `pipeline_watch_tests.rs` (S2), `pipeline_export_tests.rs` (S3), `pipeline_start_tests.rs`
     (S4), `pipeline_trail_tests.rs` (S5), all in `src/app/` except S1's.
4. **Implemented in S0 (not stubs), with tests in `src/app/pipeline_dir_tests.rs` (S0's own):**
   - `src/app/pipeline_dir.rs` `pub(super) fn checked_dir(ws, m: &Manifest, item, stage, dirs) ->
     Result<PathBuf, String>`: stage's `output_dir` with `{item}` → checked item id; `pipeline::resolve`
     (relative, no `..`, no drive/UNC/ADS); every component that is a Windows device name (`con`,
     `nul`, `aux`, `prn`, `com1`-`com9`, `lpt1`-`lpt9`, any case, with or without extension) refused;
     every component from `base_dir` down checked with `symlink_metadata` (any reparse point refused);
     canonical dir starts with the canonical base and is not under `served_dirs`; must be a directory.
     Returned WITHOUT the `\\?\` prefix (`\\?\UNC\…` refused). S2 and S3 only call it.
   - `pub(super) fn shell_safe(p: &Path) -> Result<String, String>` (same file): refuses any path
     containing `,` `;` `"`, a control character, or a component starting with `/`; refuses a
     remaining `\\?\` form. Used by every Explorer/editor spawn (S3).
   - Tests: junction component, symlinked dir, `..` via `{item}`, ADS, `{item}` = `con`/`LPT1.txt`,
     app-data dir, a file instead of a dir, missing dir → refused; plain dir → returned without
     `\\?\`; `shell_safe` refuses `a,b`, `a;b`, `a"b`, `x\/select`, `\\?\UNC\h\s`. **Mutations:** drop the
     reparse walk; drop the canonical-prefix check; drop the device-name check; drop the comma refusal;
     keep `\\?\` → each red.
5. **Protocol + tool text** (S0 writes both now, so S1/S2 don't share them): `content-pipeline-protocol.md:56`
   `check` = "a check stage: passes only when its `check.result` is exactly `pass` (status review/done);
   anything else, including no `check`, waits for the user (override or redo)"; a new line: "files that
   appear in a stage's `output_dir` while it is working, in review or redo are added to its outputs by
   the app; files you removed from `outputs` are not added back". `mcp.rs:280` `check` description: same
   P20 sentence. Changelog line for the next release (Q9).
6. **IPC + coverage**: arms after `main.rs:791` via `pipeline_ipc`: `"pipeline_open_folder"`,
   `"pipeline_report"`, `"pipeline_template"`, each `app.<op>(&WindowSeal(()), msg)`. `routes.rs` after
   329: `("pipeline_open_folder", WindowAlways)`, `("pipeline_report", WindowForNow)`,
   `("pipeline_template", WindowForNow)`; `pipeline_open_folder` joins the never-a-route list (401).
   None in `USER_OPS`. Seal test (`mcp.rs:1835-1864`) extended over `pipeline_export.rs` and
   `pipeline_start.rs`: each signature takes `&crate::WindowSeal`, each arm passes `&WindowSeal(())`,
   none is an MCP tool. **Mutations** (S0 builder + reviewer): drop the seal from one signature; drop
   one routes row (`ipc_coverage_is_complete` red); add `pipeline_open_folder` to `USER_OPS`; register
   any of the three as an `/api` route → each red.

File ownership after S0 (no file in two slices): S1 `pipeline_decide.rs`, `pipeline_decide_tests.rs`,
`pipeline_check_tests.rs`, `pipeline_app.rs` (`decide_checked` 188-220 incl. its fingerprint,
`pipeline_decide`'s Approve branch, the scan's tldr at 120), `pipeline_status.rs` (`pipeline_finished`
only), `pipeline_takes_tests.rs` (one added test), `CHANGELOG`, `ui/pipe_check.js`. S2
`pipeline_watch.rs`(+tests), `pipeline.rs` (`add_outputs` only), `ui/pipe_watch.js`. S3
`pipeline_export.rs`(+tests), `web.rs` (`open_path` 453-489 only), `ui/pipe_export.js`. S4
`pipeline_templates.rs`, `pipeline_start.rs`(+tests), `pipeline_digest.rs`, `ui/pipe_start.js`. S5
`pipeline_trail.rs`(+tests), `ui/pipe_trail.js`, `ui/pipe_cast.js`. `content-pipeline-design.md`:
S1 adds the P20 note, S4 the P26 note, S5 the P22/P23 notes (each its own §1 line, so no overlap).
CSS only under each slice's anchor. Nobody else edits `app.js`, `main.rs`, `routes.rs`,
`digest_app.rs`, `pipeline_dir.rs`, the protocol doc or `mcp.rs`. Round A = S1, S2, S3 fully in
parallel (`checked_dir` is real from S0). Merge order: S1 first (it changes what counts as reviewed;
S4's templates and S5's trail read it), then any order.

## Slice 1: P20 check stages with evidence (Opus HIGH, S+, ~90 steps)

Gate semantics, so HIGH. **The app runs nothing**: the verdict is the agent's `check.result`, the
evidence a listed file. Fail closed: a stage whose effective gate is `check` counts as passed only
when its status is `review`/`done` AND `check.result == "pass"` exactly. Anything else (`fail`,
`warn`, no `check`, a result not in `CHECK_RESULTS`) makes it a cell the user reviews, like a user gate.
- `pd::cells` (359): a `check` stage that hasn't passed yields a `Cell` with `kind: "check"` (new field;
  `"user"` for user gates) and the same states (`awaiting`/`approved`/`redo`). A passed check counts as
  approved for `blocked_by`; `blocked_by` (384) counts `check` needs too (today only `user`). Its
  fingerprint = outputs, then the evidence file, then `check.result` (one helper in
  `pipeline_decide.rs` used by both `cells` and `decide_checked`), so an override binds to the verdict
  and the evidence the user saw. `Outputs.hashes` stay output-aligned: the evidence hash is mixed into
  the fingerprint only, never pushed into `hashes` (takes at `pipeline_takes.rs:116` unchanged).
- `decide_checked` (188-220): accepts gate `user`, or `check` with the check not passed (same seal,
  same helper fingerprint, STALE). `pipeline_decide`'s Approve on a failed check = "override",
  recorded with `note: "override"` unless the user typed one; Redo sends the note and keeps a take as
  today. `pipeline_finished` (status.rs:171): a check stage is finished only if passed or overridden.
- Needs you: the scan's tldr (`pipeline_app.rs:120`) for a check cell says "`pid/item/stage` check:
  fail. Look at the evidence, then override or ask for a redo." (ids and the result word from
  `CHECK_RESULTS`, else "no result", never agent text). Notification stays one per workspace per scan
  (`pipeline_notify`), however many old check cells the first scan after the upgrade raises (Q9).
- **Migration (Q9):** fail closed for existing pipelines too: a `check` stage with no `check` or a
  non-`pass` result becomes awaiting; its downstream stages block; an archived item it belongs to
  un-finishes and shows again. S1 adds the changelog line ("check stages now wait for you unless
  the agent reported `pass`") and the P20 note in `content-pipeline-design.md` §1.
- UI (`pipe_check.js`, `cell` hook): badge ✓ pass / ✗ fail / ! warn / ? none; "Evidence" opens the file
  through `pipePreview` (it's listed). Decisions go only through `pipeSend` (no `ipcCall(` in the module).
**Tests** (`pipeline_check_tests.rs`, `pipeline_decide_tests.rs`): fail, warn, missing check, `"PASS"`,
`"pass "` each → awaiting and the next stage `blocked_by` it; pass → no cell, next stage free; override
unblocks; evidence edited after the board loaded → STALE; result flipped fail→pass→fail voids the
override; `decide_checked` refuses a passed check and an `auto` stage; user gate set to `check` (P18)
behaves the same; finished needs pass or override; **pre-S1 manifest** (a `done` check stage with no
`check`, the next stage done, the item archived) → the check cell awaiting, next stage `blocked_by`
it, item not in `archived`; a first scan raising 5 such cells sends exactly one notification;
**takes:** Redo on a failed-check cell with 2 outputs + evidence keeps a take of the 2 outputs
(`pipeline_takes_tests.rs`), `hashes.len() == outputs.len()`. **Mutations:** accept any result but `fail`
(warn/missing tests red); drop the check-need from `blocked_by`; leave `check.result` out of the
fingerprint; push the evidence hash into `hashes` (takes test red); let `decide_checked` take a
passed check; case-insensitive "pass"; treat a missing `check` as pass (migration test red). Static: no
`innerHTML`/`ipcCall(` in `pipe_check.js`.
**Live** (own instance: `target\debug\orchestrator.exe`, scratch `ORCH_HOME`, fake CLI, hidden): a
design → check → listing pipeline; set check `fail` with a report.md → Needs-you entry, listing blocked;
override in the window → unblocked; `pass` on a fresh item → no entry.

## Slice 2: P3 output-folder watch (Opus HIGH, M, ~100 steps)

File-system input that feeds what can be approved, so HIGH. Poll on the existing 30 s blocking scan
(and after each `pipeline_update`); no OS watcher, no extra thread.
- **Which cells:** stages with `output_dir`; cells with status `working`, `review` or `redo` (never
  `todo`, `done`, `skipped`, `failed`). The dir comes only from S0's `checked_dir` (resolve, device
  names, reparse walk, canonical prefix, not app dirs); refused → skipped. One level only (no recursion).
- **Files taken:** names passing the preview's segment rules, extension known to the preview's
  `kind_of` and in the stage's `kinds` if it declares any, NOT already in the cell's outputs and NOT in
  the cell's removed set (below); skipped without opening: dotfiles, `~$*`, `*.tmp`, `*.part`,
  `*.crdownload`, and files modified < 10 s ago (from the dir entry's metadata; still being written).
  A candidate is then checked by the preview's own plain-file check (`pipeline_preview::open_plain` →
  `Checked`: regular, no reparse point, one link, final path) — no new nlink code.
- **Bounds:** per workspace per scan: ≤ 100 dirs listed (round-robin cursor), ≤ 500 entries read per
  dir, ≤ 1,000 candidate checks (`open_plain` calls) in total, the rest wait for the next scan. A dir
  whose modified time is unchanged is not re-read, **unless its last listing skipped a young/temp file
  or ran out of budget** (cache entry = mtime + `pending` flag; pending dirs are always re-read). Cursor
  and cache live in one `Mutex` per workspace on `App` (the scan after a `pipeline_update` and the 30 s
  tick can overlap), pruned with the pipeline. ≤ `MAX_OUTPUTS` per cell. One `add_outputs` call (one
  file write) per pipeline per scan, only when something is new.
- **Agent wins on removal:** `pipeline_update` replaces `outputs`; when a path the watch added is no
  longer in the cell's outputs, it goes into the cell's removed set and is never added again. Added and
  removed sets are saved per pipeline in `<app data>/pipeline-watch/<sha256(floor_key)[..32]>.json`
  (≤ `MAX_OUTPUTS` each per cell, cells not in the file pruned), so a restart doesn't re-add them.
- **Write:** `add_outputs` appends (dedup, never removes, never touches status or anything else) under
  `LOCK`, re-validates, writes atomically, broadcasts. A new file in a cell under review changes its
  fingerprint, so an earlier look can't approve it (STALE), as today.
- UI (`pipe_watch.js`): a small "found in folder" mark on outputs the app added (from the added set;
  display only). Protocol/tool text is S0's.
**Tests** (`pipeline_watch_tests.rs`): a new PNG in a working cell's dir is added; `done`/`todo` cells
untouched; symlinked file, hard-linked file, a dir `checked_dir` refuses → nothing added; temp file
skipped; **young file → skipped, then taken on a later scan with the dir untouched** (no new entry,
same dir mtime); 101st dir and 1,001st candidate wait for the next scan; 501st entry not read;
unchanged non-pending dir not re-read (counter); names already in outputs never opened (counter);
agent's concurrent `pipeline_update` not lost (LOCK); **agent removes an app-added path → not re-added,
also after an app restart (new `App`, same data dir)**; an approved cell whose dir gains a file →
awaiting again. **Mutations:** cache the listing regardless of pending (young-file test red); drop the
10 s settle; drop the dir cap or the candidate budget; follow subdirs; bypass `checked_dir`; skip
`open_plain`; forget the removed set (or keep it in memory only: restart test red); let `add_outputs`
replace the list → each red.

## Slice 3: P28 open folder + P29 report export + the `/api/open` fix (Opus HIGH, S+S+S, ~100 steps)

All three act on the desktop/disk: the new ops are window IPC behind `WindowSeal`, user-clicked.
- **P28** `pipeline_open_folder {pipeline, item, stage}`: ids checked, clean manifest, stage has
  `output_dir`; the dir only from S0's `checked_dir` (real from S0, so S3 runs fully parallel with S2),
  then S0's `shell_safe` (no `\\?\` prefix, no `,` `;` `"`, no control char, no component starting
  with `/`: Explorer splits its command line on commas, so a folder named `out,/select,<x>` could
  retarget it). Then `opener()(&dir)`: real = `Command::new("explorer.exe").arg(dir)`, one argument, no
  `cmd /c`, no `start`, no shell. Refusals all say "can't open that folder". UI (`pipe_export.js`,
  `cell` hook): "Open folder" button, only on click.
- **P29** `pipeline_report {pipeline, item, save: bool}` → `{markdown, path?}`: app-built markdown
  of the item: stages (label, status, check result), outputs (paths), decisions (verdict, time, source
  from app data), per-stage work time from the item's own `started`/`finished` (RFC 3339 only; anything
  else shown as "unknown"), and S5's trail if present. Agent text: newlines and control characters
  folded to one space, then `\`, `` ` ``, `*`, `_`, `[`, `]`, `(`, `)`, `!`, `<`, `>`, `#`, `|`
  escaped everywhere and a leading `-`/`+`/`=`/digit-dot escaped; no links are made from agent text.
  `save: true` writes to `<workspace>/.orchestrator/pipelines/reports/<pid>/<item>.md` (app-built from
  checked ids, never a client path; a device-name `pid`/`item` (`con`, `nul`, `com1`…) refused with
  S0's rule): each component checked for reparse points after `create_dir_all`, canonical inside the
  workspace, target absent or a plain one-link file, temp file + rename, ≤ 1 MB. UI: "Report" →
  in-window preview (textContent), "Copy" (clipboard), "Save to workspace". No native save dialog.
- **`/api/open` fix** (`web.rs` `open_path` 453-489; pre-existing, token route): the editor branch runs
  `cmd /c code -g <path>` (465-468) with a client path, so `&`/`|` in a file name is command injection.
  Fix: never `cmd /c`; resolve `code.cmd` (or `code.exe`) from `PATH` to an absolute file and run it
  directly with `.args(["-g", &target])` (Rust's batch-file argument escaping refuses what it can't
  quote), and fail closed first: any path containing `& | < > ^ % !`, a quote, a control char or a
  newline is refused for the editor branch. The reveal branch (`/select,{path}`) and the plain branch
  go through `shell_safe` (comma rule); a refused path gets "can't open that path". Behaviour for plain
  paths unchanged. Write the repro test first and see it fail on main.
**Tests** (`pipeline_export_tests.rs`; `/api/open` ones beside it with a recorded `Command` builder, never
spawned): opener stub records the exact dir, with no `\\?\`; folder named `out,/select,x`, `a;b`,
`a"b` → refused, stub not called; `{item}` = `con`, junction component, missing dir, a file → refused
(via `checked_dir`); report escapes an injected `[x](http://…)`, `![i](y)`, `<script>`, `| a |`, and a
title with `
===` stays one line; save refuses when `reports/` is a junction or the target is a hard
link; second save overwrites the plain file; `/api/open` editor with `a&calc.txt` → refused, the
built command for a plain path is `code.cmd` + `["-g", path]` with no `cmd`; reveal with a comma path →
refused. Static: `explorer.exe` appears only inside the real `opener` and `open_path`; no `"/c"` in
`web.rs`; no `/api/open` or `openPath(` in `pipe_export.js`. **Mutations:** call the real opener from
tests (static red); drop the comma refusal (red); keep the `\\?\` prefix; take the save path from
args; drop the newline fold or the `(`/`!` escape; put `cmd /c` back or drop the metachar refusal in
`open_path` (injection repro red); drop `shell_safe` on the reveal branch → each red.
**Live:** own instance, hidden desktop: Save report → the file exists with the escaped text; Open
folder is NOT clicked live (it would open Explorer): unit-tested with the stub only, one user click
after release (Q5).

## Slice 4: P4 starter templates + P26 digest line (Opus medium, S+S, ~70 steps)

- **P4** `pipeline_templates.rs`: four generic templates as Rust constants: `short-video`
  (brief → script → voice → visuals → edit → final), `podcast-episode` (outline → record → edit → show
  notes), `blog-post` (outline → draft → images → final), `product-listing` (design → rights check
  (`gate: check`) → listing). Every other stage `gate: "user"`; no roles bound to threads, no
  `root`, `output_dir: "items/{item}/<stage>"`. `pipeline_template {}` → `list()`;
  `{template, pipeline, title}` → `pipeline::create` with `args(..)` (S0's create-only path: an existing
  id is refused, never merged). UI (`pipe_start.js`, `empty` hook + a "New from template" button in
  `page`): name + id field, textContent only.
- **P26** `pipeline_digest_line(ws, since)`: counts only, no agent text: "Pipelines: 2 wait on you ·
  3 approved since the last digest · 1 stalled" (open `pipeline` Needs-you entries of `ws`; decisions of
  `ws` with `at > since`, verdict approved/picked; open stall heads-ups); None when all are 0. `since` =
  the `digest_last` read before `send_digest` resets it (S0 passes it).
**Tests** (`pipeline_start_tests.rs`): every template passes `validate` and `normalize` unchanged;
create twice → second refused, file unchanged; template ids not creatable over an existing file of
another id; gates are user/check only (no `auto`); digest line counts only this workspace (two
workspaces), ignores older decisions, None at zero; an injected stage label never appears. **Mutations:**
a template with `auto`; `create` falling back to `update`; drop the workspace filter → red.
S4 adds the P26 note to `content-pipeline-design.md` §1 ("approved since the last digest" instead of
"finished": the app keeps no finish times).

## Slice 5: P22 role → thread, P23 handoff trail (Opus medium, S+S, ~90 steps)

- **P22** (`pipe_cast.js`): a role chip whose `thread` the server named (this workspace only, as now)
  becomes a button → `openSide(thread)` (existing in-window side pane, where the user types). No new
  send path in this module (Q3).
- **P23** `pipeline_trail.rs`: the app's own record, not the manifest's (it has no history). On each
  scan, per cell, a status change since the last scan appends `{at (app clock), stage, status, agent?}`;
  `agent` kept only if it passes `check_id` (else omitted); no notes, labels or paths. Decisions append
  `{at, stage, verdict, source}` via `pipeline_trail_decision`. First sight of a cell records nothing
  (restart-safe). Stored per pipeline in `<app data>/pipeline-trail/<sha256(floor_key)[..32]>.json`:
  ≤ 30 events per item, items not in the file pruned, ≤ 256 KB (oldest events dropped), written at most
  once per pipeline per scan and only when changed. `pipeline_trail` → `{item: [events]}`.
  `pipeline_trail_prune(ws, &good)` (S0 hook beside `pipeline_stall_prune`) deletes the trail files of
  this workspace's pipelines not in `good` (only names it can rebuild from `floor_key`, inside the
  trail folder). S5 adds the P22 and P23 notes to `content-pipeline-design.md` §1 (no send box; trail
  from the app's record, not the manifest).
- UI (`pipe_trail.js`, S0's `card` hook): "Handoffs" list in the timeline card: "script done by
  writer-1 → voice started by voice-1 · 12m later", "you approved script (window)".
**Tests** (`pipeline_trail_tests.rs`): transitions recorded in order; first look records nothing; an
agent string with spaces/injection is dropped; caps (30/item, 256 KB) hold; two workspaces with the same
pipeline id keep separate trails; a decision appears with its source; a pipeline removed from its
folder → its trail file is deleted on the next scan, another workspace's file untouched; static: no `innerHTML` in
`pipe_trail.js`/`pipe_cast.js`, `pipe_cast.js` has no `ipcCall(`. **Mutations:** key without `ws_key`;
keep the raw agent string; drop the size cap; prune without the workspace filter → red.

## Security notes

- New window-only ops (`pipeline_open_folder`, `pipeline_report`, `pipeline_template`) take
  `WindowSeal`, are not routes, not MCP tools, not `USER_OPS`; open-folder is never a phone op. Tests
  never spawn `explorer.exe` (cfg(test) opener, static test).
- P20: no execution. Only the literal `pass` passes; everything else waits for the user. A check stage
  is weaker than a user gate by design (the agent's verdict); the floor ranking (user > check > auto) and
  P18 are unchanged. Overrides bind to outputs + evidence + result (fingerprint).
- P28 and `/api/open`: one checked absolute path, no `\\?\`, no `,` `;` `"` (Explorer's separators), no
  `cmd /c`; the editor branch refuses shell metacharacters before Rust's own batch-argument escaping.
- P3: polling, bounded per scan (dirs, entries, 1,000 file checks), never recurses, never leaves the
  base (S0's `checked_dir`), reuses the preview's plain-file check, only appends outputs, never re-adds
  what the agent removed; approvals stay bound to fingerprints, so a file an agent drops later can never
  ride on an earlier approval.
- P29/P23/P26: app-built paths from checked ids only; agent text escaped in markdown, dropped from the
  trail and the digest. All new UI text via textContent; no new `innerHTML` (static tests per module).

## Open questions (defaults in force unless the user says otherwise)

1. P20: should the app ever run a check itself (a script)? Default: **no**, agent-reported verdict +
   evidence only. If wanted later: a separate design with an allowlist of commands the user adds in the
   window, run without a shell, as the user, in the workspace, with a timeout and output cap, Opus HIGH.
2. P20: does `warn` block? Default: yes (only `pass` passes; the user overrides a warn in one click).
3. P22: also a "send a note to this role" box on the board? Default: no; open the thread in the side
   pane and type there (one send path).
4. P3: on for every stage with `output_dir`, or opt-in? Default: on (the design's wording), cells in
   working/review/redo only; a per-stage `watch: false` later if anyone asks.
5. P28 live test: needs one user click on a real desktop (Explorer opens). Default: unit-tested with the
   stub only; the user tries it once after release (on Needs you).
6. Where does the shared folder check live? Default: S0 builds `checked_dir` + `shell_safe` with
   their tests (Opus HIGH, reviewed once); S2 and S3 only call them, so round A runs fully parallel.
7. P29: where does Save write? Default: `.orchestrator/pipelines/reports/<pid>/<item>.md` in the
   workspace (no save dialog); a "Save as…" picker later if asked.
8. P26: add the line when nothing else is held (a digest of its own)? Default: no, only on digests that
   go out anyway.
9. Existing pipelines with `gate: "check"` stages whose agents never wrote `pass` (the protocol never
   required it): after S1 they wait for the user, block later stages and un-archive their items.
   Default: fail closed anyway (that is what "check" should mean), with a changelog line, the protocol
   line, a migration test, and one notification per workspace per scan (Needs you still lists each
   cell; the user overrides in one click each, or sets the stage to `auto` in gate settings).

## Flagged (outside this wave)

- `POST /api/open` is still a token route that opens any existing path. S3 removes the command
  injection and the comma retargeting; whether it should become window-only or workspace-limited is a
  separate decision (not in this wave).
