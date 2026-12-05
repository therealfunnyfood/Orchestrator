# Content pipelines wave 5: build plan (P6 phone board + signed approve/redo/pick)

TL;DR: one seam commit (S0, **Opus HIGH**: new intent kinds and labels, the pure `view_fp` and
`cell_etag` recipes, a 0.8.0 route helper, stubs) on main, then four slices: **S1** read-only board
over API v1 (Opus medium, redaction tests), **S2a** the locked decision core, the phone gates and the
re-enable rule (**Opus HIGH**), **S2b** the two signed intent routes, vectors and their security tests
(**Opus HIGH**), **S3** window wording, source chip, API docs and the companion contract (Sonnet
medium). Order: S0 → S1 ∥ S2a → S2b → S3. Base: main 33114e3 (0.7.9). Design:
docs/content-pipeline-design.md §1 (P6), §4; docs/api-design.md §1.2, §1.4, §1.6, §1.7, §3.4–§3.9.

Revision 2, after review-plan-w5 (7407da9, FIX-REQUIRED): HIGH 1 (etag race) → S2a's per-stage lock
and the etag recomputed inside it; HIGH 2 (unrecomputable fingerprint) → a **view fingerprint** over
exactly what the phone receives, with vectors; HIGH 3 (check refusal too narrow) → every `check` cell
is window-only for the phone; MED 4 → Phone decisions must be turned on again under 0.8.0; MED 5 →
every security test rewritten so its named guard can turn it red; MED 6 → `client:<fp>` source, owned
blocking dispatch, redo needs `chat`, the phone entry points live in pipeline_app.rs; LOW 7 → all
folded in below.

