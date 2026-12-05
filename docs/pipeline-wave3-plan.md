# Content pipelines wave 3: build plan (faster reviewing + board polish)

TL;DR: one small seam commit (S0, Opus HIGH because it touches the redo path, an IPC arm and the
route table) on main, then five parallel slices in their own worktrees. The two decision items (P17
batch review, P19 redo chips) go in ONE slice with Opus HIGH. Everything else is display or app-owned
state with no new decision power (Opus medium). Base: main f9febc2 (0.7.7). Design:
docs/content-pipeline-design.md §1 (P8, P10, P11, P12, P14, P17, P19, P25, P30), §4, §5.

## Wave-1/2 code these build on

- `src/app/pipeline_app.rs`: `pipeline_scan` (81-150; `pipeline_observe` at 87, `pipeline_notify` at
  the end), `decide_checked` (186-220: ids, clean manifest, effective gate "user", `ready`, fresh
  hash, `STALE`), `decide_record` (223-243), `pipeline_decide` (246-285; redo branch 264-270, record
  273), `pipeline_pick` (287-305). Each decision fn takes `&crate::WindowSeal`.
- `src/pipeline_decide.rs`: `Decision` (47-61), `cells` (359), `board_json` (403), `MAX_NOTE` (30).
- `src/app/pipeline_eta.rs`: `pipeline_observe_at` (43-95; in-memory `pipeline_seen` = first time the
  app saw a cell working), `pipeline_eta` (102-163: stage medians, `MIN_RUNS` = 3).
- `src/app/pipeline_view.rs:12`: `pipeline_extras` → `{eta, cast}`; `src/web.rs:533` `pipeline_one`
  sets `v["extras"]`; `src/web.rs:550` `pipeline_file` → `pipeline_preview::serve` (183-196).
- `src/pipeline_preview.rs`: `listed` (92-96), `open` (111-127, the file must be listed by that
  item/stage), `open_plain` (130). `src/api/v1_media.rs:366` `thumb(&Checked)` (JPEG, `THUMB_PX`).
- `src/pipeline.rs`: `Item` (97-107), `DECISION_WORDS` (39). `src/store.rs:255-265` pipeline state.
- IPC: `src/main.rs:784-789` (`pipeline_ipc` arms), `src/api/routes.rs:308-327` rows, 396-399 the
  never-a-route list. Seal/tool-list tests: `src/mcp.rs:1807-1831`; UI global test `src/mcp.rs:1711`.
- UI: `ui/app.js:4390` `PIPE_HOOKS`/`pipeHook`; `renderPipelines` 4405; `pipeBoard` 4470 (hooks at
  4481/4489/4494); `pipeCell` 4510; `pipeDecide` 4558 (the only `ipcCall("pipeline_decide"` at
  4568; redo form 4574-4591); `pipePreview` 4611. Modules `ui/pipe_{decide,items,cast}.js`
  (`src/web.rs:26-28`, 91-93; `ui/index.html:131-133`); CSS anchors `ui/app.css:812/823/837`.

## S0: seam commit (do first, on main; Opus HIGH, S, ~1.5 h incl. review)

No behaviour change except `size=thumb` (one tested read path). Removes every shared-file collision.
1. UI modules: `ui/pipe_review.js` (Slice 1), `ui/pipe_compare.js` (Slice 2), `ui/pipe_board.js`
   (Slice 3), `ui/pipe_status.js` (Slice 4), `ui/pipe_sheet.js` (Slice 5), header comment only;
   `include_str!` + `/static/` route in `web.rs` beside 26-28/91-93; `<script>` tags after
   `ui/index.html:133`; add all five to the `mcp.rs:1711` file list. CSS anchors after
   `ui/app.css:837`: `/* pipe: review */`, `/* pipe: compare */`, `/* pipe: board */`,
   `/* pipe: status */`, `/* pipe: sheet */`, with 3 blank lines between each two (no rule
   shares a line with another slice's, so parallel merges don't conflict).
