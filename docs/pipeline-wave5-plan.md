# Content pipelines wave 5: build plan (P6 phone board + signed approve/redo/pick)

TL;DR: one seam commit (S0, **Opus HIGH**: the decision core takes a proof instead of the window
seal and any workspace instead of the window's, two new intent kinds and their labels, the pure
`cell_etag` recipe) on main, then three slices: **S1** read-only board over API v1 (Opus medium,
redaction tests), **S2** the two signed intent routes (**Opus HIGH**), **S3** window wording,
API docs and the companion contract (Sonnet medium). S1 and S2 run in parallel after S0; S3 last.
Base: main 6dafe27 (0.7.9). Design: docs/content-pipeline-design.md §1 (P6), §4; the wave-2 plan's
"Phone board" note; docs/api-design.md §1.2, §1.4, §1.6, §1.7, §3.4–§3.9.

**What the phone gets:** the board read-only (list, grid, cell states, output previews) with
`read`; Approve, Redo and Pick on a cell **only** through two new signed intent kinds, behind the
workspace's `decide` grant **and** its Phone decisions switch (both checked before the signature,
as today, steps 6–7 of §1.6). Nothing else of the pipeline is ever a phone op: gates (P18), check
overrides (P20, Q2), archive, templates, report, open folder stay in the window.

## Code these build on (main 6dafe27)

- `src/app/pipeline_app.rs`: `decide_checked` (202-241; takes the workspace from
  `self.workspace()` at 204, the **window's** workspace: the phone needs the route's), `decide_record`
  (244-266), `pipeline_decide` (271-319; `source: "window"` at 306), `pipeline_pick` (323-343;
  `source` at 337), `load_clean` (346), `Checked` (350+), `STALE` (24).
- `src/pipeline_decide.rs`: `Decision` (47-60; `source` comment at 58), `Outputs` (187-197, fingerprint
  recipe in `outputs` 265-300, choices/evidence mixed in by `stage_outputs`/`review_outputs` 302-360),
  `check_passed` (365), `ready` (384), `state` (390), `Cell` (401-421), `cells` (424-474), `board_json`
  (476-490).
- `src/api/intents.rs`: `KINDS` (13-32), `intent_string` (85), the `*_parts` fns (105-200).
  `src/api/clients.rs:34` `LABELS`. `docs/api-vectors.json` (one vector file, §1.4).
- `src/api/v1_intents.rs`: `ICtx::ws(scope, switch)` (59-68: grant, then the Phone decisions
  switch via `phone_decide_on`), `verify` (106-130), `consume` (132-137, returns `By::Client`),
  `dispatch` (184-224), `decide` (236-251, the model to copy). `src/app/v1_intents_app.rs:54`
  `phone_decide_on`.
- `src/api/auth.rs`: `ClientProof` (30-37), `ProofKind::Intent` (62-64), `CHAT_KINDS` (49).
  `src/api/mod.rs:65-77` `By {Window, Client}`, `By::via()` ("window" / "phone:<fp>").
- `src/api/routes.rs`: v1 table (`r`, `intent`, `both`, `s3` rows; queue rows 160-170), IPC rows
  `pipeline_decide` 310 and `pipeline_pick` 324 (`WindowForNow`), `pipeline_gate` 327
  (`WindowAlways`), never-a-route list ~401-406.
- `src/api/v1_routes.rs`: GET `dispatch` (10-45), `rev_of`/`tagged` (48-60: ETag over the
  **redacted** body, `taint::mark`). `src/api/taint.rs:15` `TAINTED_FIELDS`, `mark` (86).
  `src/api/v1_media.rs`: `serve_range` (314), `thumb` (366), `served_dirs` (385).
  `src/web.rs:599` the window's pipeline file serving (`pipeline_preview`'s checks).
- `src/app/needs_app.rs:585` and `:861`: a `pipeline` Needs-you entry can't be closed by a Needs-you
  action (window or phone): it's decided on the board. Stays so.
