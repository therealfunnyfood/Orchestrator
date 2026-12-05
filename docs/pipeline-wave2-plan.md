# Content pipelines wave 2: build plan (release 0.7.4)

TL;DR: one tiny seam commit (S0) on main, then three parallel slices in their own worktrees. The two
decision items (P16 picks, P18 gate settings) go in ONE slice with Opus HIGH, because they touch the
same guarded code (`pipeline_decide.rs`, `pipeline_app.rs`, `main.rs` IPC, `routes.rs`). P6 (phone)
waits for 0.7.3; what it needs is at the end. Base: main 3058279. Design: docs/content-pipeline-design.md
§1, §3, §4.

## Wave-1 code these build on

- `src/pipeline.rs`: manifest types (`StageState.choices: Vec<Choice>` already parsed and capped at
  `MAX_CHOICES`), `validate`, `update` (the `pipeline_update` MCP tool's write, `src/mcp.rs:1171`),
  `DECISION_WORDS` strip (an agent writing "pick"/"approved" keys is ignored).
- `src/pipeline_decide.rs`: `Decision`, `StageFloor`, `ratchet`/`effective` (gate floor, only
  tightens), `outputs` (fingerprint + hashes from checked handles), `state`, `cells`, `board_json`.
- `src/app/pipeline_app.rs`: `pipeline_floors`, `pipeline_board`, `pipeline_scan` (30 s Needs-you
  scan), `pipeline_decide(&WindowSeal, …)`; IPC arm in `src/main.rs:640`; `("pipeline_decide",
  WindowForNow)` in `src/api/routes.rs:283`.
- `src/web.rs`: `/api/pipelines`, `pipeline_one` (adds `v["app"]` = board state), `pipeline_file`.
- `ui/app.js:3898-4200`: `renderPipelines`, `pipeBoard`, `pipeCell`, `pipeDecide`, `pipePreview`.

## S0: seam commit (do first, on main; Opus medium, S, ~1 h incl. review)

Removes every shared-file collision before builders branch. No behaviour change.
1. UI modules: add `ui/pipe_decide.js`, `ui/pipe_items.js`, `ui/pipe_cast.js` (header comment
   only), each `include_str!` + a `/static/<name>` route in `src/web.rs` next to `app.js`, and a
   `<script>` tag after `app.js` in `ui/index.html`. Extend `mcp.rs`
   `ui_script_does_not_redeclare_the_ipc_global` to scan all four files.
2. Board hooks in `ui/app.js`: `const PIPE_HOOKS = { head: [], cell: [], item: [], page: [] };`
   `pipeBoard`/`pipeCell`/`renderPipelines` call each hook with `(el, ctx)` at the stage header,
   cell, item-name cell and page bar. Slices only push into `PIPE_HOOKS` from their own module.
3. CSS: three comment anchors at the end of `ui/app.css` (`/* pipe: decide */`, `/* pipe: items */`,
   `/* pipe: cast */`) with 3 blank lines between them; each slice adds rules only under its anchor.
4. Server: `src/app/pipeline_view.rs` with `pub fn pipeline_extras(&self, ws, file_id, &Manifest)
   -> Value` returning `{"eta": self.pipeline_eta(..), "cast": self.pipeline_cast(..)}`; stubs
   `pipeline_eta` (in new `src/app/pipeline_eta.rs`) and `pipeline_cast` (new
   `src/app/pipeline_cast.rs`) return `Value::Null`. `web.rs::pipeline_one` sets
   `v["extras"] = app.pipeline_extras(..)` (only for a manifest with no errors, like `app`).
5. `pipeline_scan`: two empty hook calls, `self.pipeline_observe(ws, &id, &m)` as the first line in
   the per-pipeline loop (stub in `pipeline_eta.rs`) and `self.pipeline_notify(ws, &added)` after the
   `need_add` loop (stub in `pipeline_cast.rs`; `added` = refs of entries raised this scan).

As built (branch `pipe-w2`, worktree `orch-pw2`, not main): hooks run through `pipeHook(kind, el, ctx)`;
the `cell` hook is called from `pipeBoard` (ctx `{pid, item, stage, st, cell, app, extras, preview}`),
`head` ctx `{pid, stage, app, extras}`, `item` ctx `{pid, item, m, app, extras, preview}`, `page` gets the
bar with `{pid, one, page, preview}` once the board is built. `extras` = `one.extras` (`{eta, cast}`).
The stubs are `pub(super)`; `added` holds the review refs raised this scan.

After S0, file ownership: Slice 1 owns `pipeline_decide.rs`, `pipeline_app.rs` (except the two S0
hook lines), `main.rs`, `routes.rs`, `mcp.rs` tool text, `ui/pipe_decide.js`. Slice 2 owns
`pipeline_eta.rs`, `store.rs`, `ui/pipe_items.js`. Slice 3 owns `pipeline_cast.rs`, `notify.rs`,
`setreq_app.rs` event list, `ui/pipe_cast.js`. Merge order: 1, 2, 3 (any order works; 1 first so
its HIGH review isn't re-done after a merge).

## Slice 1: decisions: P18 gate settings, then P16 A/B/C picks (Opus HIGH, M-L)

**P18 (commit first, S).** `StageFloor` gains `user: Option<String>` (serde default; the user's own
gate). `effective`: if `user` is set it is the gate (both looser and tighter than the file; the file
can't loosen it, and a file asking for a stricter gate is shown, not obeyed). `ratchet` never
touches `user`. New `App::pipeline_set_gate(&self, _w: &WindowSeal, args)` in `pipeline_app.rs`:
`{pipeline, stage, gate ∈ GATES | null (back to the floor)}`; ids checked, stage must exist in a
manifest with no errors; saves; scan + broadcast (open Needs-you entries of a stage set to auto close
on the scan). IPC arm `"pipeline_gate"` in `main.rs` beside `pipeline_decide`;
`("pipeline_gate", WindowAlways)` in `routes.rs` (never over the API, not even the phone). UI (`pipe_decide.js`, `head` hook): gate menu on
each stage header; loosening to `auto` asks in an in-app modal ("this stage will run without your
review"). Tool text in `mcp.rs:267` already says agents can't loosen; add "the user's gate setting
wins".

**P16 (S-M).** A stage whose item lists `choices` is decided by a pick, not Approve.
- Fingerprint: `pd::outputs` over `outputs ++ choices[].path` plus each choice id in order (stages
  without choices keep today's fingerprint, so 0.7.3 approvals stay valid; an approval on a stage that
  has choices is voided once: fail closed, say so in the release notes).
- `Decision` gains `pick: String` (serde default); verdict `"picked"`; `state` treats it like
  approved; `cells`/`board_json` show the picked id.
- New `App::pipeline_pick(&self, _w: &WindowSeal, args)`: `{pipeline, item, stage, choice,
  fingerprint}`; same checks as `pipeline_decide` (effective gate "user", stage ready, fresh hash,
  `STALE` on mismatch, no `problem` on any output or choice file); choice id must be in the current
  manifest. Records, closes the Needs-you entry, tells the role thread (same-workspace rule as redo)
  or the orchestrator `picked <choice id> for <pipeline>/<item>/<stage>`: ids only, never the
  agent-written label or path, so agent text is never re-sent as the user's words.
- `pipeline_decide` refuses `approve` on a stage with choices ("pick one"); Redo still works.
- IPC arm `"pipeline_pick"` in `main.rs` (spawn_blocking like decide); `("pipeline_pick",
  WindowForNow)` in `routes.rs`. Share the body with decide via a private `fn decide_checked(..)` in
  `pipeline_app.rs` that returns the fresh `Outputs` (no duplicate check code; the phone reuses it).
- UI (`pipe_decide.js`, `cell` hook): cards side by side with the existing previews
  (`pipePreview`), a Pick button each; labels via textContent only.

**Guards and where they are:** seal: `pipeline_set_gate`/`pipeline_pick` take `&WindowSeal` (only
`main.rs` builds it); not in any `web.rs` route, not an MCP tool (`mcp.rs` tool lists), `routes.rs`
rows WindowForNow (`pipeline_pick`) and WindowAlways (`pipeline_gate`); fingerprint check in `decide_checked`; "approve needs no choices" in
`pipeline_decide`; "choice id in manifest" in `pipeline_pick`; `user` gate only written by
`pipeline_set_gate`.
**Tests** (`pipeline_decide_tests.rs`, `pipeline_app_tests.rs`): user gate beats a stricter and a
looser file; `pipeline_update` with gate auto never changes `user`; manifest key `"user"`/`"pick"`
in a stage is ignored; pick with stale fingerprint → STALE and nothing recorded; a choice file
swapped after the board → STALE; pick of an id not in the manifest refused; approve on a choices stage
refused; pick message contains no label text; no `/api` route or MCP tool named `pipeline_pick`/
`pipeline_gate` (extend the existing route/tool-list tests); `ipc_coverage_is_complete` passes.
**Mutations** (builder and reviewer): drop the fingerprint compare in pick; drop the choice-in-manifest
check; let `ratchet` overwrite `user`; let `effective` ignore `user`; drop the choices refusal in
decide; add the label to the agent message. Each must turn a test red.

## Slice 2: items: P24 progress + ETA, P7 timeline card (Opus medium, M)

- Store (`store.rs`): `pipeline_timing: BTreeMap<floor_key, BTreeMap<stage, Vec<f32 secs>>>`, last
  50 per stage, map capped like `MAX_FLOOR_PIPELINES`; plus an in-memory `seen` map
  (`floor_key|item|stage` → status, first-seen-working time).
- `pipeline_eta.rs`: `pipeline_observe` (scan hook; also called after `pipeline_update` via the same
  scan the MCP arm already spawns) records a duration when the app sees working → review/done;
  falls back to the manifest's `started`/`finished` only when the app missed the start; clamps to
  0 s..30 days, drops finished < started (manifest times are agent-written, display only).
  `pipeline_eta` returns per item `{done, total, eta_lo, eta_hi}`: remaining non-skipped stages,
  p25..p75 of each stage's history summed; `null` with "no history yet" under 3 samples; user-review
  time excluded and labelled ("+ your reviews").
- UI (`pipe_items.js`): progress bar + ETA range in the `item` hook; click the item name → timeline
  card (P7): each stage in order with status, agent, started/finished, outputs (open in the existing
  preview), check result + evidence link, the app's decision/pick with time and source, the stage's
  median. All text via textContent. Only the latest decision exists (history = P23, later).
- Tests: median/percentile math, clamps, ignored bad times, cap/trim, observe dedups across scans,
  ETA null under 3 samples. No guard here, so no mutation list; reviewer checks it's display-only.

## Slice 3: cast + notifications: P21 cast view, P27 ready-for-review (Opus medium, S+S)

- `pipeline_cast.rs`: `pipeline_cast` returns per role `{id, label, thread, state: idle|working|
  unknown, item, stage, colour index}`; the thread resolves only if it's a thread of this workspace
  (same rule as redo), its state from the store; current item/stage from cells with status working
  and that role. Colour = stable index from the role id. UI (`pipe_cast.js`, `page` hook): a strip
  above the board; role colour as a left border on board cells.
- P27: new event `("pipeline_review", "Pipeline items ready for your review")` in
  `notify::EVENTS`; add it to the `notify_events` text in `setreq_app.rs:84`. `pipeline_notify`
  sends one batched notice per scan per workspace via `App::notify` ("3 items in shorts wait for
  your review"), so the existing opt-out, digest and busy rules apply; nothing for re-raised entries.
- Tests: cast never resolves a thread from another workspace (mutation: drop the workspace check);
  opted-out event sends nothing (mutation: bypass `notify`'s event filter call); one notice for N
  entries; none when nothing new.

## Phone board (P6, after 0.7.3; not in this wave)

Needs: read-only v1 routes for the list/board/extras and previews by app-assigned ids (reuse
`pipeline_preview::serve`); new signed intent kinds `pipeline_decide` and `pipeline_pick` carrying
pipeline, item, stage, verdict/choice, fingerprint, note, calling slice 1's `decide_checked` with
`source: "phone"`; `routes.rs` rows move from WindowForNow to `V1("0.7.x")` for those two only.
`pipeline_gate` stays window-only. Slice 1 should keep the seal parameter separate from the core so
the phone adds a signed-intent proof type without touching the checks.

## Open questions (none blocking; defaults in force unless the user says otherwise)

1. P18: does the user's gate setting beat a file that asks for a stricter gate? Default: yes, the
   user's setting wins both ways; the board shows "the file asks for X".
2. P16: does a pick also count as approving that stage? Default: yes (one tap, next stage unblocks).