2. `ui/app.js`: (a) one send site per decision op, both returning a Promise (no toast/render):
   `pipeSend(pid, item, stage, verdict, fingerprint, note)` (the body of `send`'s `ipcCall`;
   `pipeDecide` calls it) and `pipePick(pid, item, stage, choice, fingerprint)` (moved out of the
   inline click handler at `ui/pipe_decide.js:76`, which now calls it). Test (in `mcp.rs` beside
   1711, over all `ui/*.js`): exactly one `ipcCall("pipeline_decide"` and exactly one
   `ipcCall("pipeline_pick"`, both in `app.js`. Mutation: a second `ipcCall("pipeline_pick"` in
   `pipe_decide.js` (and the same for decide) → red. (b) Redo hook:
   `PIPE_HOOKS.redo = []`, called in the redo form with `(form, note, {pid, item, stage})` after the
   textarea is built. (c) `pipeBoard`: `tr.dataset.item = it.id`; each cell `td.dataset.stage`,
   `td.dataset.st` = the status `pipeCell` displays (after the app's review state). (d) CSS contract
   (in a comment by `PIPE_HOOKS`): `.pipe-filtered` (P8 hides a row), `.pipe-archived` (P30 row),
   `.pipe-show-archived` on `.pipe-wrap` shows archived rows; rules live under the board anchor.
3. Thumbnails: `pipeline_file` reads `size`; `serve(.., thumb: bool)`: `Kind::Image && thumb` →
   `v1_media::thumb(&c)` on the handle `open` returned (any error → the same `refused()`); other kinds
   ignore it. Tests in `pipeline_preview_tests.rs`: thumb of a listed PNG is a JPEG; thumb of an
   unlisted / `..` / junction / app-dir path is the same 404 as full size. Mutation: build the thumb
   from `open_plain` without the `listed` check → red.
4. Server stubs (all `pub(super)`, empty bodies), `mod` lines in `src/app.rs:42-46`:
   - `src/app/pipeline_queue.rs`: `pipeline_queue(&self, ws) -> Value` (`{items: []}`); route
     `GET /api/pipeline-queue` in `web.rs` beside 120 (not under `/api/pipelines/` so it can't shadow
     a pipeline id), window workspace only, spawn_blocking like `pipeline_one`.
   - `src/app/pipeline_takes.rs`: `pipeline_take(&self, ws, pid, item, stage, root: Option<&str>,
     outputs: &[String])` (returns `()`), `pipeline_takes_tidy(self: &Arc<Self>)` (returns `()`),
     `pipeline_takes(&self, ws, pid, m) -> Value` (Null), `serve_take(..) -> Response` (404); route
     `GET /api/pipelines/{id}/take` beside 121. `Checked` (pipeline_app.rs) gains
     `root: Option<String>`. The redo branch runs, in this order: (1) `self.pipeline_take(..)` as
     the first line of the `if verdict == "redo"` block (`pipeline_app.rs:264`), so a fast agent
     can't rewrite the outputs first: bounded (≤ 50 MB copied, no eviction, no pruning, no directory
     walk) and best-effort (returns `()`, any failure keeps no take, the redo goes on unchanged);
     (2) the note is sent (unchanged); (3) `decide_record` (unchanged); (4)
     `self.pipeline_takes_tidy()` last, which only starts a background thread (a no-op while one
     still runs) and returns at once. Nothing unbounded runs before the send or the IPC reply.
   - `src/app/pipe_sheet_tests.rs`: an empty test module (`#[cfg(test)] mod pipe_sheet_tests;` in
     `src/app.rs`) owned by Slice 5 for its static UI tests.
   - `src/app/pipeline_status.rs`: `pipeline_stall_scan(&self, ws, id, &m)` (call after
     `pipeline_observe`, line 87), `pipeline_stall_prune(&self, ws, &good)` (after the loop),
     `pipeline_status(&self, ws, id, &m) -> Value` (Null), and
     `pub fn pipeline_archive(self: &Arc<Self>, _w: &crate::WindowSeal, args) -> Result<Value, String>`
     (Err "not built yet"). IPC arm `"pipeline_archive"` in `main.rs` after 789 via `pipeline_ipc`;
     `("pipeline_archive", WindowForNow)` in `routes.rs` after 327. Add `pipeline_archive` to the
     `mcp.rs:1807` never-a-tool list and a seal assertion (1815-1831) that reads
     `src/app/pipeline_status.rs` (not only `pipeline_app.rs`) and the `main.rs` arm
     (`app.pipeline_archive(&WindowSeal(()), `). Mutations: drop `_w: &crate::WindowSeal` from
     the signature; drop the `routes.rs` row (`ipc_coverage_is_complete` red); call it from an
     `/api` route → each red.
   - `pipeline_extras` → `{eta, cast, takes: pipeline_takes(..), status: pipeline_status(..)}`.