- `ui/app.js`: Phone decisions help text 5061; settings/spend switches 5064-5078; the grant grid
  `grantGrid` 5126-5175 ("All workspaces" row 5133, its sub-text 5151, "All permissions" 5152-5170).

## Permission gates (every one the user must turn on; all off by default)

For a phone to **see** the board:
1. **Pair the phone** (Settings → API clients → pair by QR; the native Allow with the typed
   fingerprint, §1.3/§1.3.1). Gives it a `read_key` and a `sign_key`.
2. **Tick `read`** for the workspace (or the All workspaces row). `status` alone shows no board.

For a phone to **Approve / Redo / Pick**, additionally:
3. **Tick `decide`** for that workspace (or All workspaces).
4. **Turn on "Phone decisions"** in that workspace's Settings → Phone (window only; any client with
   `stop` can turn it off). Without it every pipeline intent answers `403 decisions_off`.
5. Nothing else: no new switch (Q1). The stage must still be one **you** review: gate `user` (or a
   `check` that failed, which stays window-only by default, Q2). An `auto` stage has nothing to approve.

What "all" leaves out (S3 writes these texts; exact wording below):
- **"All workspaces" row** (grant grid, `app.js:5151` sub-text, appended): "Ticking decide here
  doesn't let the phone approve pipeline stages by itself: each workspace's Phone decisions switch
  must be on too, and a workspace you add later starts with it off."
- **"All permissions" button** (title and the confirm box): "Ticks every box this client can have.
  It never gives the phone: stage gates, overriding a failed check, archiving items, templates,
  reports or opening folders (those stay in this window), and chat on the All workspaces row. The
  Phone decisions switches are offered below, one confirm for all; untick any you don't want."
- **Phone decisions help text** (`app.js:5061`), new: "Off by default. Your phone can chat as you,
  answer agents' questions and permission prompts, resolve threads, and approve, redo or pick
  pipeline stages that wait for you here. Each action is signed by the phone you paired under API
  clients. Stage gates and check overrides stay in this window. Only this window turns it on; any
  paired client with stop can turn it off."

## Protocol delta (S3 copies this into docs/api-design.md as §3.10; the companion's developers follow it)

Generic: "a paired phone companion app". All routes under `/api/v1`, signed as in §1.5 (reads) and
§1.6 (intents). Every body type `deny_unknown_fields`.

**Reads** (request auth, scope `read` on `{ws}`; status-only clients get `403`):