Revision 3, after rereview-plan-w5 (33114e3, FIX-REQUIRED): HIGH (cached etag) → the core builds the
etag's `ViewCell` from `decide_checked`'s **uncached** outputs (per-file hashes + codes), in a mode
with no fingerprint compare; test with a poisoned warm cache, mutation `cached = true`. MED → a pure
`pd::view_cell(&Outputs, &StageState, check, scrub)` in S0, so S1 and S2a share nothing they own.
LOWs: lock-map pruning only under the map's mutex; gate setting releases the lock before the scan
and broadcast; one `unavailable` code (missing and refused can't be told apart); counts encoded as
decimal, choice/evidence names hashed; `missing_scope`; `[secret:<name>]`; re-enable test with the
field absent.

**What the phone gets:** the board read-only with `read`; Approve, Redo and Pick on a **user-gated**
cell only through two new signed intent kinds, behind `decide` (+ `chat` for Redo), the workspace's
Phone decisions switch **turned on under 0.8.0 or later**, all checked before the signature. Never
from the phone: gates (P18), any `check` cell (pass/fail/warn/none: P20 overrides), archive,
templates, report, open folder.

## Code these build on (main 7407da9)

- `src/app/pipeline_app.rs`: `pipeline_set_gate` (167; takes `self.workspace()` at 169),
  `decide_checked` (202-241; `self.workspace()` at 204; accepts gate `user`, or `check` whose result
  isn't exactly `pass`), `decide_record` (244-266), `pipeline_decide` (271-319; `source: "window"` 306),
  `pipeline_pick` (323-343; 337), `load_clean` (346), `Checked` (350+), `STALE` (24). Hub broadcasts
  `{"kind":"pipeline","workspace":<path>,"id"}` at 191, 225, 259 (a **path**, not a v1 id).
- `src/pipeline_decide.rs`: `Decision` (47-60, `at: f64` seconds), `outputs` (265-297: hashes each
  output's **full listed path** and `sha256:<hex>` or a refusal marker, 289-292), `stage_outputs`
  (302-322: raw choice ids, **labels and paths**, 312-316), `review_outputs` (328+: evidence and the
  **raw** `check.result`), `check_passed` (365), `ready` (384), `state` (390), `Cell` (401-421), `cells`
  (424-474), `board_json` (476-490).
- `src/api/intents.rs`: `KINDS` (13-32), `intent_string` (85), `*_parts` (105-200).
  `src/api/clients.rs:34` `LABELS`. `docs/api-vectors.json`, `src/api/vectors.rs`.
- `src/api/v1_intents.rs`: `handle` (147-183: async, but `dispatch(route, &ctx)` at 163 is **sync**
  and `ICtx` borrows `app`, `client`, `h`, `body`), `ICtx::ws` (59-68), `ws_chat` (70-75: decide +
  switch + chat), `verify` (106-130), `consume` (132-137), `dispatch` (184-224), `decide` (236-251).
  Replies are stored for an idempotent retry **only on success** (172-176).
- `src/api/auth.rs:452`: a v1 intent proof's `via` is **`client:<fp>`** (`phone:` is the legacy
  phone). `src/api/mod.rs:79-86` `By::is_window()`, `By::is_intent()`.
- `src/api/routes.rs`: helpers `r`/`both`/`intent`/`b2`/`s3` (53-76; `s3` pins release `"0.7.3"`),
  queue rows 160-170, IPC rows `pipeline_decide` 310 and `pipeline_pick` 324 (`WindowForNow`),
  `pipeline_gate` 327 (`WindowAlways`); test `routes_are_unique_and_intents_are_0_7_2` (417-430:
  release list at 421, intent scope rule at 424).
- `src/mcp.rs:1860-1867` seal test: `pipeline_decide`/`pipeline_pick`/`pipeline_set_gate` take
  `&crate::WindowSeal`; `decide_checked` stays private (`"    fn decide_checked(&self,"`, 1866).
- `src/store.rs`: `phone_decide` (453); the precedent for a switch reset on upgrade:
  `phone_decide_all_kinds` (183, 343-349). `src/app.rs:5798` `set_phone_decide` (on: window only).
  `src/app/clients_app.rs:410` workspace list for the grant grid; `v1_ws(id)` (394), `V1Ws {id,
  path, name}` (238). `src/app/v1_app.rs:316` `v1_scrub` (vault redact + MCP secrets + token).
- `src/app/needs_app.rs:585`, `:861`: a `pipeline` Needs-you entry can't be closed by a Needs-you
  action (window, agent or phone). Unchanged.
- `ui/app.js`: Phone decisions help text 5061; grant grid 5126-5175 (sub-text 5151, "All permissions"
  5152-5170, the switch offers 5162-5167).

## Permission gates (every one the user must turn on; all off by default)

To **see** the board:
1. **Pair the phone** (Settings → API clients, QR + the native Allow with the typed fingerprint).
2. **Tick `read`** for the workspace (or the All workspaces row). `status` shows nothing of pipelines.

To **Approve / Pick**, additionally:
3. **Tick `decide`** for that workspace (or All workspaces).
4. **Turn on "Phone decisions"** in that workspace (Settings → Phone), **in 0.8.0 or later**. A switch
   that was already on from an older version does not cover pipeline stages until it is turned on
   again (the window shows a one-click "Include pipeline stages" button, S2a/S3).

To **Redo**, additionally:
5. **Tick `chat`** for that workspace (per workspace only; never on All workspaces): a redo note
   reaches the stage's agent as your words.

The stage itself must be gated `user`. A `check` stage (whatever its result) and an `auto` stage
can't be decided from the phone.

What "all" leaves out (S3 writes these texts, textContent only):
- **"All workspaces" row** (sub-text at `app.js:5151`, appended): "Ticking decide here doesn't let the
  phone approve pipeline stages by itself: each workspace's Phone decisions switch must be on too
  (turned on in 0.8.0 or later), and a workspace you add later starts with it off. Redo from the phone
  also needs chat, which is ticked per workspace."
- **"All permissions" button** (title + confirm box): "Ticks every box this client can have. It never
  gives the phone: stage gates, check stages (pass, fail or warn), archiving items, templates, reports
  or opening folders (those stay in this window), and chat on the All workspaces row. The Phone
  decisions switches that are off, or on from before 0.8.0, are offered below behind one confirm;
  untick any you don't want."
- **Phone decisions help text** (`app.js:5061`): "Off by default. Your phone can chat as you, answer
  agents' questions and permission prompts, resolve threads, and approve, redo or pick pipeline
  stages that wait for you here. Each action is signed by the phone you paired under API clients.
  Stage gates and check stages stay in this window. Only this window turns it on; any paired client
  with stop can turn it off."
- **Under the switch, when it's on from before 0.8.0**: "Phone decisions was turned on before your
  phone could decide pipeline stages, so pipeline stages aren't included. [Include pipeline stages]"

## Protocol delta (S3 copies this into docs/api-design.md as §3.10; the companion's developers follow it)

Generic: "a paired phone companion app". All routes under `/api/v1`; reads signed as §1.5, intents as
§1.6. Every body type `deny_unknown_fields`. All strings below are UTF-8 exactly as sent in the JSON
(decoded), hashed raw.

**Reads** (request auth, scope `read` on `{ws}`; status-only clients get `403`):

| Route | Returns |
|---|---|
| `GET /workspaces/{ws}/pipelines` | `{pipelines: [{id, title, items, waiting, problems, rev}]}`; a file with errors: only `id` and `problems` (a count) |
| `GET /workspaces/{ws}/pipelines/{pid}` (ETag = `rev`) | `{id, title, stages:[{id, label, gate, needs}], items:[{id, title, cells:{<stage>: CELL}}], extras:{eta, status, trail}, rev, tainted:[…]}` |
| `GET …/pipelines/{pid}/items/{item}/stages/{stage}/files/{slot}?size=thumb\|full` | the file; `slot` = `o<n>` (output n, 0-based), `c<choice id>` (that choice's one file) or `e` (check evidence); `Range` as §3.5 attachments |

`CELL` = `{status, kind, state, files:[FILE], choices:[{id, label, file: FILE|null}], check:{result_word, evidence: FILE|null}|null, blocked_by, decided:{verdict, at_ms, source, pick}|null, approvable, view_fp, etag}`;
`FILE` = `{slot, name, sha256|"", code}`.
- `name` is the file's **last path component**, passed through the scrubber (`v1_scrub`) and listed
  in `tainted`; no directory, `root`, `output_dir`, absolute or PC path, ever. `code` is the app's
  own word: `ok`, `unavailable` (missing, or not a plain file in the workspace: link, junction,
  folder, second hard link; `open_plain` returns `None` for all of these, so they share one code),
  `too_big`, `unreadable`; no agent text, no `problem` sentences. `approvable` =
  every output and choice file `ok`. `result_word` ∈ `pass|fail|warn|other|none` (`other`: any other
  agent text, never sent).
- Agent text (`title`, `label`, choice `label`, item `title`, trail `agent`) is scrubbed **when the
  view is built** (the same `v1_scrub` the reply goes through, so the final scrub is a no-op; if it
  ever isn't, the phone's `view_fp` won't match and it refuses to sign: fail closed) and listed in
  `tainted`. Decision notes are never sent. Previous takes and role→thread names are not in v1 (Q5).
- `source` = `window` or `client:<fp>` (the v1 intent's `via`); the board shows the client's name.
- `at_ms` = `floor(Decision.at × 1000)` as an integer, `null` when undecided.
- `rev` = 16 hex of SHA-256 over the redacted body (`tagged`), `If-None-Match` → 304.
- **Event** `pipeline_changed {ws, id}`: `ws` is the v1 workspace id, mapped from the hub's workspace
  **path** (no id found: not sent); only to clients with `read` on that id.

**`view_fp`** (new; replaces the window fingerprint on the phone, which hashes full paths and raw
agent text the phone never gets): SHA-256 hex over
`"orch/v1 pipeline-view\0" ‖ lp(n_files) ‖ for each file in `files` order: lp(slot) lp(name) lp(sha256) lp(code)`
`‖ lp(n_choices) ‖ for each choice: lp(id) lp(label) lp(file? slot : "") lp(file? name : "") lp(file? sha256 : "") lp(file? code : "")`
`‖ lp(check? result_word : "") ‖ lp(evidence? slot : "") lp(evidence? name : "") lp(evidence? sha256 : "") lp(evidence? code : "")`,
with `lp` the §1.4 u32-BE length prefix, every value the exact string sent, and the counts
`n_files`/`n_choices` as §1.4 integers (decimal ASCII, no sign, no leading zeros, as `batch_parts`'
count), each inside its own `lp`. It covers every byte
of every file through `sha256`. The phone recomputes it from the fields it shows and, for every file it
loaded in full, checks `sha256` over the bytes; on any mismatch it refuses to sign (Q4).

**`etag`** (per reviewable cell): SHA-256 hex over
`"orch/v1 pipeline-cell\0" ‖ lp(pid) ‖ lp(item) ‖ lp(stage) ‖ lp(status) ‖ lp(kind) ‖ lp(state) ‖
lp(view_fp) ‖ lp(decided? verdict : "") ‖ lp(decided? decimal at_ms : "")`. The phone recomputes it.
It changes when a file's bytes, name or state code change, when the stage's status (review ↔ done)
or kind changes, or when anyone decides the cell (verdict or time). (Gate is not in it: anything but
`user` is refused outright.)

**Intents** (all of: `decide` on `{ws}`; Phone decisions on **and** turned on under 0.8.0+;
`chat` on `{ws}` for Redo; all before the signature, §1.6 steps 6–7):

| Route | `kind` | Body | Signed after `label ‖ lp(install_id) ‖ lp(client) ‖ lp(ws)` |
|---|---|---|---|
| `POST /workspaces/{ws}/pipelines/{pid}/items/{item}/stages/{stage}/decision` | `pipeline_decide` | `{verdict: "approve"\|"redo", etag, note?}` | `lp(pid) lp(item) lp(stage) lp(verdict) lp(etag) lp(sha256hex(note))` |
| `POST …/stages/{stage}/pick` | `pipeline_pick` | `{choice, etag}` | `lp(pid) lp(item) lp(stage) lp(choice) lp(etag)` |

- Labels `orch/v1 pipeline-decide\0`, `orch/v1 pipeline-pick\0`; both end `lp(ts) lp(nonce)`.
  `pid`, `item`, `stage` come from the **path** (the body carries no ids). `note` is hashed exactly as
  sent (raw JSON string value, before any trim; absent = `""`); the server trims it only after the
  signature checks, for use.
- Answers: `200 {state, etag}` (the new etag); `400 bad_request` (verdict, empty Redo note, note >
  2,000 chars); `403 missing_scope` (no `decide`; no `chat` on Redo); `403 decisions_off` (switch off);
  `403 decisions_reenable` (on from before 0.8.0); `403 window_only` (kind `check`, gate `auto`);
  `404` (no such pipeline/item/stage/choice, same bytes for each); `409 stale_view` (etag);
  `409 not_waiting` (status not review/done); `409 has_choices` / `409 no_choices`;
  `422 cant_approve` (approve/pick with `approvable` false; Redo still allowed).
- Replays: nonce once per `sign_key`, 120 s, start + 1 s (§1.7). A `409`/`403`/`422` uses no nonce
  (all are decided before it) and stores no reply; a retry of a `200` with the same nonce and body gets
  the stored reply.
- Face ID for approve, redo and pick alike. A phone decision is **the user's**: the Needs-you entry
  closes `by: "user"`, `Decision.source = "client:<fp>"`, the redo note reaches the role's thread as
  the user's words, prefixed "Redo p/i/s (from <client name>): ".

## S0: seam commit (on main first; **Opus HIGH**: labels + recipes; M, ~70 steps)

No behaviour change. Removes every shared-file collision.
1. **Kinds and labels**: `intents.rs` `KINDS` += `("pipeline_decide", "orch/v1 pipeline-decide\0")`,
   `("pipeline_pick", "orch/v1 pipeline-pick\0")` (comment "0.8.0"); `clients.rs` `LABELS` the same;
   `pipeline_decide_parts(pid, item, stage, verdict, etag, note)` (hashes `note` inside),
   `pipeline_pick_parts(pid, item, stage, choice, etag)`. Neither in `CHAT_KINDS`.
2. **Pure recipes** (`pipeline_decide.rs`, new section): `pub struct ViewFile {slot, name, sha256,
   code}`, `pub struct ViewCell {…}` (the CELL fields that feed the hashes), `pub fn view_fp(&ViewCell)
   -> String`, `pub fn cell_etag(pid, item, stage, &ViewCell, status, kind, state, decided:
   Option<&Decision>) -> String`, `pub fn at_ms(at: f64) -> u64` (`(at * 1000.0).floor()`),
   `pub fn result_word(&StageState)`, and **`pub fn view_cell(out: &Outputs, st: &StageState, check:
   bool, scrub: &dyn Fn(&str) -> String) -> ViewCell`** (pure: slots, last-component names through
   `scrub`, labels through `scrub`, per-file `sha256` and `code` taken **only from `out`**, never
   rehashed or read from the cache itself). `Outputs` gains, without touching the fingerprint bytes
   (every stored decision stays valid): `codes: Vec<&'static str>` parallel to `hashes`
   (`ok|unavailable|too_big|unreadable`, set at the four arms of `outputs` 274-292) and
   `evidence: Option<(String, &'static str)>` (the evidence file's hash and code, set by
   `review_outputs`, which hashes it already). `Cell` keeps the `Outputs` it computed
   (`pub(crate) out: Outputs`), so S1 builds the board view from it; `board_json` output unchanged.
   S1 and S2a both call `pd::view_cell` with `&|s| app.v1_scrub(s)`; neither owns it. S0 also adds
   `#[cfg(test)] pub(crate) fn cache_put(key, hash)` (stores `hash` under the file's current stamp)
   for S2a's stale-cache test, so S2a needn't edit this file.
3. **Route helper**: `const fn p8(method, path, scope, auth, ipc) -> Route` with release `"0.8.0"`;
   the routes test's release list (421) += `"0.8.0"`, and its intent scope rule (424): `0.8.0` intents
   need `Scope::Decide`. Rows after the queue rows (170): three `p8(…, Read, Auth::Req, None)` GETs and
   two `p8(…, Decide, Auth::Intent("pipeline_decide"|"pipeline_pick"), Some("pipeline_decide"|"pipeline_pick"))`.
   IPC rows 310/324 → `V1("intent:pipeline_decide 0.8.0")` / `V1("intent:pipeline_pick 0.8.0")`;
   `pipeline_gate` stays `WindowAlways`, `pipeline_archive` `WindowForNow`.
4. **Stubs**: `src/api/v1_pipelines.rs` (S1: `list/board/file(c) -> R1`, all `Err(404)`),
   `src/app/v1_pipelines_app.rs` (S1: `pipeline_v1_view(&V1Ws, pid) -> Result<Value, Err1>`),
   `src/api/v1_pipeline_intents.rs` (S2b: `decide(c)/pick(c) -> R1`, `Err(404)`), dispatch arms in
   `v1_routes.rs` and `v1_intents.rs`; `ui/pipe_phone.js` (empty module: `include_str!`, `/static/`
   route, `<script>` tag, `mcp.rs:1714` list entry); test stubs `v1_pipelines_tests.rs` (S1),
   `pipeline_lock_tests.rs` (S2a, `src/app/`), `v1_pipeline_intent_tests.rs` (S2b).
5. **Tests (S0's own)**: labels none-a-prefix (existing test now over 2 more); every kind has a label;
   `view_fp` and `cell_etag` vectors (inputs + hex) in `docs/api-vectors.json`, checked by
   `vectors.rs`; `cell_etag` changes with each input on its own (status, kind, state, view_fp, verdict,
   at_ms) and is stable otherwise; `view_fp` changes with each file's slot/name/sha256/code, each choice
   field (its file name included), result word, evidence name/sha256/code; `view_cell` with a stub
   scrub: names are last components, scrubbed, and hashes/codes are exactly `out`'s (a `Outputs` built
   by hand, so no disk); `codes` set for each of the four `outputs` arms; every stored fingerprint in the existing decide tests unchanged (the
   `codes` vector is new, fingerprint bytes are not); routes test green with `0.8.0`.
   **Mutations:** drop `at_ms` (or `status`) from `cell_etag` → the per-input test red; drop `code` from
   `view_fp` → red; drop the choice file `name` from `view_fp` → red; `view_cell` reading a hash from
   anywhere but `out` (the hand-built `Outputs` test red); add `pipeline_decide` to `CHAT_KINDS` (the auth.rs kind test red); a `p8` intent row
   with `Scope::Read` (routes test red).

File ownership after S0 (no file in two slices): **S1** `v1_pipelines.rs`(+tests),
`v1_pipelines_app.rs`, `taint.rs` (`TAINTED_FIELDS` only), `v1_events.rs` (the new event only).
**S2a** `pipeline_app.rs`, `pipeline_lock_tests.rs`, `store.rs` (`phone_decide_v` only), `app.rs`
(`set_phone_decide` only), `clients_app.rs` (410 only), `v1_intents_app.rs` (`phone_decide_pipelines_on`),
`mcp.rs` (the seal test 1860-1867 only). **S2b** `v1_pipeline_intents.rs`(+tests), `v1_intents.rs`
(`handle` 147-183 only: the owned blocking path), `docs/api-vectors.json` (intent vectors),
`vectors.rs`. **S3** `ui/app.js` (5061, 5126-5175 texts and the re-enable button), `ui/pipe_phone.js`,
`docs/api-design.md`, `content-pipeline-design.md` (P6 note), `CHANGELOG`. Nobody else edits
`routes.rs`, `intents.rs`, `clients.rs`, `auth.rs`, `pipeline_decide.rs`.

## Slice 1: read-only board over v1 (Opus medium, M, ~90 steps)

Redaction and file serving; no decisions.
- `pipeline_v1_view(&V1Ws, pid)`: `load_clean(&w.path, pid)` → `pipeline_floors` → `pd::cells` (cached
  hashes, as the window board: display only) → the CELL shape, **built field by field from an
  allowlist** (never the manifest serialised then pruned), each cell's files via S0's
  `pd::view_cell(&cell.out, st, kind == "check", &|s| app.v1_scrub(s))`, `view_fp`/`etag` from S0's
  recipes over exactly those strings. A cached etag here is only what the phone signs; the decision
  core recomputes it uncached (S2a), so a stale cache can't approve anything.
- Handlers: `read` scope via the existing `Ctx` check; ids `pipeline::check_id`; the view build (which
  may hash) runs in `tokio::task::spawn_blocking` with **owned** `Arc<App>`, `V1Ws` and ids (GET `Ctx`
  is async: `fetch` in `v1_media.rs` is the model); reply through `tagged`. `TAINTED_FIELDS` += `name`,
  `label`, `title` where missing (grep first).
- `files/{slot}`: strict parse (`o\d{1,3}`, `c` + a `check_id`-valid id, `e`), resolved from the
  manifest's lists only, then `pipeline_preview::open` (the window's checks, not a copy), served by
  `v1_media::serve_range` / `thumb`.
- Event: map the hub's `workspace` path to its v1 id (the `v1_ws` list matched with `same_path`); none
  → dropped; only `read` holders.
**Tests** (`v1_pipelines_tests.rs`), each with the guard that must turn it red:
1. Status-only client → 403, no body. *Guard:* the `read` scope on the row.
2. Client without that workspace → 404, same bytes as an unknown ws. *Guard:* `client.sees`.
3. Vault secret in an item title and in an output file name → `[secret:<name>]` (the vault's tag,
   `vault.rs:52`) in the reply, `view_fp`
   equals the recipe over the redacted strings. *Guard:* `v1_scrub` in `view_cell`.
4. Absolute `root`, `output_dir`, and an output `sub/dir/x.png` → none of `root`, `output_dir`, `sub/dir`
   appears in the raw body; `name` = `x.png`. *Guard:* last-component naming.
5. An output that's a junction, and one that's missing → both `code: "unavailable"`, and no path or problem sentence in the body.
   *Guard:* codes instead of `problem`.
6. A manifest field the allowlist doesn't know (raw JSON) → absent. *Guard:* the allowlist builder.
7. Decision note text → absent. *Guard:* the allowlist (no `note` field).
8. Slot `o99`, `cnope`, `e` with no evidence, `o0` that is a hard link → 404 same bytes. *Guard:*
   `pipeline_preview::open`.
9. `pipeline_changed` reaches a read client of that id, not a status-only one, and carries the id,
   not the path. *Guard:* the read filter; the path→id map.
**Mutations:** drop `v1_scrub` in `view_cell` (3 red); send the full output path (4 red); send
`problem` (5 red); serialise the manifest (6 red); serve a slot without `pipeline_preview::open` (8
red); send the event with the path or to status-only clients (9 red).

## Slice 2a: locked decision core, phone gates, re-enable rule (**Opus HIGH**, M, ~90 steps)

The race fix (HIGH 1) and the gate rules (HIGH 3, MED 4). All in `pipeline_app.rs` (so `decide_checked`
stays private, mcp.rs:1866).
- **Per-stage lock**: `App.pipeline_locks: Mutex<HashMap<String, Arc<Mutex<()>>>>`, key
  `floor_key(ws, pid) + "/" + stage`. `fn stage_lock(ws, pid, stage) -> Arc<Mutex<()>>` clones the
  entry (inserting it if absent) **under the map's mutex**; pruning also happens only there: when the
  map has > 256 entries, `stage_lock` removes entries whose `Arc::strong_count == 1` before cloning
  (no holder exists, and no new clone can be made while the map mutex is held, so one stage never
  has two locks). Nothing removes an entry anywhere else (no drop-time removal). **Every** writer of
  a stage's decision or gate holds the stage mutex from the first read to the last write: window
  `pipeline_decide`, window `pipeline_pick`, `pipeline_set_gate` (for the stage it changes), and the
  phone entry points below. Hashing happens under it (a stage's decisions serialise; other stages
  don't wait). `pipeline_set_gate` (167-193) holds it from `load_clean` (178) through the store
  write (183-189) and **drops it before** `pipeline_scan` (190) and the broadcast (191); the decision
  paths drop it before the takes tidy and any broadcast after `decide_record`.
- `decide_checked(&self, ws: &str, args, clean, compare: Compare)`: `ws` from the caller (window:
  `self.workspace()`); `Compare::Fingerprint` (window: today's compare against `args.fingerprint`)
  or `Compare::None` (phone: no fingerprint in the body; the etag compare below replaces it). Both
  modes hash **uncached** (`review_outputs(…, cached = false)`, as today at 220). Window wrappers keep
  their signatures (seal test unchanged).
- **Phone entry points**, `pub(crate)`:
  `pipeline_decide_by(self: &Arc<Self>, w: &V1Ws, pid, item, stage, verdict, note, signed_etag: &str,
  consume: impl FnOnce() -> Result<By, Err1>) -> Result<Value, Err1>` and `pipeline_pick_by(…, choice,
  signed_etag, consume)`. Inside, in this order, **all under the stage lock**: `decide_checked(&w.path,
  …, Compare::None)` (hash once, uncached) → refuse kind `check` (any result) and anything not gate
  `user` with `403 window_only` → `ready` else `409 not_waiting` → `pd::view_cell(&c.out, &c.st,
  c.check, &|s| self.v1_scrub(s))` from **those uncached outputs** (never `pd::cells`, whose hashes may
  come from the stamp cache, pipeline_decide.rs 229-235) and recompute `cell_etag` from it and the
  **current** status, kind, state and stored decision → `!= signed_etag` → `409 stale_view` → choices / approvable checks → `consume()?` (the nonce is used only now) → `by.is_intent()`
  else `403 window_only` (no separate helper: `By::is_intent` exists) → take, deliver note, record with
  `source = by.via()` (`client:<fp>`) → release the lock → return the new etag. Window paths go through
  the same private core with `By::Window` and no etag (fingerprint compare as today).
- **Re-enable rule** (MED 4): `store.rs` notes gain `phone_decide_v: u32` (serde default 0).
  `set_phone_decide(on: true)` (window only, as now) sets it to `PHONE_DECIDE_V = 2`; off sets 0.
  `v1_intents_app.rs`: `phone_decide_pipelines_on(path) = phone_decide && phone_decide_v >= 2`.
  `clients_app.rs:410` adds `phone_decide_pipelines` for the grant grid. Existing switches stay on for
  everything they covered; only pipeline intents need the re-enable. Audit line "PHONE DECISIONS ON
  (pipeline stages included)".
- Static (seal test, `mcp.rs:1860-1867`): `.pipeline_decide_by(` and `.pipeline_pick_by(` appear in no
  `src/**/*.rs` file (read at test time from `CARGO_MANIFEST_DIR/src`) except their definitions in
  `pipeline_app.rs`, `v1_pipeline_intents.rs` and `v1_pipeline_intent_tests.rs`; the window wrappers
  still take `&crate::WindowSeal`.
**Tests** (`pipeline_lock_tests.rs`; a `#[cfg(test)]` hook in the core, `GAP: Option<Arc<Barrier>>`,
that parks a caller inside the lock after `decide_checked` and before the record):
1. **Window slips into the phone's gap:** the window's Approve is parked at the hook holding the lock;
   a phone Redo (etag from before) starts on another thread; release → the window records approved,
   then the phone recomputes and gets `409 stale_view`; the role thread received **no** redo note;
   the stored decision is approved. *Guard:* the stage lock in the window path (mutation: window
   without the lock → the phone passes on the old etag, note delivered: red).
2. **Phone A vs phone B:** A parked in the gap; B's intent on the same view → after A records, B 409.
   *Guard:* the lock in the phone path.
3. **Gate change in the gap:** phone Approve parked; `pipeline_set_gate` user→check on another thread
   must not finish before the phone records (assert ordering); then a second phone Approve → `403
   window_only`. *Guard:* the lock in `pipeline_set_gate`.
4. The etag compare happens after the lock is taken: a decision recorded between the handler's start
   and the lock → 409. *Guard:* the etag recompute inside the lock (mutation: compare before locking:
   red).
5. **Check cells, every result:** a `check` stage with `fail`, `warn`, no `check`, `"PASS"`, and agent
   text → each `403 window_only`, nothing recorded, nonce unused. *Guard:* the `kind == "check"` refusal
   in `_by` (mutation: refuse only `fail`: warn/none/text red).
6. `auto` stage → `403 window_only`. *Guard:* the same not-`user` refusal (mutation: drop it → the
   existing `decide_checked` error must still refuse; assert the exact `403 window_only` code: red).
7. A `By::Client` request proof from `consume` → `403 window_only`, nothing recorded. *Guard:*
   `by.is_intent()` after consume.
8. **Re-enable:** a store with `phone_decide: true, phone_decide_v: 0` → `phone_decide_pipelines_on`
   false; a pre-0.8.0 store JSON with `phone_decide: true` and **no `phone_decide_v` field** → loads
   as 0 → false; window on → true; off → false. *Guard:* the `>= 2` test and the serde default 0
   (mutations: check `phone_decide` only; default the field to `PHONE_DECIDE_V` → each red).
10. **Stale cache can't approve:** warm the stamp cache with a board load, then poison it with a
    `#[cfg(test)] pd::cache_put(key, wrong_hash)` that stores a different hash under the file's
    **current** stamp (the same effect as bytes swapped with the stamp kept, which a test can't do
    reliably on NTFS); the board (cached) shows the poisoned hash and the phone signs that etag → the
    core recomputes uncached → `409 stale_view`, nothing recorded, nonce unused. *Guard:* `cached =
    false` in `decide_checked` and the core's `view_cell` from `c.out` (mutations: `cached = true` →
    200, red; build the core's view from `pd::cells` → 200, red).
11. **Lock map:** 300 stages locked and released → the map prunes to ≤ 256 + live holders; a holder
    kept across a prune still excludes a second `stage_lock` of the same key (two threads, the second
    blocks). *Guard:* the `strong_count == 1` prune under the map mutex (mutation: prune regardless of
    count → the second thread gets a fresh lock and doesn't block: red).
12. `pipeline_set_gate` drops the stage lock before `pipeline_scan`: a scan hook that tries
    `stage_lock(..).try_lock()` for that stage succeeds. *Guard:* the early drop (mutation: hold to the
    end → `try_lock` fails: red).
9. Two workspaces: the window shows A, the phone decides in B → B's decision recorded, A untouched.
   *Guard:* `decide_checked`'s `ws` parameter.
**Mutations (builder + reviewer, report each):** window or `set_gate` without the lock; etag compared
outside the lock; `consume` before the etag compare (test 4: nonce used on a 409); refuse only `fail`;
drop `is_intent`; re-enable rule on `phone_decide` alone; `decide_checked` back on `self.workspace()`;
`cached = true` in `decide_checked`; core view from `pd::cells`; prune without the count check; hold the
gate lock through the scan.

## Slice 2b: signed routes, blocking dispatch, vectors (**Opus HIGH**, M, ~90 steps)

- **No hashing on async workers (MED 6):** `handle` (v1_intents.rs 147-183) gains one branch for the
  two pipeline routes: after the body is read, clone into owned values (`Arc<App>`, `Client`,
  `IntentHeader`, `Bytes` body, `install: String`, `params`, `what`, `now`) and run the **same**
  `dispatch(route, &ctx)` inside `tokio::task::spawn_blocking`, building `ICtx` inside the closure from
  those owned values; return `(R1, used: Option<(String, String)>)` and continue at the existing reply
  code. One hashing pass per intent (S2a's core hashes once, inside the lock).
- `v1_pipeline_intents.rs` `decide(c)`: `let w = c.ws(Scope::Decide, true)?` (grant, then the switch)
  → `phone_decide_pipelines_on(&w.path)` else `403 decisions_reenable` → body (`verdict`, `etag`,
  `note`) → Redo: `need_in(c.client, &w, Scope::Chat)?` and a non-empty note → `c.verify(Some(&w.id),
  pipeline_decide_parts(c.p("pid"), c.p("item"), c.p("stage"), verdict, etag, raw_note))` →
  `app.pipeline_decide_by(&w, …, etag, || c.consume(&g))`. `pick(c)` the same without chat.
- Vectors: two strings + signatures per kind in `docs/api-vectors.json` (approve, redo with a
  non-ASCII note, pick).
**Tests** (`v1_pipeline_intent_tests.rs`, real P-256 keys from the test helpers, the vector signer):
1. `read` only (no `decide`) → `403 missing_scope`. *Guard:* `Scope::Decide` in `c.ws`.
2. Switch off → `403 decisions_off`. *Guard:* `switch: true`.
3. Switch on from before 0.8.0 (`phone_decide_v: 0`) → `403 decisions_reenable`. *Guard:* the
   `phone_decide_pipelines_on` call.
4. Redo with `decide` but no `chat` → `403 missing_scope`, no note delivered; Approve with the same grants →
   200. *Guard:* `need_in(Chat)` on Redo.
5. Read-key signature on the intent route → `401 bad_signature`. *Guard:* key domain separation.
6. Header `kind=decide` → exactly `401 bad_signature`. *Guard:* kind = route.
7. **Parts:** a request signed per the vector → 200; the same signature posted to another `{stage}` →
   exactly `401 bad_signature`. *Guard:* parts built from path params (mutation: drop `lp(stage)` or
   swap item/stage in `pipeline_decide_parts` → the vector test returns 401: red).
8. Replay: same nonce + same body after a 200 → the stored reply, recorded once; same nonce + other
   body → `409 replayed_nonce`. *Guard:* `intent_consume`.
9. **Stale bytes:** sign, change one output byte → `409 stale_view`; restore the byte, re-send the
   **same** signed request (same nonce, within 120 s) → 200 (the 409 used no nonce). *Guard:* the etag
   compare (mutation: skip it → first send 200: red; mutation: consume before it → the re-send gets
   `replayed_nonce`: red).
10. **Stale status:** sign at status `review`; the agent sets `done` (same files) → `409 stale_view`.
    *Guard:* `status` in `cell_etag`. And: agent sets `working` → `409 not_waiting`. *Guard:* `ready`.
11. **Stale decision time:** window approve → phone loads (state approved, at t1) → window redo then
    approve again (state approved, verdict approved, files same, at t3 ≠ t1 in ms) → phone's Redo signed
    at t1 → `409 stale_view`. *Guard:* `at_ms` in `cell_etag`.
12. Pick a choice not listed → `404`. *Guard:* the `choices.any` check. Approve on a stage with choices
    → `409 has_choices`. *Guard:* the `!choices.is_empty()` check.
13. Redo with an empty note → `400`. *Guard:* the note check. Redo with a note → the role thread gets
    "Redo p/i/s (from <name>): …" as the user's, a take is kept, `source == "client:<fp>"`. *Guard:*
    `by.via()` as source (mutation: hard-coded `"window"` → red).
14. A pipeline Needs-you entry closed via the `need` intent → still refused. *Guard:* needs_app.rs:585.
15. Grant on ws A only, intent for ws B → 404, B unchanged. *Guard:* `client.sees`.
16. **Request auth refused:** an `Orch-Sig` (read_key) POST to the decision route → refused (no
    `both` row, so `401`), nothing recorded. *Guard:* the row is `Auth::Intent` (mutation: make it
    `Both` → request-signed call reaches the handler: red).
17. Hashing off the async workers: the handler runs on a `spawn_blocking` thread (assert via a test hook
    recording `tokio::runtime::Handle::try_current()` absence / thread name). *Guard:* the blocking
    branch.
**Live** (own instance: `target\debug\orchestrator.exe`, scratch `ORCH_HOME`, fake CLI, hidden; the
test signer in place of a phone): enrol, grant read+decide+chat, switch on; GET board; approve → board
approved, entry closed, chip source `client:`; re-toggle rule checked with a pre-0.8.0 store. No real
phone (Q7).

## Slice 3: window wording, source chip, docs (Sonnet medium, S, ~50 steps)

- `ui/app.js`: the texts above at 5061 and 5151, the "All permissions" title/confirm, the
  "Include pipeline stages" button (sends `set_phone_decide` on, window only) when
  `phone_decide && !phone_decide_pipelines`; the grant grid offers those workspaces as "<ws>: Phone
  decisions (include pipeline stages)".
- `ui/pipe_phone.js` (`cell` hook): "from <client name>" chip on decided cells whose `source` starts
  `client:` (name from the clients list by fingerprint; unknown → "from a paired phone"); textContent;
  no `ipcCall(`.
- Docs: `api-design.md` §3.10 (the protocol delta above, verbatim), §1.4 labels, §1.6 table rows, §3.8
  coverage row; `content-pipeline-design.md` P6 note; changelog ("Paired phones can see pipeline
  boards and approve, redo or pick stages that wait for you; turn Phone decisions on again to include
  pipeline stages").
**Tests:** static: no `innerHTML`/`ipcCall(` in `pipe_phone.js`; the chip test with a `client:` source
(mutation: match `phone:` → red); the Phone decisions help string mentions "pipeline".

## Security notes

- Approve/redo/pick: signed intents only (domain-separated labels, `sign_key` only, kind = route,
  ids from the path), behind grant + switch (+ re-enable, + chat for Redo) before the signature; never
  the shared token, request auth or MCP. Only `user` gates; every `check` cell and gate change stays
  in the window.
- Freshness: the etag (view_fp over every file hash + status, kind, state, decision verdict and time)
  is recomputed **inside the per-stage lock** that every window and phone writer holds, so nothing can
  land between the compare and the record. Stale → 409 before the nonce is used.
- Reads: allowlist-built, scrubbed when built and sent, names last-component only, app codes instead
  of problem text, files by slot through the preview's checks.
- Fake server (B2): the phone recomputes `view_fp` and `etag` from what it shows and checks the bytes
  it loaded; it can't check files it didn't load (Q4).
- Residual: an agent can still change a stage's status inside the lock window (no file lock); the
  decision stays bound to the hashed bytes, as in the window today.

## Open questions (defaults in force unless the user says otherwise)

1. Re-enable on upgrade: should "All permissions" also offer "include pipeline stages" for switches on
   from before 0.8.0? Default: **yes**, listed in its one confirm.
2. Check stages from the phone (override a fail/warn/none)? Default: **no**, window only (403).
3. Redo needs `chat` as well as `decide`? Default: **yes** (the note reaches an agent as your words).
4. Must the phone download every file before signing? Default: **no**; it checks the files it loaded in
   full and `view_fp` over all hashes; files > 50 MB show "not checked on this phone".
5. Previous takes and role→thread names in the phone view? Default: **not in this wave**.
6. Batch approve on the phone? Default: **no**, one intent per cell.
7. A live test with a real phone? Default: test signer only; one user check after release (Needs you).
8. Version: default **0.8.0** (new intent kinds; the Phone decisions re-enable).