After S0, file ownership (no file in two slices): Slice 1 `pipeline_queue.rs` (+`_tests.rs`),
`ui/pipe_review.js`. Slice 2 `pipeline_takes.rs` (+tests), `ui/pipe_compare.js`. Slice 3
`pipeline.rs`, `pipeline_preview.rs` (`listed` only), `pipeline_tests.rs`, `pipeline_preview_tests.rs`,
`docs/content-pipeline-protocol.md`, `mcp.rs` tool text (`pipeline_tools`, 271), `ui/pipe_board.js`.
Slice 4 `pipeline_status.rs` (+tests), `store.rs`, `ui/pipe_status.js`. Slice 5 `ui/pipe_sheet.js`
and `src/app/pipe_sheet_tests.rs`. Each adds CSS only under its anchor. Nobody else edits `app.js`, `pipe_decide.js`,
`pipeline_app.rs`, `main.rs`, `routes.rs`, `web.rs`. Merge order: 1 first (HIGH review not redone),
then 2-5 in any order.

## Slice 1: decisions: P17 batch review, P19 redo chips (Opus HIGH, S+S, ~90 steps)

**No new decision op.** Batch review approves, redoes and picks only through S0's `pipeSend` →
`pipeline_decide` and `pipePick` → `pipeline_pick`: same seal, same fingerprint check, same STALE.
The queue endpoint is read-only.
- `pipeline_queue(ws)`: for each clean pipeline of `ws` (`pipeline::list`), `pd::cells(.., recheck:
  false)` with state `awaiting` → `{pipeline, item, stage, fingerprint, problem, outputs, choices:
  [{id, label, path}], waiting_since}` (from the open Needs-you entry's created time, same ref as the
  scan; oldest first). Labels/titles are agent text: shown with textContent only.
- UI (`pipe_review.js`): a "Review all (n)" button in the `page` hook bar; an in-window full-screen
  overlay (a DOM layer, never a new OS window) with the outputs via `pipePreview` and the cell's
  `problem`. Keys: `A` approve, `R` redo (note form + chips), `→`/`N` next, `←`/`P` back, `1-9` pick,
  `Esc` close. Guards: keys ignored while focus is in an input/textarea, and on `e.repeat`; one call in
  flight; `A`/pick are disabled until EVERY output (and choice file) of the entry has loaded
  (`load`/`loadedmetadata`/text fetched; a refused file keeps them off): you approve what you saw; after each call the queue reloads, and an entry whose fingerprint changed
  shows "changed, review again" and needs a fresh look. Problem or choices → no `A`.