| Route | Returns |
|---|---|
| `GET /workspaces/{ws}/pipelines` | `{pipelines: [{id, title, items, waiting, problems, rev}]}`; a file with errors shows only `id` and `problems` (a count) |
| `GET /workspaces/{ws}/pipelines/{pid}` (ETag = `rev`) | `{id, title, stages:[{id, label, gate, needs, kind_hint}], items:[{id, title, stages:{<stage>:{status, outputs:[{n, name, kind, sha256, size}], choices:[{id, label, files:[{n, name, kind, sha256}]}], check:{result, evidence?}}}}], cells:{"<item>/<stage>": {kind, state, fingerprint, etag, problem, evidence_problem, blocked_by, decided:{verdict, at, source, pick?}}}, extras:{eta, status, trail}, rev, tainted:[…]}` |
| `GET /workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/files/{slot}?size=thumb\|full` | the file; `slot` is `o<n>` (output n), `c<choice>.<n>` (a choice's file n), or `e` (check evidence); `Range` as §3.5 attachments |

- `name` is the workspace-relative path's **last component only**; no `root`, no `output_dir`, no
  absolute or PC path anywhere (the 0.7.3 "no PC paths" rule). Files are served only by these
  app-assigned slots, through the window preview's checks (plain file, one link, no reparse point,
  not in the app's dirs, ≤ 200 MB, type from the checked extension, `nosniff`, no HTML/SVG inline).
- Agent-written text (`title`, `label`, choice `label`, item `title`, `check.result` if not one of
  `pass|fail|warn`, trail `agent`) is passed through `vault::redact` **when sent** and listed in
  `tainted`. The user's decision notes are not sent (only verdict, time, source, pick id). Previous
  takes and `cast` (thread names) are not in v1 in this wave (Q5).
- `rev` = 16 hex of SHA-256 over the redacted body (`tagged`), so `If-None-Match` → 304.
- **Event** `pipeline_changed {ws, id}` on the stream to clients with `read` on `ws` (none for
  status-only); the phone then refetches the board.

**`fingerprint`** (already the window's, now documented): SHA-256 hex over `outputs:<count>\n`, then
per output `<path>\0<"sha256:"+hex | problem text>\n`, then for choices and check evidence the outer
hash described in `pipeline_decide.rs` 302-360 (S3 writes the exact bytes and S2 adds vectors). The
phone **recomputes it** from the `sha256` values it shows and refuses to sign on a mismatch; for files
it downloaded in full it also checks each `sha256` against the bytes (Q4).

**`etag`** (new, per reviewable cell): SHA-256 hex over
`"orch/v1 pipeline-cell\0" ‖ lp(pid) ‖ lp(item) ‖ lp(stage) ‖ lp(status) ‖ lp(gate) ‖ lp(kind) ‖
lp(state) ‖ lp(fingerprint) ‖ lp(decided_verdict or "") ‖ lp(decided_at as decimal ms or "")`.
Every field is one the board shows, so the phone recomputes it too. It changes when the stage's
status, gate or outputs change, or when anyone decides the cell: an intent signed over an older view
gets `409 stale_view` (nothing runs, nonce not used up, not counted toward `suspect`).

**Intents** (scope `decide` on `{ws}` + Phone decisions on; check order exactly §1.6 steps 1–12):

| Route | `kind` | Body | Signed after `label ‖ lp(install_id) ‖ lp(client) ‖ lp(ws)` |
|---|---|---|---|
| `POST /workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/decision` | `pipeline_decide` | `{verdict: "approve"\|"redo", fingerprint, etag, note?}` | `lp(pid) lp(item) lp(stage) lp(verdict) lp(fingerprint) lp(etag) lp(sha256hex(note))` |
| `POST …/stages/{stage}/pick` | `pipeline_pick` | `{choice, fingerprint, etag}` | `lp(pid) lp(item) lp(stage) lp(choice) lp(fingerprint) lp(etag)` |

Labels `orch/v1 pipeline-decide\0`, `orch/v1 pipeline-pick\0`; both end `lp(ts) lp(nonce)`. Answers:
`200 {state, fingerprint, etag}` (the new etag); `400 bad_request` (verdict, empty redo note, note >
2,000 chars, bad id); `403 decisions_off`; `403 window_only` (an override of a failed check, Q2; an
`auto` stage; a manifest with errors); `404` (no such pipeline/item/stage/choice, same bytes for
each); `409 stale_view` (fingerprint or etag); `409 not_waiting` (stage not ready, or a passed check);
`409 has_choices` (approve on a stage with choices) / `409 no_choices`; `422 cant_approve` (an output
that isn't a plain file under the cap; redo is still allowed). Replays: nonce once per `sign_key`,
120 s window, start + 1 s, as §1.7; a same-nonce retry with the same body gets the stored reply.
The phone asks Face ID for approve, redo and pick alike (§1.6 "Face ID covers reject as well").

A phone decision is **the user's** (like the window): the Needs-you entry closes `by: "user"`, the
decision's `source` is `phone:<fp>`, the board and the trail say "from <client name>", the redo note
reaches the role's thread as the user's words prefixed "Redo p/i/s (from <client name>): ".

## S0: seam commit (on main first; **Opus HIGH**: proof plumbing + labels; M, ~70 steps)

No behaviour change for the window. Removes every shared-file collision.
1. **Decision core takes a proof and a workspace** (`pipeline_app.rs`):
   - `decide_checked(&self, ws: &str, args, clean)` (202): `ws` from the caller, never
     `self.workspace()` inside. Window callers pass `self.workspace()`.
   - `pub(crate) fn pipeline_decide_by(self: &Arc<Self>, by: &crate::api::By, ws: &str, args) ->
     Result<Value, String>` and `pipeline_pick_by(…)` hold today's bodies (271-343); `source` =
     `by.via()`. They **refuse any `By::Client` whose proof isn't `ProofKind::Intent`** (one helper
     `fn signed_by_user(by) -> bool`: Window or Intent only) → Err "window_only". The existing
     `pipeline_decide(&WindowSeal, args)` / `pipeline_pick` become one-line wrappers building
     `By::Window` with `self.workspace()` (signatures unchanged, so the seal tests at
     `mcp.rs:1835-1864` still hold). Add `ProofKind`/`kind()` accessor on `ClientProof` if not public
     (auth.rs, read-only getter only).
   - `Decision.source` comment: "window" or "phone:<fp>".
2. **Pure recipe** (`pipeline_decide.rs`): `pub fn cell_etag(pid, item, stage, status, gate, kind,
   state, fingerprint, decided: Option<&Decision>) -> String` (the recipe above); `Cell` gains
   `etag: String`, filled in `cells` (424) for reviewable cells (`""` for blocked-only). `board_json`
   (476) adds `etag` and `source` to each cell (the window shows source in S3).
3. **Kinds and labels**: `intents.rs` `KINDS` += `("pipeline_decide", "orch/v1 pipeline-decide\0")`,
   `("pipeline_pick", "orch/v1 pipeline-pick\0")` (comment "0.8.0"); `clients.rs` `LABELS` the same;
   `pipeline_decide_parts(pid, item, stage, verdict, fingerprint, etag, note)` and
   `pipeline_pick_parts(pid, item, stage, choice, fingerprint, etag)` (note hashed inside, like
   `decide_parts`). Neither kind in `CHAT_KINDS`.
4. **Stubs**: `src/api/v1_pipelines.rs` (S1: GET handlers, `pub fn list/board/file(c) -> R1`, all
   `Err(404 not_found)`), `src/api/v1_pipeline_intents.rs` (S2: `pub fn decide(c)/pick(c) -> R1`,
   `Err(404)`), `src/app/v1_pipelines_app.rs` (S1 view builder `pipeline_v1_view(ws, pid) -> Result<Value, Err1>`),
   test stubs `src/api/v1_pipelines_tests.rs` (S1), `src/api/v1_pipeline_intent_tests.rs` (S2). Route
   rows in `routes.rs` after the queue rows (170): three `r(…, Read, None)` rows and two
   `intent(…, "pipeline_decide"|"pipeline_pick", Some("pipeline_decide"|"pipeline_pick"))` rows;
   `v1_routes.rs` dispatch and `v1_intents.rs` dispatch arms point at the stubs. IPC rows 310/324:
   `WindowForNow` → `V1("intent:pipeline_decide 0.8.0")` / `V1("intent:pipeline_pick 0.8.0")`;
   `pipeline_gate` stays `WindowAlways`, `pipeline_archive` stays `WindowForNow`.
5. **Tests (S0's own, `pipeline_decide_tests.rs` + `intents.rs` tests)**: labels none-a-prefix (the
   existing test now covers 2 more); every kind has a label; `cell_etag` changes with each input
   (status, gate, fingerprint, decision verdict, decision at) and is stable otherwise; window
   Approve/Redo/Pick tests unchanged and green (no behaviour change); `pipeline_decide_by` with a
   `ProofKind::Request` proof → refused, nothing recorded.
   **Mutations** (builder + reviewer): `signed_by_user` returns true for `Request` (request-proof test
   red); drop `decided_at` or `status` from `cell_etag` (etag tests red); add `pipeline_decide` to
   `CHAT_KINDS` (the auth.rs kind test red); `decide_checked` back on `self.workspace()` (a two-workspace
   test: decide in ws B while the window shows ws A → must act on B; red).

File ownership after S0: S1 `v1_pipelines.rs`(+tests), `v1_pipelines_app.rs`, `taint.rs`
(`TAINTED_FIELDS` only), `v1_events.rs` (the new event only). S2 `v1_pipeline_intents.rs`(+tests),
`pipeline_app.rs` (`pipeline_*_by` refusal codes only), `docs/api-vectors.json`, `vectors.rs`. S3
`ui/app.js` (5061, 5126-5175 texts only), `ui/pipe_*.js` source chip (existing `cell` hook module of
its own: `ui/pipe_phone.js`, S0 adds the empty module + `include_str!`/route/`<script>`/`mcp.rs:1714`
list entry), `docs/api-design.md` (new §3.10 + §1.4 label list + §3.8 row), `content-pipeline-design.md`
(P6 note), `CHANGELOG`. Nobody else edits `routes.rs`, `intents.rs`, `clients.rs`, `auth.rs`,
`pipeline_decide.rs`.

## Slice 1: read-only board over v1 (Opus medium, M, ~90 steps)

Redaction and file serving, no decisions. Reuses the window's builders.
- `pipeline_v1_view(ws, pid)`: `load_clean` → `pipeline_floors` → `pd::cells` (cached hashes, as the
  window board) → the v1 shape above. Built **from an allowlist** (a new `Value` field by field, never
  the manifest serialised and then pruned), so a future manifest field can't leak. Names = last
  path component; no `root`, `output_dir`, absolute paths, decision notes, takes, cast.
- Handlers (`v1_pipelines.rs`): `ws(Read)` scope check through the existing `Ctx` helper; ids checked
  with `pipeline::check_id`; hashing runs in `spawn_blocking`; reply through `tagged` (redact on send
  + `taint::mark` + rev/304). `TAINTED_FIELDS` += `title`, `label` if missing (check first: reuse).
- `files/{slot}`: slot parsed strictly (`o\d{1,3}`, `c<id>.\d{1,3}`, `e`); resolved from the
  manifest's lists only, then the same checks as `web.rs:599` (call the shared
  `pipeline_preview::open`, not a copy), served by `v1_media::serve_range` / `thumb`.
- Event: the hub's `{"kind":"pipeline", workspace, id}` broadcast becomes v1 `pipeline_changed {ws,
  id}` for clients with `read` on `ws` (status-only: not sent).
**Tests** (`v1_pipelines_tests.rs`): status-only client → 403, no body; a client without the
workspace → 404 same bytes as an unknown ws; a vault secret in an item title → `[redacted]` in the
reply and in `rev` (secret added after the file was written still redacted); a manifest with an
absolute `root` and `output_dir` → neither string appears anywhere in the body (grep the raw JSON);
a decision note with text → absent; `tainted` lists the agent fields; a manifest field the allowlist
doesn't know (added in the test via raw JSON) → absent; slot `o99`, `c../x.0`, `e` with no evidence,
`o0` that's a junction/hard link → 404, same bytes; served `Content-Type` from the extension with
`nosniff`; `pipeline_changed` reaches a read client and not a status-only one; the fingerprint and
etag in the view equal the window's `board_json` for the same cell.
**Mutations:** drop `vault::redact` on the board (secret test red); serialise the manifest instead of
the allowlist (unknown-field and root tests red); serve a slot by the manifest path without
`pipeline_preview::open`'s checks (junction test red); send the event to status-only clients (red);
include notes (red).

## Slice 2: signed approve / redo / pick (**Opus HIGH**, M, ~100 steps)

- `v1_pipeline_intents.rs` `decide(c)` / `pick(c)`, exactly the queue `decide` shape (v1_intents.rs
  236-251): `let w = c.ws(Scope::Decide, true)?` (grant, then the switch: **before** the body is
  parsed and before the signature) → body (`deny_unknown_fields`, note ≤ `pd::MAX_NOTE`, verdict
  enum, redo needs a note) → `c.verify(Some(&w.id), pipeline_*_parts(...))` with the **route's**
  path params (never body ids) → `app.pipeline_v1_check(&w, pid, item, stage, fingerprint, etag)`
  (in `spawn_blocking`: `decide_checked(&w.path, …)` recomputes outputs; refuses `auto`, refuses a
  failed-check override with `403 window_only` (Q2), refuses a passed check; recomputes `cell_etag`
  from current state; any mismatch → `409 stale_view`) → `c.consume(&g)?` (nonce used up only now) →
  `pipeline_decide_by(&by, &w.path, args)` / `pipeline_pick_by`. Errors mapped to the codes above.
- Between check and record the window has the same gap today; `pipeline_*_by` re-runs
  `decide_checked` (it did already) and fails STALE → `409 stale_view` after consume: the nonce is
  spent but nothing is recorded (documented; the phone retries with a new nonce after refetching).
- Vectors: two strings + signatures each in `docs/api-vectors.json`, the `cell_etag` and fingerprint
  recipes with inputs and outputs; `vectors.rs` checks them.
- Audit line `PIPELINE approved p/i/s by=user via=phone:<fp>`; `Decision.source = "phone:<fp>"`.
**Tests** (`v1_pipeline_intent_tests.rs`, real P-256 keys from the test helpers), each with the guard
whose removal must turn it red:
1. No `decide` grant (read only) → 403, nothing recorded. *Guard:* `c.ws(Scope::Decide, …)`.
2. Grant but Phone decisions off → `403 decisions_off`. *Guard:* the `switch` arg `true` in the call.
3. Valid intent, then the switch turned off, same body new nonce → 403. *Guard:* same (checked per
   request, not cached).
4. Signature by the client's `read_key` (request key) → 401. *Guard:* key domain separation in
   `intent_verify` (existing; asserts the new kinds use it).
5. Header `kind=decide` on the pipeline route → 401. *Guard:* kind-matches-route (`ICtx::kind`).
6. Body ids differ from path ids (sign item A, post to item B) → 401. *Guard:* parts built from path
   params.
7. Replay: same nonce + same body → stored reply, recorded once; same nonce + other body → 409
   `replayed_nonce`. *Guard:* nonce cache `intent_consume`.
8. `ts` 121 s old → 401; ts before app start + 1 → 401. *Guard:* ts window.
9. **Stale outputs:** sign, then change one output byte → `409 stale_view`, nonce not used (a retry
   with the same nonce after refetch is rejected only by signature, not `replayed_nonce`).
   *Guard:* fingerprint compare in `decide_checked`.
10. **Stale state, same bytes:** sign approve; agent sets status review→working→review (outputs
   identical) → 409. *Guard:* `status` in `cell_etag`.
11. **Already decided:** phone A approves; phone B's approve signed on the old view → 409; a
   window approve then a phone redo signed before it → 409. *Guard:* `decided` in `cell_etag`.
12. Gate changed in the window user→auto after the phone loaded → 409 (or `403 window_only` for
   auto). *Guard:* `gate` in `cell_etag` and the `auto` refusal.
13. `check` stage that failed → `403 window_only`, nothing recorded. *Guard:* the Q2 refusal.
14. Pick a choice not in the list → 404; approve on a stage with choices → 409 `has_choices`.
15. Redo without note → 400; with note → the role thread receives "Redo p/i/s (from <name>): …"
   as the user's words, a take is kept (`pipeline_takes`), decision source `phone:<fp>`.
16. A pipeline Needs-you entry `done` via the `need` intent → still refused (needs_app.rs:585).
   *Guard:* that refusal.
17. A `By::Client` request proof reaching `pipeline_decide_by` (unit) → refused. *Guard:* S0's
   `signed_by_user`.
18. Workspace isolation: grant on ws A only, intent for ws B → 404, B unchanged. *Guard:*
   `client.sees(id)` in `ICtx::ws`.
19. No shared token: `X-Orch-Token` + body on the route → 401, and the IPC op is not reachable from
   `/api/*` token routes. *Guard:* routes table (`ipc_coverage_is_complete`, never-a-route list).
**Mutations (builder + reviewer, report each):** pass `switch: false`; scope `Read` instead of
`Decide`; build parts from body ids; skip the etag compare; drop `status`/`decided` from the etag;
consume before the stale check (test 9 red: nonce used); allow the failed-check override; let
`signed_by_user` accept `Request`; drop `client.sees` → each red.
**Live** (own instance: `target\debug\orchestrator.exe`, scratch `ORCH_HOME`, fake CLI, hidden; a test
signer in place of a phone, from the existing intent test harness): enrol a fake phone, grant
read+decide, switch on; GET board; approve a cell → board state approved, Needs-you entry closed;
switch off → 403. No real phone in this wave (Q7).

## Slice 3: window wording, source chip, docs (Sonnet medium, S, ~50 steps)

- `ui/app.js` texts at 5061, 5151 and the "All permissions" title/confirm (exact wording above);
  textContent only.
- `ui/pipe_phone.js` (`cell` hook): "from <client name>" chip on decided cells whose `source` starts
  `phone:` (name looked up in the clients list; textContent; no `ipcCall(`).
- Docs: `api-design.md` new §3.10 (the protocol delta above, verbatim), §1.4 label list + 2 labels,
  §1.6 table + 2 rows, §3.8 coverage row (`pipeline_decide`, `pipeline_pick` → intents 0.8.0;
  `pipeline_gate` window only, always). `content-pipeline-design.md` §1 P6 note ("check overrides and
  gates stay in the window"). Changelog: "Paired phones can see pipeline boards (read) and approve,
  redo or pick stages (decide + Phone decisions on)."
**Tests:** static: no `innerHTML`/`ipcCall(` in `pipe_phone.js`; a UI-text test that the Phone decisions
help string mentions "pipeline". Docs reviewed against S2's actual codes.

## Security notes

- Approve/redo/pick: signed intents only (labels domain-separated; `sign_key` only; kind = route),
  behind grant + switch checked before the signature; never the shared token, never MCP, never
  request auth (S0 `signed_by_user`). Gates never change from the phone; failed-check overrides stay
  in the window (Q2). User-gated stages still need a user decision; the phone's signature *is* the
  user's (Face ID), as the queue's.
- Freshness: `fingerprint` (bytes) + `cell_etag` (status, gate, kind, state, decision) recomputed
  server-side and recomputable phone-side; stale → 409 before the nonce is used. Replays: nonce per key,
  120 s, start + 1 s (§1.7).
- Reads: allowlist-built view, redact on send, taint list, last-component names only, files by slot
  through the preview's checks. Status-only clients see nothing of pipelines.
- Fake server (B2): the phone recomputes `fingerprint` and `etag` from what it shows; it can't verify
  bytes it didn't download (Q4).

## Open questions (defaults in force unless the user says otherwise)

1. A separate "pipeline decisions from phones" switch? Default: **no**, the existing Phone decisions
   switch covers it (the brief), with the new help text and a changelog line; workspaces that already
   have it on gain pipeline decisions on upgrade.
2. Override a failed check from the phone? Default: **no** (`403 window_only`); the phone shows "decide
   this in the window".
3. Does Redo from the phone need `chat` too (the note reaches an agent)? Default: **no**, `decide` only
   (a redo note is a decision note, like a queue reject reason), labelled "from <client name>".
4. Must the phone download every output to verify hashes before signing? Default: **no**; it verifies
   the files it fully loaded and the fingerprint over the listed hashes; outputs > 50 MB show
   "hash not checked on phone".
5. Previous takes and role→thread names in the phone view? Default: **not in this wave**.
6. Batch approve on the phone (many cells, one Face ID)? Default: **no**, one intent per cell.
7. Live test with a real phone? Default: test signer only; the companion's developers test against
   the vectors; one user check after release (Needs you).
8. Version: default ships as **0.8.0** (new intent kinds the companion must learn).