- P19 (`PIPE_HOOKS.redo`, same module): built-in chips `PIPE_REDO_CHIPS` ("Too long", "Too short",
  "Wrong tone", "Off brief", "Factual error", "Audio levels", "Pacing", "Image quality"); a click
  appends `"<chip>; "` to the note, plus free text; the note still must be non-empty and ≤
  `MAX_NOTE`. Chips are app constants only, never manifest/agent text (they become the user's words).

**Guards and where:** seal + fingerprint in `pipeline_decide`/`pipeline_pick` (unchanged); one
send site each (`pipeSend`, `pipePick`; S0's test); queue route GET only and window workspace only.
**Tests** (`pipeline_queue_tests.rs`): queue lists only awaiting cells of the given workspace (two
workspaces with the same pipeline id); a stage the user set to `auto` (P18) is not listed; a manifest
with errors is skipped; a choices stage carries choice ids, an output with a problem carries it.
Static (include_str! of `ui/*.js`, `web.rs`): `pipe_review.js` calls only `pipeSend`/`pipePick`
(no `ipcCall(` at all); `pipe_review.js` has no `innerHTML`, no `method:` (no POST/PUT) and no `/api/` path but
`pipeline-queue` and the file URL from `pipePreview`; `PIPE_REDO_CHIPS` is a literal (not read from
`one`/`m`); `/api/pipeline-queue` is registered with `get(` only. Live: in own instance (scratch
`ORCH_HOME`, fake CLI, hidden), approve three queued stages by keys, confirm the decisions record
`source: "window"` and a STALE after swapping one output file.
**Mutations:** queue without the workspace filter; queue ignoring the effective gate; an
`ipcCall("pipeline_decide"` or `ipcCall("pipeline_pick"` in `pipe_review.js`; chips taken from the
manifest; `fetch(.., {method: "POST"` in `pipe_review.js`; register the queue route with
`get(..).post(..)` or `any(`; one `el.innerHTML = label` in `pipe_review.js`. Each must turn a test red.

## Slice 2: previews: P12 compare with previous take (Opus medium, M, ~75 steps)

- **Takes store** (`pipeline_takes.rs`): on a redo, before the note is sent (S0 hook),
  `pipeline_take` copies the stage's image (≤ `IMAGE_MAX`) and text (≤ `TEXT_MAX`) outputs, each
  opened with `pipeline_preview::open_plain` and read from that handle, into
  `<app data>/pipeline-takes/<sha256(ws_key|pid|item|stage)[..32]>/` as `0.<ext>`, `1.<ext>`… plus
  `take.json {paths, exts, sha256: [per file], at}`. The SHA-256 of each file is computed from the
  bytes read off the source handle while copying, and the copy is re-read and must match it (else
  that take is dropped: no half take). It is never compared with the stage's decision fingerprint,
  which also covers audio/video the take doesn't keep. ≤ 50 MB per take (stop and keep no take past
  it). Best-effort: any failure keeps no take and never fails the redo. Audio and video are not kept
  (Q2); a stage with only those gets no take. One previous take per cell (the new one replaces the
  cell's old folder, an O(1) step).
- **Tidy** (`pipeline_takes_tidy`, after `decide_record`, background thread, one at a time): whole
  folder ≤ 1 GB (oldest evicted), takes older than 90 days or of pipelines no longer in their file
  pruned. Never on the redo path before the send.
- `pipeline_takes(ws, pid, m)` → `{"item/stage": {paths, at}}` for cells that have a take.
- `serve_take` (`GET /api/pipelines/{id}/take?item&stage&path`): ids via `check_id`; `path` must be in
  `take.json.paths`; the file name is rebuilt from the index (never a client path); opened with
  checks on the handle (regular, no reparse point, one link, final path `within` the takes folder);
  the bytes read from that handle must match the stored `sha256` for that file, every time it is
  served, else the same 404 (a take changed on disk is never shown); type from the stored ext through
  the same `kind_of` + headers as `serve` (`nosniff`, no HTML/SVG).
- UI (`pipe_compare.js`, `cell` hook): "Compare with previous take" when `extras.takes` has the cell;
  in the board's preview box: images side by side (previous | now); text as a line diff (LCS in JS,
  ≤ 2,000 lines a side, else side by side), every line via textContent. Display only: no Approve.
**Tests** (`pipeline_takes_tests.rs`): a redo keeps a take and `extras.takes` lists it; the take holds
the bytes from before the redo even when the outputs are rewritten right after the call; a mixed
image + audio stage keeps a take of the image (and the text) and lists the audio as not kept; a copy
whose bytes differ from the per-file SHA-256 is dropped; a 1 GB-full folder doesn't delay the redo
(tidy runs after `decide_record`, the take step does no eviction); a take over 50 MB is not kept and the redo is still
recorded; an output that is a junction/hard link/outside the workspace is not copied; `serve_take`
refuses a path not in `take.json`, `..`, another cell's id, a takes file replaced by a junction, and a
takes file whose bytes were edited after writing (same 404); two workspaces with the same pipeline id
never see each other's take (folder key includes `ws_key`); cap eviction; approve keeps no take.
**Mutations:** drop the per-file SHA-256 check on copy; compare the copies with the stage
fingerprint (the mixed-stage test goes red); move eviction into `pipeline_take`; drop the per-serve
SHA-256 recheck; serve by client path;
drop `within`; key the folder without `ws_key`; copy without `open_plain`.
**Live** (own instance: `target\debug\orchestrator.exe`, scratch `ORCH_HOME`, fake CLI, hidden
desktop): a stage with a PNG + MP3 + TXT, Redo, rewrite the PNG and TXT; Compare shows the old and
new image and a text diff; edit a takes file on disk → the take preview is refused.

## Slice 5: previews: P14 contact sheet (Opus medium, S, ~35 steps)

- UI only (`pipe_sheet.js`, `cell` hook): a stage cell with ≥ 4 image outputs gets "Contact sheet
  (n)": in the board's preview box, a grid of S0's `size=thumb` images (`loading="lazy"`, labels via
  textContent), click → lightbox with the full image, `←`/`→`/`Esc` (keys only while the lightbox is
  open). Display only: no Approve in the sheet. Every URL is built by the same rule as `pipePreview`
  (pipeline/item/stage/listed path), never another path.
**Tests** (`src/app/pipe_sheet_tests.rs`, S0's stub; `include_str!("../../ui/pipe_sheet.js")`):
static: `pipe_sheet.js` has no `innerHTML`, no `ipcCall(`, no `/api/` path but the
`pipelines/{id}/file` one. **Mutations:** an `innerHTML` in `pipe_sheet.js`; a `fetch` of another
`/api/` path → red. Live: in own instance, a 12-image stage shows 12 thumbs.

## Slice 3: board: P8 filters/search, P10 bottleneck strip, P11 cover thumbnail (Opus medium, S+S+S, ~80 steps)

- **P11 schema** (`pipeline.rs`): `Item.cover: Option<String>` (serde default). Valid only if it's a
  plain path that one of the item's stages lists (`listed`, now `pub(crate)` in
  `pipeline_preview.rs`); otherwise moved to `ignored` with a reason (never an error, so a bad cover
  can't take the board down). Protocol doc + `pipeline_tools` text: "cover: one of the item's listed
  files". No new preview rule: the cover is fetched through `pipeline_file` with the stage that lists
  it and `size=thumb`.
- UI (`pipe_board.js`): `item` hook: a 48 px thumb of the cover, else the first image output in stage
  order (`loading="lazy"`, `onerror` → removed). `page` hook: filter bar (title/id search, status,
  stage, role, "waiting on me"); state kept per `ws|pid` across live refreshes; applies
  `.pipe-filtered` to `tr[data-item]` by the S0 data attributes; any search text also adds
  `.pipe-show-archived` so archived items stay findable (P30). `head` hook (P10): per stage
  "n working · n wait on you · usual work 12m" from `app.cells` and
  `extras.eta.stages[id].median` (that median is agent work time, not wait time, so it is labelled
  "usual work"; the app keeps no review-wait history yet, Q8), not counting the rows in `extras.status.archived` (null until Slice 4 merges: count all); the column
  with most items waiting on you gets a mark.
**Tests** (`pipeline_tests.rs`, `pipeline_preview_tests.rs`): cover listed → kept; unlisted,
`..`, absolute, ADS, another item's file → ignored with a reason, board still ok; a cover is served
only through its stage (`open` with a stage that doesn't list it → 404). Static: `pipe_board.js` has no
`innerHTML`, no `ipcCall`. **Mutations:** accept any plain path as cover; skip the "listed by this
item" check; serve the cover without a stage; one `innerHTML` (an item title) in `pipe_board.js`.

## Slice 4: status: P25 stalled-stage heads-up, P30 archive finished items (Opus medium, S+S, ~90 steps)

- **P25** (`pipeline_stall_scan`): a cell `working` since the app's own first sighting
  (`pipeline_seen`, never the manifest's agent-written `started`) for more than 3× the stage median
  with ≥ `MIN_RUNS` runs raises a Needs-you `heads_up` in `ws`: ref `pipeline-stall:<pid>/<item>/<stage>`,
  title and text from checked ids and app numbers only ("pid/item/stage has been working 2h; it
  usually takes 25m"), `pipeline: {pipeline, item, stage, since}`. Closed by the app when the cell
  leaves `working`; not re-raised for the same `since` once the user dismisses it; ≤ 20 open per
  workspace. `pipeline_stall_prune` closes entries of pipelines not in `good`. Every lookup filters
  `kind`, ref prefix and `same_path(&n.workspace, ws)`. No notification, no message to any agent.
- **P30**: `store.rs` `pipeline_archived: BTreeMap<String, BTreeSet<String>>` (key `floor_key`,
  ≤ `MAX_FLOOR_PIPELINES`, ≤ `MAX_ITEMS` each, serde default). `pipeline_archive(&WindowSeal,
  {pipeline, items: [ids], archived: bool})`: ids checked, manifest clean; archiving refuses any item
  not finished (every stage `done`/`skipped` in the file AND every user-gated stage `approved`/picked
  per `pd::cells`); un-archiving always allowed. `pipeline_status` → `{stalled: ["item/stage"],
  archived: [ids archived AND still finished], finished: [ids]}`: an archived item that is no longer
  finished shows on the board again. A manifest key `archived` is just ignored extra.
- UI (`pipe_status.js`): `cell` hook: "⏳ stalled" badge; `item` hook: Archive / Unarchive on finished
  items; `page` hook: "Archive finished (n)" and "n archived · show"; rows in `archived` get
  `.pipe-archived`.
**Tests** (`pipeline_status_tests.rs`): stall raised past 3× with 3 runs, not with 2, not at 2.9×;
closed when done; dismissed not re-raised for the same `since`; cap 20; two workspaces with the same
pipeline id: a stall in A never raises, updates or closes B's entry; a stage label with injection text
never appears in the entry. Archive refuses an awaiting/working item; archived then reopened by the
agent → not in `archived`; stale/unknown ids refused; caps; old state without the field loads;
`pipeline_archive` is not an MCP tool and needs the seal (S0's test). **Mutations:** drop
`same_path` in scan or prune; use `started` from the manifest; drop `MIN_RUNS`; use the label in the
title; drop the finished check in archive; drop "still finished" in `pipeline_status`; drop the
20-open cap (the cap test goes red); skip the item-id-in-manifest check in `pipeline_archive` (the
stale/unknown-id test goes red).
**Live** (own instance, scratch `ORCH_HOME`, fake CLI, hidden desktop): seed 3 runs of a stage, leave
a cell working past 3× → one heads-up in that workspace only (a second scratch workspace sees none);
set it done → closed. Archive a finished item → hidden, found by search; set a stage back to working
in the file → it shows again; archiving an awaiting item is refused.

## Security notes

- Approve/redo/pick stay window-IPC (`WindowSeal`) or signed intent only. P17 adds keys, not a path:
  one UI send site per op (`pipeSend`, `pipePick`), the same fingerprint check, keys ignored on
  repeat and in text fields, approve disabled until every output was shown. No HTTP route or MCP tool can decide; the queue is GET only.
- P19 chips and every redo note are the user's words: chips are app constants plus the user's free
  text, never manifest strings (agent text must never be re-sent as the user's).
- Previews (P11 cover, P12 takes, P14 sheet) open only checked files: manifest paths through
  `pipeline_preview::open` (listed by that item/stage, plain path, inside the workspace/root, checked
  handle, not the app's dirs); takes only by app-built names inside the takes folder, checked on the
  handle and against the SHA-256 stored at copy time on every serve; takes are copied before the redo
  note reaches the agent; thumbnails made from the same checked handle. Same 404 for every refusal.
- Takes threat boundary: trusted = the bytes the app read from the checked handle at redo time and
  the per-file SHA-256s in `take.json` (app data); untrusted = the workspace files (an agent can
  rewrite them any time) and anything on disk in the takes folder (re-hashed on every serve).
- P25/P30 state is per workspace (`ws_key`/`same_path`); a heads-up carries ids and app numbers, never
  agent text, and nothing reaches an agent. Archive can't hide work waiting for review (finished
  items only, auto-unhidden when they change); Needs you is unaffected.
- All manifest text in new UI via textContent; no new `innerHTML` (static tests per module).

## Open questions (none blocking; defaults in force unless the user says otherwise)

1. P17: batch queue across all workspaces or only the open one? Default: the open workspace (other
   workspaces' reviews already show in Needs you with "Open … to review").
2. P12: keep previous takes of audio/video too (large)? Default: no, images and text only; compare
   says "previous take of audio/video isn't kept".
3. P12: how many takes per stage? Default: one (the one before the last redo), 1 GB cap, 90 days.
4. P19: let the user edit the chip list? Default: no; built-in chips plus free text (as the design
   spec says); a settings editor later if asked.
5. P25: also notify (toast/phone) on a stall? Default: Needs-you heads-up only, no notification.
6. P30: auto-archive items finished for N days? Default: manual only ("Archive finished (n)").
7. P11: cache thumbnails on the server? Default: no; lazy-loaded, revisit if a 500-item board is slow.
8. P10: show real review-wait time per stage? Default: not in this wave (it needs the open Needs-you
   entries' ages in `pipeline_status`, Slice 4's file); the strip says "usual work". Add later if asked.
