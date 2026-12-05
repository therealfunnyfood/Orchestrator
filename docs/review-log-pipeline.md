# Review log: pipeline (content pipelines)

- 2026-12-02 | pipe-a | 34353a6+00a884d | FIX-REQUIRED | slice A (manifest v1, read API, pipeline_update): 0 HIGH, 4 MED (1 dead code), 5 LOW; mutation runs pending (Opus 5.5 medium, fresh)
- 2026-12-02 | pipe-b | 2917035+46a5b93+4bb3fb5 | PASS-WITH-NITS | slice B (P9 preview endpoint, P5 board): 0 HIGH, 1 MED (duplication), 4 LOW; mutations run (Opus 5.5 medium, fresh)
- 2026-12-02 | pipe-a-rr1 | 7c4ab10+34353a6+00a884d | PASS-WITH-NITS | diff-only re-review of the slice A fixes: MED-2, MED-3, LOW-1, LOW-2, LOW-3 closed; MED-1 moved to slice C by the orchestrator (still open there), MED-4 closed by 2917035, LOW-5 noted; 0 new HIGH/MED, 3 LOW; 12 mutations run (Opus 5.5 medium, fresh)
- 2026-12-02 | pipe-ab-rr | 3594612+e47446e | PASS-WITH-NITS | diff-only re-review of the slice A LOWs (A, B, C) and slice B fixes (MED-1, LOW-1..4): all closed; 0 HIGH, 0 MED, 1 LOW (LOW-4's token half not tested); 4 mutations run, all caught (Opus 5.5 medium, fresh)
- 2026-12-02 | pipe-c-rr1 | 32fcc51 (log-only: 3727d6b, 42d0aa9) | FIX-REQUIRED | diff-only re-review of the pipe-c fixes: MED-1a, MED-2..4, LOW-1..3 and pipe-ab-rr LOW-1 closed; 0 HIGH, 1 MED (renaming the file still ends a pending review and loosens user to check), 2 LOW; 12 mutations, 9 caught (Opus 5.5 medium, fresh)
- 2026-12-02 | pipe-c-rr2 | 0e921f2 | PASS-WITH-NITS | diff-only re-review of the pipe-c-rr1 fixes: MED-1, LOW-1, LOW-2 closed; 0 HIGH, 0 MED, 4 LOW (a dismissed orphan entry hides the review when the file returns; full-map guard untested); 4 mutations, 3 caught; 1 probe (Opus 5.5 medium, fresh)

### pipe-a: `git diff 34353a6 00a884d` (9 files): FIX-REQUIRED, 0 HIGH, 4 MED, 5 LOW

Evidence: `cargo build -q` ok; `cargo test -q pipeline` 10 passed, 0 failed; `cargo test -q` 616 passed, 0 failed,
11 ignored. Read: src/pipeline.rs, src/pipeline_tests.rs (path/decision/gate tests), the src/mcp.rs, src/web.rs,
src/tasks.rs, src/vault.rs, ui/app.js hunks; tasks::confined/no_links/prepare; App::ws_of_known, is_command.

Mutations: PENDING, not run to a result. A first attempt in a separate worktree filled the disk (C: had ~2 GB free;
the partial target was deleted) and produced no test results. The orchestrator agreed: run them in orch-pipe with its
existing target once pipe-b is idle, files restored byte-identical. To run (each must make `cargo test -q pipeline`
fail): M1 src/mcp.rs pipeline_ws `app.ws_of_known(key)` → `Some(app.ws_of(key))` (window fallback);
M2 pipeline_ws `if app.is_command(key)` → `if false && …` (expected to SURVIVE, see LOW-1); M2b the tools/call gate
`else if name == PIPELINE_TOOL` → `else if false && …`; M3 src/pipeline.rs:544 loosen check → `if false && …`;
M4 :541 `if s.gate.is_none()` → `if false && …`; M5 :510 `find_decision_key(args)` → `None::<String>`.
By reading the tests: M1 is caught (`!listed("t-ghost")`), M3 (`contains("loosen")`), M5 (`contains("decisions")`).

Checked and holding: (a) the write path is fixed (`.orchestrator/pipelines/<id>.json`, id `[a-z0-9-]` so no `\\?\`,
8.3 `~`, `::$DATA`, trailing dot/space or `..` can reach it); no_links before and after mkdir; rename replaces a link
at `<id>.json` rather than writing through it. check_path refuses `:`, leading `/` `\`, UNC, drive, control chars,
dot/space-only segments. (b) decision-like keys anywhere in the args are refused (ASCII case-folded, nested and in
arrays); on read they are stripped from every `extra`. (d) workspace from ws_of_known only (no window fallback), the
Command chat refused, a `workspace` argument refused by only_keys; HTTP reads the window's workspace only.
(e) 1 MB on read (`take`) and on write (after serialising), item/stage/role/output/choice caps; JSON depth bounded by
serde_json's recursion limit. Side changes: `tasks::prepare` made pub is the checked helper itself (confined +
no_links twice), nothing weaker is exposed; the two cut-scan entries are list caps (`e.truncate(MAX_ERRORS)`,
`ids.truncate(MAX_PIPELINES)`), not text cuts.

MED-1 src/pipeline.rs:536-552 (and design §3, protocol doc docs/content-pipeline-protocol.md:94) — the "never looser"
  baseline is the manifest file itself, which any agent with Write/Edit can change: set `"gate":"auto"` in
  `.orchestrator/pipelines/<id>.json`, or delete the file and recreate the pipeline with the tool, or add a new stage
  id (e.g. `script-2`) with `gate:"auto"`, or drop a stage's `needs` so it no longer waits on a user-gated stage. The
  tool then keeps the looser state. Nothing acts on gates yet (no approve/auto-advance), so this is latent, but the
  protocol doc promises the opposite. — Fix before any gate consumer (P13/P18): keep the gate floor (and the needs
  graph the user saw) in app data keyed by workspace/pipeline/stage, effective gate = stricter of app floor and
  manifest; a stage the app hasn't seen counts as `user`. Meanwhile reword protocol.md:94 to "the tool refuses
  loosening; the app does not trust the file's gate".
MED-2 src/pipeline.rs:406 with :520 — load maps EVERY open error to "no pipeline {id}", and update treats that as
  "create": a sharing violation or access-denied on an existing file makes the tool write a fresh manifest with only
  this call's args over it (all items/stages lost, gates reset to whatever the call says). — Fix: only
  `ErrorKind::NotFound` means absent; other errors return Err (and the window should show them as errors too).
MED-3 src/pipeline.rs:520, :618 (cap gap, brief item e) — nothing limits how many pipelines the tool creates: each call
  with a new id writes another file of up to 1 MB, so disk use is unbounded through the tool; and files past
  MAX_PIPELINES (:433) are silently invisible in the window. — Fix: when `made`, count `*.json` in the pipelines dir
  and refuse at MAX_PIPELINES with a clear error; add a test.
MED-4 src/pipeline.rs:205 — `resolve` is dead code (`#[allow(dead_code)]`, only tests call it). Playbook §5.10: dead
  code is a finding. — Fix: move it into the previews slice that calls it, or the orchestrator records it as accepted.
LOW-1 src/mcp.rs:1645 (pipeline_update_is_scoped_to_the_callers_workspace) — the doc says the Command chat can't call
  it, but the test never calls or lists it with the Command key, so removing the is_command check in pipeline_ws
  (src/mcp.rs:196) would pass. — Add a Command-key case (listed false, call refused, nothing written).
LOW-2 src/pipeline.rs:530, :537, :602, :605 — the tool accepts arbitrary unknown fields in roles, stages, choices and
  check (items and updates use only_keys), so an agent can pre-plant a field a later version might trust. — Use
  only_keys for these in the tool (the file parser can stay forward compatible).
LOW-3 src/pipeline.rs:39 — DECISION_WORDS has no `redo`, `accept`, `select`, `chose`; defense in depth only (the app
  never reads decisions from the file). Related: an agent may set status `done` on a user-gated stage; P5/P13 must
  not show that as approved without an app decision.
LOW-4 src/pipeline.rs:181 (for the previews slice) — check_path accepts Windows device names (`CON`, `NUL`, `COM1`,
  `items/aux/x`) and paths into `.orchestrator/`; resolve is lexical (symlinks/junctions/8.3 inside the workspace
  pass). open_checked must refuse non-regular files, reparse points and the app's own dirs before anything is opened.
LOW-5 src/pipeline.rs:452-456 — TOCTOU: prepare checks for links, then create_new + rename go by path; a junction
  swapped in at `.orchestrator/pipelines` in between redirects `<id>.json` outside the workspace. Needs shell access
  (which can already write anywhere); same pattern as tasks.rs. Note only.

### pipe-b: `git diff 5d8f1c6 4bb3fb5` (commits 2917035, 46a5b93, 4bb3fb5; 8 files): PASS-WITH-NITS, 0 HIGH, 1 MED, 4 LOW

Evidence (detached worktree at 4bb3fb5, shared target): `cargo build -q` ok; `cargo test -q` 629 passed, 0 failed,
11 ignored; `node --check ui/app.js` ok. Read: src/pipeline_preview.rs, its tests, the web.rs/main.rs/pipeline.rs
hunks, v1_media open_attachment/open_on_handle/serve_range/etag/served_dirs, pipeline load/check_path/resolve, the
web.rs token guard and /file, the whole ui/app.js pipelines section, h(). Checked on disk: NTFS does not fold the long s
(U+017F) to `s`, so `.orcheſtrator` is a different folder.

Security verdict: no bypass found. Escape, link-race, `.orchestrator`, other-workspace and range paths are closed: the
path must be listed byte for byte, the handle is opened without following reparse points, nlink is 1, the handle's final
path must equal the requested path (a junction anywhere on the way, root included, is refused), then that final path is
checked under the canonical base. Ranges reuse serve_range (one range, RANGE_MAX); text is capped at 1 MiB and images
at 25 MiB, read with take(max+1). The board puts manifest text only through textContent/properties (h(), title,
value, dataset); class names come from fixed sets; no innerHTML in the section. The route sits behind the shared-token
guard (as /file does, which already reads any media path), is read-only and limited to listed files of the window's
workspace; there is no phone (v1) route. Acceptable. The design §4 says ids, not a client path; a client path matched
byte for byte against the listing gives the same result.

Mutations (each restored, sha256 checked, `git status` clean):
- M1 listed check off (pipeline_preview.rs:118): refuses_a_path_the_stage_does_not_list FAILS. Caught.
- M2 full-under-base off (:137), M3 handle-under-base off (:141), M4 both, M5 base-in-workspace off (:134): all 13
  preview tests pass. These are a second layer: open_attachment's final-path equality refuses the same inputs first.
- M6 final-path equality off (v1_media.rs:221): refuses_junctions_and_symlinks FAILS at :192 (junction inside the
  workspace); the outside junction (:191) is still refused, by the under-base checks.
- M7 M6 + M2/M3/M5 off: FAILS at :191 (junction out of the workspace served). So the under-base checks do work as
  the backup layer; they are only testable in combination.
- DOM: a Node fake-DOM harness (outside the repo) rendered pipeBoard/pipeIssues/pipePreview with `<img onerror>` in
  every manifest field and clicked every file button: 0 HTML sinks; "done · awaiting your review" shown. Mutating the
  note (app.js:4038) to `n.innerHTML = st.note` made the harness FAIL with one innerHTML sink.

Findings:
MED-1 src/pipeline_preview.rs:98-102 and :128-131 (duplication) — key() re-implements v1_media::plain_lower
  (v1_media.rs:136) plus a trim, and :128-131 re-derives the root base that pipeline::resolve (pipeline.rs:205) builds.
  within() at :141 compares base_key (key()) with c.key (plain_lower), so the two copies must stay in step (a drift
  fails closed, but silently breaks previews). — Make plain_lower pub(crate) and reuse it; let resolve hand back its base
  (or add a shared base helper).
LOW-1 ui/app.js:3930 — the open preview is kept when pane.dataset.pid equals the new id, without the workspace: after a
  workspace switch whose first pipeline has the same id, the previous workspace's file stays on screen under the new
  board. — Keep it only if the workspace matches too (store ws in dataset).
LOW-2 ui/app.js:3903-3905 — pipelineChanged re-renders only for the selected pipeline, so a pipeline an agent creates
  or deletes in the same workspace doesn't show in the picker until the tab is reopened. — Re-render on any event for
  the shown workspace (the seq counter already drops stale renders).
LOW-3 src/pipeline_preview_tests.rs:7-11 — tmp() folders (and junction targets) are never deleted; each run leaves
  about 20 folders in %TEMP%. — Add a drop guard that removes them (as local_eval_tests.rs:275 does).
LOW-4 src/web.rs:521-530 (test coverage) — no test calls the route, and the serve() tests pass app_dirs/own as `&[]`, so
  passing `&[]` instead of served_dirs in pipeline_file would pass every test (reasoned from the code; not
  mutation-run). — Add one route-level test: token required, and a listed file in the app's data dir refused.

### pipe-a-rr1: `git diff 4bb3fb5 7c4ab10` (4 files): PASS-WITH-NITS, 0 HIGH, 0 MED, 3 LOW

Evidence (detached worktree of 7c4ab10, CARGO_TARGET_DIR orch-shared-target2, since removed): `cargo build -q` ok;
`cargo test -q pipeline` 27 passed, 0 failed; `cargo test -q` 633 passed, 0 failed, 11 ignored.

Closed: MED-2 (load: only `NotFound` gives "no pipeline", other open errors and a non-file return Err; update
creates only on the exact "no pipeline {id}" string), MED-3 (create refused at MAX_PIPELINES; list counts valid
ids only, which are the only ones the tool can create), LOW-1 (Command-key case: refused, nothing written), LOW-2
(only_keys on roles, stages, choices, check; field lists match the types), LOW-3 (redo, accept, select, chose; a test
pins that no protocol field name matches).

Mutations (each applied alone in src/, `cargo test -q pipeline`, files restored byte-identical with cmp):
M1 pipeline_ws `ws_of_known` → `Some(ws_of)` FAILED (caught); M2 pipeline_ws is_command check off FAILED (caught,
the first review's survivor, now closed by LOW-1); M2b tools/call PIPELINE_TOOL gate off FAILED (caught);
M3 loosen check off FAILED (caught); M4 `if s.gate.is_none()` off at src/pipeline.rs:552 PASSED (survived, see
LOW-B); M5 find_decision_key → None FAILED (2 tests); M7 any open error → "no pipeline" FAILED; M8 create cap off
FAILED; M9 check only_keys removed FAILED; M10 role only_keys removed FAILED; M11 "chose" dropped FAILED.

LOW-A src/pipeline_tests.rs:297 — `update(&tmp("words"), …)` never deletes its temp dir, so each run leaves a
  %TEMP%\orch-pipe-words-* folder (and every test leaks its dir when it panics). — Bind it and remove_dir_all, or a
  drop guard for tmp() (same as pipe-b LOW-3).
LOW-B src/pipeline.rs:552 (test coverage) — "omitting the gate keeps it" isn't pinned: the test only omits the gate on
  a user-gated stage, so M4 survives. Fail-closed (omitted → user, stricter), not a bypass. — Add a case: stage made
  `auto`, then updated with no gate, stays `auto`.
LOW-C src/pipeline.rs:525 (efficiency) — the cap check calls list(ws), which opens and parses up to 100 × 1 MB
  manifests under the global LOCK on every create. Bounded, but counting valid `<id>.json` dir entries is enough.

### pipe-c P13 approve/redo + app-owned gate floor: e6bb86c, c2463c6: FIX-REQUIRED, 0 HIGH, 4 MED, 3 LOW

Reviewer: Opus (high), fresh, did not write it. Evidence (detached worktree of c2463c6, CARGO_TARGET_DIR
orch-shared-target): `cargo build -q` ok; `cargo test -q` 645 passed, 0 failed, 11 ignored; `node --check ui/app.js`
ok. Four scratch tests (not committed, file restored) confirmed MED-1, MED-2 and MED-3 against the real code.

Holds: decisions only in the store, keyed ws|pipeline|item|stage, void on a fingerprint change; pipeline_decide only
in handle_ipc behind WindowSeal, not in USER_OPS, IPC_COVERAGE WindowForNow, no HTTP route (POSTs 404/405 with the
token) and no MCP tool; agents can't dismiss the entry (need_dismiss_agent); "approved"/"verdict" in the file
ignored; redo only to a role thread of the same workspace, else the orchestrator; board UI builds with
h()/textContent, no innerHTML/insertAdjacentHTML; decide goes only via ipcCall.

Mutations (each alone, `cargo test -q pipeline` unless noted, restored byte-identical via git checkout, tree clean):
M1 stale-fingerprint check off FAILED; M2 ratchet takes file gate FAILED (2); M3 effective takes file gate FAILED (3);
M4 first_floor allows "auto" FAILED; M5 need_dismiss_agent pipeline guard off FAILED; M6 need_user "done" pipeline
guard off (`needs` filter) PASSED (survived, LOW-2); M7 redo same-workspace filter off FAILED; M8 decide's
"not user-gated" refusal off PASSED (survived, LOW-2); M9 decide's ready() filter off PASSED (survived, LOW-2);
M10 decision fingerprint match off FAILED (3); M11 IPC_COVERAGE entry removed (`ipc`) FAILED; M12 "pipeline_decide"
string in web.rs (`no_agent_or_http_path_can_decide`) FAILED.

MED-1 src/pipeline_decide.rs:84,120 + src/app/pipeline_app.rs:27,61 (gate loosening, residual of review A MED-1) —
  An agent loosens a user gate with one file edit. (a) Rename the stage (`a` user → `a2` with gate "check"): a new
  id starts at "check", no Needs-you entry, the old floor is orphaned. (b) Keep p.json but set its `id` to a fresh
  value: the floor is keyed by m.id, so every stage gets the first-seen default ("check" if the file says so);
  pipeline_scan and the board use the manifest even though load() reported the id mismatch error. Both confirmed:
  gate "check", 0 open entries. — Fix: key floors (and decisions in cells()) by the file id from load/list, never
  m.id; skip manifests with errors in pipeline_scan/pipeline_board (or treat all stages as "user"); in a pipeline
  that already has a floor entry, a new stage id starts at "user" whatever the file says (only a pipeline's first
  sight trusts "check"). Tests: rename-to-check and id-swap both stay "user" and raise the entry; mutation-run them.
MED-2 src/app/pipeline_app.rs:76 (Needs-you entry suppressed) — `seen` counts any closed entry with the same
  fingerprint, including ones the app closed itself ("no longer waiting"). An agent (or a normal rework loop) moving
  the stage review → working → review with unchanged outputs leaves the board "awaiting" but no Needs-you entry ever
  comes back: the agent has in effect dismissed it. Confirmed: 0 open entries. — Fix: suppress only when the matching
  closed entry was closed by the user (`closed_by == "user"`, e.g. dismissed); app-closed entries don't count. Add
  the toggle case to approve_closes_the_single_entry… and mutation-run it.
MED-3 src/pipeline_decide.rs:156-168 (fingerprint doesn't bind content) — Rewrite the approved file with same-size
  content and restore modified+created times (File::set_times / SetFileTime, one PowerShell line): the cell stays
  "approved" (confirmed), no new entry. Also a final-component symlink or a directory output fingerprints the link/dir
  itself, not what it points to/contains. Design §4 promises "the exact outputs they saw"; the threat (a
  prompt-injected worker swapping an approved output before a later stage/publish reads it, while the orchestrator
  trusts the app's "approved") is exactly what the fingerprint is for, so it's real in wave 1. — Fix: store a
  SHA-256 of each regular file's bytes in the Decision at decide time and re-verify approved cells against it when
  the board/scan reads them (bounded: cap bytes, or hash approved cells only, at a slower cadence than the tick);
  fingerprint any output that isn't a regular, non-reparse, single-link file as "refused" (the preview's rules), so
  it can't be approved. If deferred: say the limit in design §4 and the protocol doc and get the user's OK.
MED-4 src/pipeline_decide.rs:186-189, 257 (dead/dup code) — state()'s `gate` parameter is always "user" (its only
  caller passes the literal), so `if gate != "user"` is dead; board_json re-filters c.decision by fingerprint, which
  state() already did. — Drop the parameter; make Cell.decision carry only the fingerprint-matched decision and use
  it directly in board_json.
LOW-1 src/app/pipeline_app.rs:129,155 — the redo is recorded and the entry closed before send_to_thread, which can
  fail ("a handoff is already queued"): the board says "redo requested", the agent never got the note, the user gets
  an error toast. — Deliver first (or fall back to submit_orchestrator on Err), then record.
LOW-2 (test coverage) src/app/needs_app.rs:572, src/app/pipeline_app.rs:118,121 — M6, M8, M9 survived: nothing pins
  the user "done" refusal on a pipeline entry, decide's refusal on a non-user-gated stage, or on a stage not ready.
  — Add one assert each.
LOW-3 src/main.rs:611-626 — the new pipeline_decide arm was inserted between setting_req's comment ("An agent's
  setting change request…never add an HTTP route for it") and its arm. — Move the comment back above "setting_req".
### pipe-ab-rr: `git show 3594612 e47446e` (diff-only; src/pipeline.rs, pipeline_tests.rs, pipeline_preview.rs, pipeline_preview_tests.rs, api/v1_media.rs, ui/app.js): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

Commits covered: 3594612 (slice A: LOW-A, LOW-B, LOW-C), e47446e (slice B: MED-1, LOW-1, LOW-2, LOW-3, LOW-4).

Evidence (detached worktree of e47446e, CARGO_TARGET_DIR orch-shared-target, since removed): `cargo build -q` ok;
`node --check ui/app.js` ok; `cargo test -q pipeline` 41 passed, 0 failed; `cargo test -q` 647 passed, 0 failed,
11 ignored (the two known-flaky tests passed this run). No new orch-* pipeline/preview folders left in %TEMP% after
the full run (only 5 orch-pipe-* from 18:07, older code's prefix).

Mutations (each restored byte-identical, cmp + clean git status):
M1 within() → `true`: FAILED (within_is_strictly_inside_the_base). M2 route passes `&[], &[]` instead of served_dirs:
FAILED (the_route_refuses_the_apps_data_folder_inside_the_workspace). M3 key() keeps case (strips `\?\`, no
lowercase): FAILED (9 preview tests incl. the route test; fails closed, every preview 404). M4 drop the kept gate
(pipeline.rs:566 `s.gate = None`): FAILED (an_auto_stage_updated_without_a_gate_stays_auto).

Per finding:
- B MED-1 closed. key() == old form (plain_lower = strip `\?\` + lowercase, then trim `\`), same as Checked::key
  (v1_media.rs:219). base_dir() is the old resolve() root logic moved verbatim; preview's base is
  base_dir(...).canonicalize() as before; the extra check_path(root) inside base_dir is a no-op there (resolve() ran it
  one line earlier and returned on error). Serving isolation unchanged (M1-M3).
- B LOW-1 closed: dataset.shown = workspace + "\n" + id; preview kept only on an exact match.
- B LOW-2 closed for creation: every pipeline event for the shown workspace re-renders (seq drops stale renders). Note:
  there is no delete path that emits an event (no tool deletes; a removed file is noticed on the next event or reopen).
- B LOW-3 / A LOW-A closed: tmp() returns Tmp, removed on drop (panics too). Each call gets its own
  `orch-<tag>-<random u64>` folder, so parallel tests can't share or delete each other's folders. Junction targets are
  separate Tmps; std remove_dir_all removes junctions without following them, so drop order doesn't matter.
- B LOW-4 mostly closed: an HTTP route test with the data dir inside the workspace (M2 caught). See LOW-1.
- A LOW-B closed (M4 caught). A LOW-C closed: pipeline_ids() counts valid `<id>.json` names without opening them;
  stricter than before (an unreadable entry now counts toward the cap), fail-closed.

Findings:
LOW-1 src/pipeline_preview_tests.rs:247 (test coverage) — pipe-b LOW-4 asked for "token required" too; the new route
  test always sends the token. The check is the router-wide middleware (web.rs:56), so not a pipeline bug. — Add one
  request without X-Orch-Token to the same test and assert 401/403.

### pipe-c-rr1: `git show 32fcc51` (diff-only re-review of the pipe-c fixes; 14 files): FIX-REQUIRED, 0 HIGH, 1 MED, 2 LOW

Commits covered: 32fcc51 (fixes for pipe-c MED-1..4, LOW-1..3, and the pipe-ab-rr LOW-1 no-token route test). Log-only,
not code: 3727d6b (cherry-pick of ae7b8ac, the pipe-c entry) and 42d0aa9 (pipe-ab-rr entry). Checked 42d0aa9's conflict
resolution: `git diff 3727d6b^ 42d0aa9` is 93 lines added, 0 removed, and both entries are complete. Cosmetic: no blank
line before "### pipe-ab-rr", and pipe-c never had an index line at the top.

Evidence (the pipe-wave1 worktree at 42d0aa9, its own target/): `cargo build -q` ok; `node --check ui/app.js` ok;
`cargo test -q` 655 passed, 0 failed, 11 ignored (both known-flaky tests passed this run). Two temporary probe tests
were added, run and removed (files restored byte-identical by copy, git status clean):
- P1: approve with a cached hash, rewrite the file at the same size, then SetFileInformationByHandle(FileBasicInfo)
  with the original Creation/LastWrite/Change times. Result: times equal = true; the board cell still says
  "approved"; an uncached outputs() gives a different fingerprint. This is finding LOW-1.
- P2: p.json (gate user, status review) is scanned and gets an open entry. Then the file is renamed to q.json with
  `id` "q" and gate "check", and scanned again. Result: entry pipeline:p/i/a is "done", closed by "app"; q has no
  errors, its gate is "check", and it has no entry. This is finding MED-1.

Mutations (`cargo test -q pipeline`, 49 tests; each file restored and its SHA-256 compared to the original):
M1a first_floor ignores known_pipeline: FAILED (renaming_a_user_gated_stage_keeps_the_users_review,
a_new_or_renamed_stage_in_a_known_pipeline_is_the_users). M1b scan floors keyed by m.id instead of the file id:
survived. This is an equivalent mutant: errored files are skipped, so m.id == file id whenever floors are read.
M1c scan, M1d board, M1e decide each accept an errored manifest: each FAILED
(changing_the_id_inside_the_file_gets_no_fresh_floor). M2 `seen` counts app-closed entries: FAILED
(a_review_entry_comes_back_unless_the_user_dismissed_it). M3a fingerprint without the content hash: FAILED (5 tests).
M3b cache ignores the stamp: FAILED (5 tests). M3c cells() approve outputs that have a problem: FAILED
(link_folder_and_missing_outputs_are_refused). M3d decide approves outputs that have a problem: FAILED
(a_linked_output_cant_be_approved). M3e drop open_plain's post-open `within(base, c.key)` recheck
(pipeline_preview.rs:146): survived. This check predates the commit (slice B, moved here verbatim) and backs up the
pre-open check at :142, which open_attachment's link refusal already covers; noted, not a finding. M3f decide uses
the cached hash: survived (see LOW-2).

Per finding:
- MED-1 (a) closed (M1a). (b) is closed for the id written inside the file (M1c-e), but the same outcome is still
  reachable by renaming the file: see MED-1 below.
- MED-2 closed (M2). MED-3 closed for content, links, junctions, hard links, folders, missing files and the size cap
  (M3a-d). open_plain is shared, not copied. Approve rehashes (pipeline_app.rs, cached=false).
- MED-4 closed: state() takes no gate; cells() filters the decision once; board_json reads c.decision.
- LOW-1 closed: a redo is delivered (thread, else orchestrator) before it's recorded. LOW-2 closed (done-refusal,
  non-user gate and not-ready asserts). LOW-3 closed. pipe-ab-rr LOW-1 closed (no-token request gets 401/403).
- Brief (1), the cache: confirmed (P1). Nothing acts on "approved" during that window: "approved: ..." goes to the
  orchestrator only from pipeline_decide, which rehashes. A stale board fingerprint can only make Approve STALE
  (fail-closed). blocked_by is display only, and no MCP tool reads decisions. What the cache does affect: for up to
  10 min the board shows "approved" next to a preview of the new bytes, and no new review entry is raised. LOW-1.
- Brief (2), vault allowlist: the entry is narrow. It is file-scoped (pipeline_decide.rs) plus the exact substring
  `h.update(&buf[..k])`, which occurs once. The bytes go only to SHA-256, and only the hex digest leaves the function.
- Brief (3), renaming the file: disagree that it's "the same as a new pipeline". Creating a pipeline doesn't end a
  pending review; the rename does, closed by the app with no user action, and it loosens user to check. MED-1.
- Brief (4), the test app: setup() matches v1_test_app except that the data dir sits beside the workspace (needed:
  outputs inside the app's dirs are refused) and phone_feed is not set (unused here). Removed asserts were replaced by
  the same or stronger ones in cells()/board terms; no test was weakened.

Findings:
MED-1 src/app/pipeline_app.rs:88-89, src/pipeline_decide.rs:102-106,120 (gate loosening / lost review). An agent that
  can write the workspace renames .orchestrator/pipelines/p.json to q.json and sets `id` "q" and gate "check". The
  scan closes the user's open review of p ("done", by "app", "no longer waiting for review"). q is a pipeline the
  app has never seen, so its stage starts at "check" and gets no entry. This is the pipe-c MED-1(b) outcome with one
  more step (P2). Deleting p.json, or any error in it, also closes the open entry, but an error is temporary (MED-2
  brings the entry back). — Fix: in pipeline_scan, don't close an open entry whose pipeline file is now missing or
  has errors. Leave it open, re-texted as "<file> was removed, renamed or broken while <item>/<stage> waited for your
  review", so only the user closes it. Optionally (a design call for the orchestrator): in a workspace that already
  has floors, a new pipeline file starts every stage at "user". Test: P2 as a regression; the p entry must stay open.
  Update changing_the_id_inside_the_file_gets_no_fresh_floor's "all not open" assert to match.
LOW-1 src/pipeline_decide.rs:39,318 (cache, display only). A swapped file whose Creation/LastWrite/Change times are
  reset (SetFileInformationByHandle FileBasicInfo; P1) keeps "approved" on the board, and holds back a new review
  entry, for up to 10 min. Nothing proceeds on it (see brief (1)). — Fix: in pipeline_scan (already on a blocking
  thread every 30 s), hash cells that hold an approved decision without the cache, and keep the cache for the board
  and for awaiting cells. Or add the file id (FileIdInfo) to the stamp and cut CACHE_AGE to about 60 s. Add P1 as a test.
LOW-2 src/app/pipeline_app.rs:142 (test coverage). M3f survived: no test pins that Approve hashes without the cache.
  With M3f, P1 plus an Approve carrying the board's fingerprint would approve bytes the hash never saw. — The P1-based
  test from LOW-1, ending in an Approve that must be refused STALE, kills it.

### pipe-c-rr2: `git show 0e921f2` (diff-only re-review of the pipe-c-rr1 fixes; 7 files): PASS-WITH-NITS, 0 HIGH, 0 MED, 4 LOW

Commits covered: 0e921f2.

Evidence (the pipe-wave1 worktree at 0e921f2, its own target/): `cargo build -q` ok; `cargo test -q pipeline` 52 passed,
0 failed; `cargo test -q` 658 passed, 0 failed, 11 ignored. No UI change (node --check not needed). Files restored by
copy and SHA-256 checked after every mutation and the probe; git status clean.

Mutations (`cargo test -q pipeline`):
- M1 pipeline_scan always closes a not-waiting entry (`if true || good...`): FAILED
  (changing_the_id_inside_the_file_gets_no_fresh_floor, renaming_the_pipeline_file_keeps_the_review_and_the_users_gate).
- M2 pipeline_floors ws_known forced false: FAILED (renaming_the_pipeline_file_keeps_the_review_and_the_users_gate).
- M3 full floor map returns unratcheted `Floors::new()` (the old code): survived. See LOW-2.
- M4 cells() ignores `recheck` (scan uses the cache): FAILED (a_rewrite_with_every_time_reset_is_caught_by_the_scan_and_by_approve).
- Probe P1 (temporary test, removed): p/i/a open entry; p.json renamed to hidden.txt; scan re-texts the entry; the
  user dismisses it; hidden.txt renamed back to p.json; scan. Result: board i/a "awaiting", 0 open entries. LOW-1.

Per finding:
- MED-1 closed. A missing/broken file no longer closes the entry (M1); a file the app hasn't seen in a workspace with
  floors is all "user" (M2); the full-map branch now ratchets with ws_known=true (correct by reading, untested: LOW-2).
  Agents can't close it: need_dismiss_agent and the agent "done" path refuse kind "pipeline" (needs_app.rs:571, :787;
  the test asserts the dismiss refusal); the only app close (pipeline_app.rs:101) needs the file to load cleanly.
  ws_key prefix match is exact (the key separator `|` can't occur in a Windows path).
- LOW-1 (rr1) closed: the scan rehashes approved cells uncached (M4); the stamp adds volume serial + FileIdInfo, so a
  file swapped in by rename misses the cache (test asserts the id changes only with a rename). A rename keeps no
  approval: decisions are keyed by file name and item/stage, and fingerprints are rehashed from the new handle.
- LOW-2 (rr1) closed: the times-reset test ends in Approve with the board's cached fingerprint, refused STALE.
- Rename/swap with preserved times or file id: an in-place rewrite keeps the id and times (the accepted <=30 s board
  window, asserted); a rename-in changes the id. Neither reaches an approval: Approve always rehashes.
- No new dup/dead code at MED or above.

Findings:
LOW-1 src/app/pipeline_app.rs:104-112 (lost review entry, nothing approved). The orphan re-text keeps
  `pipeline.fingerprint`. If the user dismisses the "p.json was removed, renamed or broken" entry and the file comes
  back with the same outputs, `seen` (closed_by user + same fingerprint, :115-116) suppresses a new entry: the stage
  waits on the board with no Needs-you entry (P1). An agent can stage this (rename away, wait for the dismissal, rename
  back). Fail-closed for approval. Fix: on re-text also set `x.pipeline["fingerprint"] = Value::Null` (so the dismissal
  doesn't count as having seen those outputs); add P1 as a test.
LOW-2 src/app/pipeline_app.rs:36-41 (test coverage). M3 survived: no test fills the floor map, so the "full map is all
  user" guard the commit claims isn't pinned. Fix: a test with MAX_FLOOR_PIPELINES dummy keys and a file gate "check"
  that must come out "user" (or make the cap injectable for the test).
LOW-3 src/app/pipeline_app.rs:107-112 (cosmetic). An open orphan entry keeps the "was removed, renamed or broken" text
  and details after the file comes back and the stage waits again (the open entry counts as seen; the text is never
  restored). Fix: restore the normal tldr/details when the ref is waiting again.
LOW-4 src/pipeline_decide.rs:169 (consistency). effective()'s no-floor fallback still uses `!floors.is_empty()`, so it
  would give "check" where ratchet now gives "user". No app path reaches it now (every caller ratchets first, the full
  map too); make it return "user" outright, or note why it can't be reached.

### pipe-c-rr3: `git show d52612a` (diff-only re-review of the pipe-c-rr2 LOW fixes; 4 files): PASS-WITH-NITS, 0 HIGH, 0 MED, 1 LOW

Commits covered: d52612a.

Evidence (the pipe-wave1 worktree at d52612a, its own target/): `cargo build -q` ok; `cargo test -q` 660 passed,
0 failed, 11 ignored. Each mutated file restored and checked byte-identical (sha1 equal to the pre-mutation file,
git hash-object equal to the HEAD blob; git diff empty).

Mutations:
- M1 drop `x.pipeline[fingerprint] = Value::Null` on the orphan re-text: FAILED
  (a_pipeline_file_that_comes_back_gets_a_normal_open_entry, at the dismiss-then-return probe).
- M2 effective() no-floor branch back to `first_floor(.., !floors.is_empty())`: FAILED
  (the_gate_floor_survives_an_edit_a_recreate_and_stripped_needs).
- M3 (extra, rr2 LOW-2) full-map branch ratchets with ws_known=false: FAILED (a_full_floor_map_makes_every_stage_the_users).

Per finding:
- rr2 LOW-1 closed: the orphan re-text nulls the fingerprint; a waiting cell fingerprint is always a string, so a
  user-dismissed orphan never suppresses a new entry. Probe pinned by the new test (M1).
- rr2 LOW-2 closed: full floor map gives user, nothing stored (M3).
- rr2 LOW-3 closed: the open entry gets the normal tldr, empty details and the current info back. Side effect (fine):
  an open entry now also follows a fingerprint change while open, so a later dismissal suppresses only those outputs.
- rr2 LOW-4 closed: effective() with no floor entry is user (M2). first_floor is still used by ratchet (not dead).
- No new agent path: the scan only re-texts or raises entries; the only close still needs the file to load and the
  stage to no longer wait. Agent dismiss of kind pipeline is still refused (unchanged). No dup/dead code at MED or above.

Findings:
LOW-1 src/pipeline_decide.rs:151-152 (stale doc). effective()'s doc comment still says a stage with no floor entry
  gets the first-seen default; it now gets user outright (as the inline comment at :169 says). Fix: update the doc line.

## Coverage reconciliation (2026-12-02, release 0.7.2-7)

The entries above use headings for pipe-c, which tools/release-check.ps1 does not parse. Mapped by ancestry (`git rev-list`, all on the pipe-wave1 line merged at 627cacc) and by each entry's "Commits covered" line, not by commit messages. A FIX-REQUIRED original shows the verdict of the re-review that closed it.

- 2026-12-02 | Coverage reconciliation (pipe-c P13) | e6bb86c c2463c6 | PASS-WITH-NITS | covered by review at review-log-pipeline.md:146 (FIX-REQUIRED, 4 MED 3 LOW); closed via :238 pipe-c-rr1 (FIX-REQUIRED, 1 MED 2 LOW), :309 pipe-c-rr2 (PASS-WITH-NITS, 4 LOW) and :357 pipe-c-rr3 (PASS-WITH-NITS, 1 LOW, closed by be89fd0)
- 2026-12-02 | Coverage reconciliation (pipe-c fixes) | 32fcc51 | PASS-WITH-NITS | covered by review at review-log-pipeline.md:238 (pipe-c-rr1, FIX-REQUIRED, `git show 32fcc51`); its MED and 2 LOWs closed by 0e921f2 at :309 (PASS-WITH-NITS)
- 2026-12-02 | Coverage reconciliation (pipe-c-rr2 LOWs) | d52612a | PASS-WITH-NITS | covered by review at review-log-pipeline.md:357 (pipe-c-rr3, `git show d52612a`, 3 mutations caught); its LOW-1 closed by be89fd0
- 2026-12-02 | pipe-c-rr4 (fresh Opus 5.5 diff-only review, release coverage) | be89fd0 | PASS | 0 HIGH, 0 MED, 0 LOW. One doc line in src/pipeline_decide.rs:153: effective() now says a stage with no floor entry is "user", fail-closed, which matches the code at :160-170 (`None => "user"`). Closes pipe-c-rr3 LOW-1. Comment only, so no tests or mutations needed; none run.
- 2026-12-05 | review-plan-w3 | 0962b05 | FIX-REQUIRED | Fresh Opus 5.5 plan review of docs/pipeline-wave3-plan.md, 0 HIGH, 4 MED, 6 LOW. Seams: 20+ grepped on main, all match (pipeline_app.rs 81/87/145/186/223/246/264/287/314, pipeline_decide.rs 47/359/403/30, pipeline_eta.rs 18/43/102, pipeline_preview.rs 92/111/130/183, v1_media.rs 31/366, pipeline.rs 39/97, store.rs 255-265, web.rs 26-28/91-93/120-121/533/548, main.rs 787-789, routes.rs 308-327/396-399, mcp.rs 1711/1807/271, app.js 4390/4405/4470/4481/4489/4494/4510/4558/4568/4611, index.html 131-133, app.css 812/823/837). Slices own disjoint files; test modules wire via `#[path]` in each slice's own file, so app.rs isn't shared. MED-1 (plan:78-79, S0 step 2): batch "pick" reuses `ipcCall("pipeline_pick"` at ui/pipe_decide.js:76, but that call is inline in a click handler, so Slice 1 would have to add a second pick send site or edit pipe_decide.js, which it doesn't own. Fix: S0 also adds `pipePick(...)` as the single pick send site, plus a static test "exactly one ipcCall(\"pipeline_pick\"" with a mutation. MED-2 (plan:57-58 and 114-118): pipeline_app.rs:264-270 sends the redo to the agent BEFORE decide_record, and the take is copied after it, so a fast agent rewrites the outputs first and the take is usually dropped. Fix: copy right after decide_checked and before the send, best-effort and ignoring errors, with a per-take size cap. MED-3 (plan:114-125): takes are checked against the fingerprint only when written. serve_take never rehashes, so a later swap of a take file (same name, regular, one link, inside the folder) is served as the "previous take". Fix: store per-file SHA-256 in take.json, rehash from the handle on serve (else 404), add a test and a mutation, and state the threat boundary (anyone who can write app data). MED-4 (plan:49,65,102-110,157-158,180-187): listed security tests with no mutation: S0's pipeline_archive seal/not-a-tool/coverage test, the queue route GET-only check, the no-innerHTML/no-ipcCall static tests (Slices 1 and 3), and Slice 4's open-cap 20 and stale/unknown id refusals. LOW-1 (plan:64): mcp.rs:1828 include_str!s only pipeline_app.rs, but pipeline_archive lives in pipeline_status.rs; name that file in the seal assertion and add `.pipeline_archive(` to the web.rs/src/api scan. Consider WindowAlways, since archive is board view state. LOW-2 (plan:89): gating A only on the FIRST output loading is weaker than design §4 "approve the exact outputs they saw"; gate on every shown output. LOW-3 (plan:68-71): Slice 3's ownership list omits pipeline_preview_tests.rs (only it edits that file after S0). LOW-4 (plan:152-153): P10 uses the eta work-time median, but design P10 says "median time there" (the wait). Label it plainly or say so. Also, the head hook runs before rows exist (app.js:4481), so archived rows must be counted from extras.status, not CSS. LOW-5 (Q4, plan:212-213): "last 5 typed reasons" adds localStorage scope that isn't in Slice 1's spec or tests; keep built-in chips only for now. LOW-6: Slice 2 (takes store, serve_take, LCS diff, contact sheet, lightbox, 7 tests, 5 mutations) is tight for ~90 steps; split P14 off if it runs long, and add live tests for Slices 2 and 4. Security otherwise sound: no new decide path (queue is GET), thumbs come from open()'s handle, covers go through the stage that lists them, stalls are filtered by same_path and use app numbers only. Models are right: HIGH only on S0 and Slice 1. Open questions 1, 2, 3, 5, 6 and 7 are sensible.
- 2026-12-05 | rereview-plan-w3 | 0962b05 2d6e758 | FIX-REQUIRED | Fresh Opus 5.5 diff-only re-review of docs/pipeline-wave3-plan.md (`git diff 0962b05 2d6e758`), 0 HIGH, 3 MED, 3 LOW. Fixed: MED-1 (S0 adds `pipePick` in app.js; pipe_decide.js:76 calls it; one-send-site test plus mutation), MED-3 (per-file sha256 in take.json, rechecked from the handle on every serve, test plus mutation), MED-4 (mutations added for the archive seal/row/route, the queue route's get-only, innerHTML in Slices 1/3/5, the 20 cap and the id check), LOW-1, LOW-2 (every output and choice file must load), LOW-3, LOW-5/Q4. LOW-4 relabelled "usual work" (Q8 is a sensible default). MED-2 partly fixed: the copy now runs before the send at pipeline_app.rs:264. It runs on spawn_blocking (main.rs:327), so it never touches the UI thread, and a failure keeps no take. Still open: NEW MED-A (plan:83-86): the 1 GB eviction and the 90-day / "pipeline no longer in the file" prune happen "on the next write", i.e. inside pipeline_take, which now runs BEFORE the redo note is sent. Scanning every take.json, loading manifests and deleting files adds unbounded delay to a redo. Fix: split it into a copy (before the send, ≤ 50 MB, checking the size from the handles before copying anything) and a tidy step after decide_record (or spawned), plus a test that a redo with a full 1 GB takes folder still sends right away. MED-B (plan:85-86, pre-existing, missed in the first review): "keeps the take only if [the copies] give the decision's fingerprint" can never pass on a stage that also has audio/video (not kept, Q2) or a file over the cap, because the fingerprint covers every output, so P12 silently never works there. Fix: check each copy's SHA-256 against decide_checked's `c.out.hashes[i]` for the same path (the per-file sha256 already goes into take.json), plus a test on an image+audio stage. MED-C (plan:162-164): Slice 5's static tests have no .rs home. Slice 5 owns only ui/pipe_sheet.js, and mcp.rs, pipeline_preview_tests.rs and pipeline_queue_tests.rs belong to S0, Slice 3 and Slice 1, so it can't land its test or its mutation without touching another slice's file. Fix: S0 creates the module stub (e.g. a `#[path]` pipe_sheet_tests.rs wired from web.rs), or the test moves into S0's mcp.rs UI test. LOW-a: the plan doesn't say where the archived rows come from. The head hook runs before rows exist (app.js:4481), so it should read extras.status.archived. LOW-b: S0 should keep at least one line between the five CSS anchors, or merges whose hunks touch adjacent anchors will conflict. LOW-c: Slices 2 and 4 still have no live test, and the take threat boundary (anyone who can write app data, take.json included) isn't stated. Slice 5 otherwise shares no files with the others, and its URLs go through the pipePreview rule only.
- 2026-12-05 | rereview2-plan-w3 | 0962b05 2d6e758 ed544b8 | PASS-WITH-NITS | Fresh Opus 5.5 diff-only re-review 2 (`git diff 2d6e758 ed544b8`), 0 HIGH, 0 MED, 3 LOW. Fixed: MED-A (the take step is bounded: ≤ 50 MB, no eviction, prune or walk, then send, then decide_record, then `pipeline_takes_tidy` on a background thread, one at a time; there is a test that a full 1 GB folder doesn't delay a redo, and a mutation that moves eviction into the take step), MED-B (a per-file SHA-256 from the source handle while copying, the copy re-read and matched, never the stage fingerprint; there is a mixed image+audio test and a mutation that compares with the fingerprint), MED-C (S0's `src/app/pipe_sheet_tests.rs` stub with a mod line in app.rs, owned by Slice 5; `include_str!("../../ui/pipe_sheet.js")` resolves from src/app/), LOW-a (counts from extras.status.archived, null before Slice 4 merges), LOW-b (3 blank lines between the CSS anchors), LOW-c (live tests for Slices 2 and 4; the threat boundary is stated). No new FIX-REQUIRED issue. LOW-1 (plan:139-142): the copy's hash isn't tied to decide_checked's `c.out.hashes[i]`, so if a file changes in the milliseconds between decide_checked and the copy, the "previous take" holds bytes the user never redid. It's display only; passing `c.out.hashes` into pipeline_take and dropping a mismatching file would close it. LOW-2 (plan:139, 146-148): take.json `{paths, exts, sha256, at}` has no ws/pid/item/stage, so the tidy step can't tell which pipeline a take (a hashed folder name) belongs to when pruning "pipelines no longer in their file"; add those fields. LOW-3: tidy runs alongside a new take's copy. The takes it evicts or prunes are old ones by rule, but say that it skips folders with no take.json or a take.json younger than a minute. All three are accepted without another round, per the brief.
- 2026-12-05 | review-w3-s0 | 365beb0 | PASS-WITH-NITS | Fresh Opus 5.5 review of the wave-3 seam commit vs docs/pipeline-wave3-plan.md S0 + Security notes. 0 HIGH, 0 MED, 1 LOW. S0 matches the plan: pipeSend/pipePick are the single send sites in app.js (pipe_decide.js:76 calls pipePick); redo order is take → send → decide_record → tidy (pipeline_app.rs:268-288); PIPE_HOOKS.redo runs after the textarea is built; data-item/stage/st and the CSS contract comment are in; five module stubs (header only) are served, have script tags and are in the mcp.rs:1711 list; CSS anchors have 3 blank lines; the queue/takes/status stubs are empty and their *_tests.rs + pipe_sheet_tests.rs files exist; pipeline_archive is in the main.rs arm, routes.rs WindowForNow, the never-a-tool list and the seal test (which reads pipeline_status.rs). Deviations OK: (1) pipeline_queue/serve_take pub(crate) are read-only, needed by web.rs; (2) thumb keeps the IMAGE_MAX 413, reached only after open()'s checks pass, so it is no oracle and matches full size; (3) the_gate_menu_and_picks_go_over_ipc_only is no weaker: it still pins the pick args (via pipePick's exact body), bans pipeline_pick in every other module (now 7) and allows exactly one in app.js. The redo-order test is deferred only implicitly: Slice 2's tests (plan:159-162, take bytes from before the redo; tidy after decide_record) cover it, and S0 stubs can't test it. LOW-1 src/mcp.rs:1730-1735: the one-send-site test matches only the exact spelling `ipcCall("pipeline_decide"`. My mutation `ipcCall('pipeline_decide', ...)` in ui/pipe_review.js stayed green (931 pass). Pick has a bare-substring ban per module, decide doesn't. Fix: ban the bare "pipeline_decide" in every non-app.js module, as pick does. Mutations (all red unless noted): second ipcCall("pipeline_decide") in pipe_review.js; second ipcCall("pipeline_pick") in pipe_decide.js (2 tests red); thumb built from open_plain without listed (3 thumb tests red); pipeline_archive referenced from a web.rs route (seal test red; calling it directly can't even compile, WindowSeal is private); routes.rs row dropped (ipc_coverage_is_complete red); seal dropped from the signature + main arm (red); seal weakened to `&impl Sized` in pipeline_status.rs only (red at the status-file assertion); single-quoted decide site (survived, LOW-1). Baseline cargo test: 931 passed, 0 failed, no warnings.
- 2026-12-05 | rereview-w3-s0 | 365beb0 6095eef | PASS-WITH-NITS | Fresh Opus 5.5 diff-only re-review of `git show 6095eef` (src/mcp.rs only). LOW-1 fixed: the bare names "pipeline_decide" / "pipeline_pick" may appear once each across all ui/*.js, in app.js, and pipeSend / pipePick's whole bodies are pinned (CRLF-normalised). The test is stricter than before, nowhere weaker: the bare name covers every quoted form, and ui/ has no subdirs; index.html's only inline script sets window.ORCH. Mutations: `ipcCall('pipeline_decide', ...)` in pipe_review.js red; `ipcCall(\`pipeline_pick\`, ...)` as a second site inside app.js red (count 2). A built name, `ipcCall("pipeline_" + "decide", ...)` in pipe_review.js, survived (95 pipeline tests pass). No substring test can catch that, and the plan's Slice 1/3 "no ipcCall in the module" tests plus the server's WindowSeal remain the guard. New LOW src/mcp.rs:1733-1734: the comment claims "a built string" can't slip past. It can; reword it (e.g. "whatever the quotes; built names are caught by each module's no-ipcCall test"). Files restored from copies, git status clean.
- 2026-12-05 | review-w3-s1 | b79312e | FIX-REQUIRED | Fresh Opus 5.5 review of Slice 1 (P17 batch review, P19 redo chips) vs docs/pipeline-wave3-plan.md Slice 1 + Security notes. 1 HIGH, 2 MED, 3 LOW. Matches the plan otherwise: no new decision op (pipe_review.js decides only via pipeSend/pipePick; no ipcCall, innerHTML, method: or other /api/ path); the queue is GET-only, takes no workspace from the request and lists only clean manifests' awaiting cells (effective gate) of the window's workspace; keys are ignored in input/textarea/select/contenteditable, on e.repeat and with modifiers; "Changed, review again" shows when an entry's fingerprint changed between renders; chips are a frozen literal; redo notes must be non-empty after trim and ≤ 2000 (maxLength; the server enforces pd::MAX_NOTE). The load-gating code is sound as far as it goes: images count on load, media on loadedmetadata, text on the pre's content mutation; refused files are replaced and never count; unpreviewable types never count; Approve/pick check PR.ready. HIGH-1 ui/pipe_review.js:221-227: pipeReviewSend clears PR.busy in finally before the queue reload has rendered, while PR.ready and PR.items still hold the entry just decided. An A or 1-9 pressed in that gap sends again for the same entry with its old fingerprint. The server accepts it: decide_checked only checks the manifest status and the fingerprint, and decide_record is last-wins. So R, Send redo, then a quick A (meant for the next entry) records "approved" over the redo the agent has already received, and a double click on "Send redo" sends the note twice. That breaks the "one call in flight" guard. Fix: set PR.ready = false when the call starts, and keep PR.busy until pipeReviewLoad has rendered (`.finally(async () => { await pipeReviewLoad(); PR.busy = false; pipeReviewButtons(); })`), with a test. MED-2 ui/pipe_review.js:115-168, 180-190: no test covers "A/pick off until every file loaded". My mutation (PR.ready forced true, and `can = !PR.busy`) stayed green (10/10). A static test is feasible: PR.ready is set true only at `if (--left === 0)` and `if (!left)`, `can` is `PR.ready && !PR.busy`, approve and pick return on `!PR.ready`, pipeReviewWatch calls done only from load, loadedmetadata or the text mutation, and `left` = outputs + choice paths. MED-3 ui/pipe_review.js:194-218 duplicates pipeDecide's redo form at ui/app.js:4592-4610: the textarea, the 2000 literal, the placeholder, Send/Cancel and the PIPE_HOOKS.redo loop. Fix: one shared pipeRedoForm helper in app.js used by both. app.js is outside Slice 1's files, but no other slice edits it, so this needs the orchestrator's OK. LOW-4 ui/pipe_review.js:133-152, 187-191: pick buttons are shown and enabled on a stage with a problem. The board hides them (pipe_decide.js:57), and the server refuses ("can't approve"), so the user only gets a confusing toast; guard on it.problem. LOW-5 ui/pipe_review.js:90-92: an image or media file closed through pipePreview's own Close before it loaded still counts as loaded (no isConnected check, unlike the text path); use `() => el.isConnected && done()`. LOW-6 src/mcp.rs:1733-1736: the comment overclaims. Only pipe_review.js has a no-ipcCall test today. The plan gives one to pipe_board.js (Slice 3) and pipe_sheet.js (Slice 5) only, none to pipe_compare.js (Slice 2). pipe_status.js (Slice 4, pipeline_archive) and pipe_decide.js (pipeline_gate) legitimately call ipcCall, and WindowSeal admits window code, so it doesn't catch a built name. Proposed: "A name built from parts ("pipeline_" + "decide") isn't seen here. The seal admits window code, so review must catch it; pipe_review.js, pipe_board.js and pipe_sheet.js also ban ipcCall outright." Mutations (CARGO_TARGET_DIR = builder's target, filter pipeline_queue::tests + one_ui_send_site, baseline 10 pass): needs lookup without the same_path workspace filter → red (the_queue_lists_only_awaiting_cells_of_the_given_workspace); pipeSend replaced by ipcCall("pipeline_decide", ..) in pipe_review.js → red (2 tests); queue route get(..).post(..) → red (route test); A load-gating removed (PR.ready = true unconditionally plus can = !PR.busy) → SURVIVED (MED-2). Each file restored from its copy; git status clean.
- 2026-12-05 | review-w3-s3 | d656358 | PASS-WITH-NITS | Fresh Opus 5.5 review of Slice 3 (P8/P10/P11) vs docs/pipeline-wave3-plan.md Slice 3 + Security notes. 0 HIGH, 0 MED, 2 LOW. Matches the plan: `Item.cover` is kept only if `plain_path` and listed by one of this item's own stages (pipeline.rs:279-287), else dropped to `ignored` with a reason, never an error; no new route: the board fetches it via `pipeline_file` with the first stage that lists it and size=thumb, and `open` still checks that stage's list (cover test: other stage / "" / unknown → 404, thumb or full). pipe_board.js: only h()/textContent/properties, no HTML sink, no ipcCall; filters kept per `S.pipe.ws|pid`, stale stage/role values reset; strip says "usual work", skips extras.status.archived, marks the max-waiting stage. Builder additions are safe: `pipeline_update` accepts `cover` (opt_str: non-string is an error, like title), the cover is checked by the same normalize after this call's updates, the reply appends "; not kept: …", and the protocol doc + tool schema say so; `lenient_str` turns a non-string cover in the file into a drop, not a parse failure. No dup/dead code. LOW-1 src/pipeline.rs:119+281: a non-string cover in the file is reported as "isn't a plain relative path"; "isn't a string" would be more accurate. LOW-2 ui/pipe_board.js (page hook, f.focus): typing focus is restored after a live refresh only if the removed input doesn't fire blur; harmless if it does (focus just isn't kept). Mutations (files copied, restored, git status clean): accept any plain path as cover (2 tests red); `open` accepts a path listed by any stage of the item (cover-served test red); listed check over all items' stages (ignored-with-reason test red); innerHTML of item.title in pipe_board.js (static test red). Baseline: 16 cover tests and 100 pipeline tests pass.
- 2026-12-05 | rereview-w3-s3 | d656358 4cffe3e | PASS | Fresh Opus 5.5 diff-only re-review of `git show 4cffe3e`. LOW-1 fixed: `cover_in` (serde rename "cover", any JSON type, skip_serializing) is the only reader of the file's cover. `cover` is skip_deserializing and the only one written. `normalize` (pipeline.rs:274-278) moves a string into `cover`, so a valid cover goes through the same plain-path and listed checks as before. Any other type is ignored with "isn't a string"; null is no cover. It isn't dead or duplicate: `parse` is the only place a Manifest is deserialized outside tests, and it always normalizes, so `update` never sees a leftover `cover_in` that could overwrite a cover the tool sets. lenient_str is gone. LOW-2 fixed: PIPE_SEARCH records the search box's key and caret on focus/input/keyup/mouseup/select. Document focusin/pointerdown on anything that isn't the search box clears it; those listeners only clear and never focus. Focus is restored only to the same ws|pid's own new search box, and only if the user hasn't focused or clicked elsewhere since. No HTML sink was added (the static test still passes). Mutation: reverting the non-string reason to "isn't a plain relative path" turned the ignored-with-a-reason test red; the file was restored from a copy and git status is clean. Baseline: 100 pipeline tests pass.
- 2026-12-05 | review-w3-s2 | b97bfb9 d4bcdd3 e714ce1 2a81332 | FIX-REQUIRED | Fresh Opus 5.5 review of `git diff 494c2f8 w3-s2` (P12 previous takes), 0 HIGH, 1 MED, 5 LOW. Sound: names rebuilt from the take.json index with an allowlisted ext (kept_max before the join), never the client path; every open on the handle (open_attachment: no reparse point, one link, final path = the path) plus `within` the canonical takes folder; per-serve SHA-256 recheck; folder = sha256(decision_key → ws_key|pid|item|stage)[..32]; take runs first in the redo branch (pipeline_app.rs:270), bounded, no eviction/walk; tidy after decide_record on one background thread per folder, skips folders younger than FRESH; same 404 everywhere; UI textContent only, no decision op. Outside files: pipeline_preview.rs kind_of/key/headers → pub(crate) are pure helpers, minimal, widen nothing; vault.rs allowlist entry is one file + the exact `decision_key(ws, pid, item, stage))[..32]` expression, not a blanket exemption; app.css adds 6 rules only under `/* pipe: compare */`. MED src/app/pipeline_takes.rs:72 — `Take::is_for`'s folder-name binding (take.json must key to the folder it's in) is a guard with no test: reviewer mutation (name check → `!name.is_empty()`) passes all 15 pipeline_takes tests. Without it a leftover `.old-`/`.tmp-` folder that has a take.json (remove_dir_all of the aside fails while a served file is open) is kept by the tidy as a live take until 90 days, and a take folder copied under another cell's name is served as that cell's → add a test: a `<name>.old-x` folder with a valid take.json, aged, is pruned by tidy; a cell folder holding another cell's take.json lists nothing and serves 404. LOW src/app/pipeline_takes.rs:208-216 — eviction deletes paths gathered during the scan; a redo that replaces that cell's folder in between loses its new take → recheck the folder's freshness (or take.json `at`) just before remove_dir_all. LOW src/app/pipeline_takes.rs:257 — when a new take isn't kept (> 50 MB, copy mismatch, or the swap fails), the cell's older take stays and is offered as "previous take" though it's two redos old → drop dest when a redo keeps no take, or say so in the UI. LOW docs/live-test-w3-s2.md:26 — rereview2 LOW-1 (tie each copy to decide_checked's `c.out.hashes[i]`) isn't implemented; "hash taken from the copy instead of the source handle (LOW a)" is a different property (MED-B). Accepted without a round per rereview2, but don't label it closed. LOW src/app/pipeline_takes_tests.rs:118-119 — fake_take's doc mentions a `who` parameter that doesn't exist. LOW src/pipeline_preview.rs:50,100,160 + src/pipeline_preview_tests.rs:6,34 — edits in Slice 3's files (minimal; possible import-line conflict at Slice 3's merge). Red-first was skipped; builder's mutations judged real: re-run by reviewer (each from a saved copy, restored, git status clean): serve by client path RED (4 tests), drop `within` RED (open_inside unit test only; integration paths are already caught by the final-path check), drop per-serve recheck RED ("edited on disk"), own: membership `position(..)?` → `unwrap_or(0)` RED ("not in take.json"), own: is_for name check dropped SURVIVES (the MED). Baseline full `cargo test -q`: 951 passed, 0 failed, 26 ignored. Not run: live instance, clippy.
- 2026-12-05 | rereview-w3-s1 | b79312e 654af8b 7686980 | PASS-WITH-NITS | Fresh Opus 5.5 diff-only re-review of `git diff b79312e 654af8b` plus the merge. The merge adds nothing of its own: `git show --cc 7686980` shows only the review-log conflict with both sides kept, and `git diff 494c2f8 7686980 --stat` lists only Slice 1's files plus that log. All six findings are fixed. HIGH-1: pipeReviewSend sets PR.ready = false and busy before call(), and clears busy only after `await pipeReviewLoad()` has drawn, then refreshes the buttons. Busy clears in one place. A close during the call lets the load return early and busy still clears. Approve, pick and redo all return while busy, and a second "Send redo" click is refused. MED-2: approve_and_pick_wait_for_every_file_to_load and a_decision_keeps_review_busy_until_the_queue_has_reloaded are static tests of the gating. MED-3: one pipeRedoForm in app.js, used by pipeDecide and pipeReviewRedo. The duplicate is gone, and the 2000 limit and the hook loop now exist once. LOW-4: no pick buttons, and pipeReviewPick returns, on a stage with a problem; there is a test. LOW-5: shown() checks isConnected for every kind of file. LOW-6: the mcp.rs comment uses the proposed wording. New LOW-7 src/app/pipeline_queue_tests.rs:262-272: the watch test requires the right listeners but doesn't forbid extra ones. My mutation `el.addEventListener("error", shown, { once: true })` in pipeReviewWatch stayed green (94/94). In practice it is harmless, because pipePreview's earlier onerror replaces the element first and shown() sees it disconnected. Fix: pin the count of "shown" in pipeReviewWatch (6), or assert it has no "error". Mutations (filters pipeline_queue::tests, one_ui_send_site, pipe_decide, pipeline_; baseline 94 pass): A gating removed (ready set unconditionally plus can = !PR.busy) → red (approve_and_pick_wait_for_every_file_to_load); busy cleared before `await pipeReviewLoad()` → red (a_decision_keeps_review_busy…); `PR.ready = false` dropped from pipeReviewSend → red (same test); an error listener calling done() → red (done count); an error listener calling shown → survived (LOW-7). Files restored from a copy each time; git status clean.
- 2026-12-05 | rereview2-w3-s1 | b79312e 654af8b 7686980 feb24a9 | PASS | Fresh Opus 5.5 diff-only check of `git diff 23cab41 feb24a9` (src/app/pipeline_queue_tests.rs, +4 lines, test only). LOW-7 fixed: approve_and_pick_wait_for_every_file_to_load now pins "shown" to exactly 6 occurrences in pipeReviewWatch (the definition plus the five loaded paths) and asserts the function contains no "error". Nothing was weakened. Mutation: `el.addEventListener("error", shown, { once: true })` in pipeReviewWatch, which survived the last review, is now red (test line 274). Baseline: 94 pass. The file was restored from a copy; git status is clean.
- 2026-12-05 | rereview-w3-s2 | b97bfb9 d4bcdd3 e714ce1 2a81332 7c7da9c 3179c91 | PASS-WITH-NITS | Fresh Opus 5.5 diff-only re-review (`git diff 763cfa1 7c7da9c`, Slice 2 files; the rest of that range is main's S1 merge). Merge 3179c91 adds nothing of its own: `git diff b72b0ce 3179c91 --stat` lists only Slice 2's files plus the review-log line from 763cfa1. All findings CLOSED. MED is_for: new tests the_tidy_prunes_leftover_folders_even_with_a_valid_take_json (aged `.old-x`/`.tmp-y` copies with a valid take.json are pruned, the cell's own take stays) and a_folder_holding_another_cells_take_lists_nothing_and_serves_404; the reviewer's mutation (name check → `!name.is_empty()`) now fails both. LOW eviction race: pipeline_takes.rs:226 rechecks `fresh` on symlink_metadata just before remove_dir_all (eviction_skips_a_folder_rewritten_after_the_scan, via a cfg(test) seam). LOW stale take: pipeline_takes.rs:273-276 removes take.json first, then the cell folder, when a redo keeps none (a_redo_that_keeps_no_take_drops_the_older_one, mismatch and audio-only). rereview2 LOW-1 built: write_take requires sha == decide_checked's hash (pipeline_takes.rs:142); a_file_changed_after_the_decision_check_keeps_no_take. fake_take doc fixed; live-test doc no longer calls LOW-1 closed by the copy-hash mutation. pipeline_app.rs:270: `outputs.iter().zip(&c.out.hashes)` lines up, because stage_outputs pushes exactly one hash per listed output, in order, before any choice-file hashes (pipeline_decide.rs:266-286, 298), which zip drops. A refused/too-large/unreadable output has hash "" and so keeps no take (fails closed). hashes can't be shorter than outputs by construction, so zip's silent truncation can't happen. NIT (not counted): an explicit `hashes.len() >= outputs.len()` guard would make that fail closed by code rather than by construction. LOW src/app/pipeline_takes.rs:275 — `remove_file(dest.join(META))` follows a junction planted at dest (could delete a take.json elsewhere); no gain for a same-user writer, and remove_dir_all itself doesn't follow; a symlink_metadata is_dir && !is_symlink check first would close it. Mutations (saved copy, restored, git status clean): is_for name check dropped RED (2 new tests); `sha != *seen` check dropped RED (a_file_changed_after_the_decision_check_keeps_no_take). Full `cargo test -q`: 968 passed, 0 failed, 26 ignored. Not run: live instance, clippy.
- 2026-12-05 | rereview2-w3-s2 | b97bfb9 d4bcdd3 e714ce1 2a81332 7c7da9c 3179c91 e3e6001 | PASS | Fresh Opus 5.5 diff-only check (`git diff 4fd85ce e3e6001`). LOW pipeline_takes.rs:275 CLOSED: the old take is removed only if symlink_metadata(dest) is a plain_dir (is_dir && !is_symlink; Rust's Windows is_symlink covers name-surrogate reparse points, junctions included). New test dropping_an_old_take_never_follows_a_junction_at_the_cell_folder; reviewer mutation (guard → `if true`) RED ("take.json was removed through the junction"), restored from a saved copy, git status clean. The tidy is unchanged: plain_dir is the same `is_dir() && !is_symlink()` expression it used before, moved into a function. NIT CLOSED: pipeline_app.rs:272 passes no files (so no take) when hashes < outputs; untested, acceptable as a nit. `cargo test -q pipeline_takes`: 21 passed, 0 failed. Not run: full suite, live instance.
- 2026-12-05 | review-w3-s5 | 317725a 173578a | FIX-REQUIRED | Fresh Opus 5.5 review of `git diff badf404 w3-s5` (P14 contact sheet). Display-only holds: no HTML sinks, no fetch/IPC, no Approve/Redo/Pick, the one capture keydown listener is added when the lightbox opens and removed in close (every way out goes through close). pipeFileUrl (app.js:4640) is the one file-URL rule; pipePreview, pipe_board.js:41 (the only board change) and the sheet use it; thumbs carry item+stage+size=thumb, lazy; the button shows at >= 4 images (plan). CSS only under `/* pipe: sheet */`. MED ui/pipe_sheet.js:23-28 — the box reset + header + Close is copied from pipePreview (app.js:4646-4652) and pipeCompare (pipe_compare.js:94-98), now the third copy — add a pipePreviewHead(box, title) helper in app.js and use it here and in pipePreview (compare can follow). LOW src/app/pipe_sheet_tests.rs — the >= 4 threshold has no test (PIPE_SHEET_MIN = 1 stays green) — pin `const PIPE_SHEET_MIN = 4;` and the `imgs.length < PIPE_SHEET_MIN) return` guard. LOW ui/app.css:890 — z-index 1000 is outside the app's overlay scale (dialogs 40, toasts 60, lightbox 70, setup 80) and covers the first-run setup screen — use about 75. Mutations (saved copy, restored, git status clean): M2 fetch of /api/sessions RED (2 tests), M6 Approve button + pipeSend in the lightbox RED, M1 innerHTML caption RED, removeEventListener dropped RED, thumbs without size=thumb RED, thumb stage "" RED, board src hand-built /raw path RED; PIPE_SHEET_MIN=1 SURVIVED (LOW above). Full `cargo test -q`: 972 passed, 1 failed (local_eval a_stuck_run_is_stopped_at_the_limit…, a timing test; passes alone and this branch doesn't touch local_eval), 26 ignored. Not run: live instance (relied on docs/live-test-w3-s5.md), clippy.
- 2026-12-05 | rereview-w3-s5 | a2b661d 317725a 173578a | PASS | Fresh Opus 5.5 diff-only re-review (`git diff c519133 a2b661d`). MED CLOSED: pipePreviewHead(box, title) (app.js) does exactly what the three copies did (empty + unhide the box, div.pipe-preview-h with span.mono title and button.btn.sm Close that empties and hides it); pipePreview, pipeSheet and pipeCompare call it with their previous titles; pipe_compare.js changed only those lines (`when` is now computed before the box is emptied, which has no effect); the sheet still appends the header before the grid. New test preview_box_header_is_built_once. LOW threshold CLOSED: pipe_sheet_needs_four_images pins `PIPE_SHEET_MIN = 4` and its guard. LOW z-index CLOSED: 75. Mutations (saved copy, restored, git status clean): PIPE_SHEET_MIN=1 RED (pipe_sheet_needs_four_images); hand-built header in pipeCompare RED (preview_box_header_is_built_once). Full `cargo test -q`: 975 passed, 0 failed, 26 ignored. Not run: live instance, clippy.
- 2026-12-05 | review-w3-s4 | e4359ee 665d803 | FIX-REQUIRED | Fresh Opus 5.5 review of `git diff b72b0ce w3-s4` (merge 665d803 adds nothing of its own: the diff vs main is only S4's 7 files). Seal holds: pipeline_archive is only in main.rs's IPC arm with `WindowSeal(())`, routes.rs WindowForNow, not USER_OPS, not an MCP tool; S0 test `no_agent_or_http_path_can_decide_a_pipeline_stage` covers it. Stall: is_stall checks kind + ref prefix + same_path; ref_id is app-only (agents' need_heads_up never sets it); text is ids + app numbers; priority "today" (no phone push); no agent message. Decision (a) built as stated (`Some("skipped") => true`): an agent CAN skip a user-gated stage and make the item archivable, impact nil: pd::state gives a skipped cell "" (never awaiting), so archive hides no pending review, and the user still clicks. Decision (b) built as stated and tested (first look, kept across scans, file `started` ignored). `percentile` pub(super) is minimal; CSS only under `/* pipe: status */`; no dup/dead code >= MED. Mutations (8, hidden, BelowNormal, files restored, tree clean): M1 finished check dropped, M2 item-id check skipped, M3 same_path dropped, M4 MIN_RUNS dropped, M5 still-finished dropped, M6 done user-gated needs no approval, M8 pipeline_archive in USER_OPS: all killed. M7 SURVIVED (pd::effective gate swapped for the manifest's `s.gate`). Baseline 52 passed. Findings: MED-1 src/app/pipeline_status.rs:176: the finished check's user gate comes from `pd::effective` (user floors), but no test sets a user floor, so regressing to the manifest gate passes every test; such a regression lets an agent mark a floor-raised stage done and the user archive (hide) an item still awaiting review in Needs you, against the Security note. Fix: add a test that raises stage b to gate "user" with `pipeline_set_gate(&test_seal(), ...)`, marks it done, and asserts archive is refused and `finished` is empty until b is approved; confirm M7 is killed. LOW-2 ui/pipe_board.js:77-90 (builder-flagged gap, confirmed): "n of m items match" counts archived rows, which are hidden unless search text is set. Fix: at :115 pass `new Set(Array.isArray(one.extras?.status?.archived) ? one.extras.status.archived : [])` as `arch` to pipeApplyFilter; in it `const live = f.q.trim() ? rows : rows.filter((tr) => !arch.has(tr.dataset.item));`, count `shown` only for rows that pass and are in `live`, and print `${shown} of ${live.length} items match`. LOW-3 ui/pipe_board.js:88 vs ui/pipe_status.js:57-61: every filter change sets `.pipe-show-archived` to `!!f.q.trim()`, undoing the user's "n archived · show" toggle while its label still says "hide"; the toggle also resets on every re-render. Fix: keep the show state in PIPE_FILTERS (e.g. `f.showArch`) and toggle with `!!f.q.trim() || f.showArch` in one place. Not reviewed: no live run by me (builder's live notes read only); full cargo test not run (filtered: pipeline_status, seal, route).
- 2026-12-05 | rereview-w3-s4 | e54e20d b480421 7925675 e4359ee 665d803 | FIX-REQUIRED | Fresh Opus 5.5 diff-only re-review of `git diff 6d53e7f w3-s4` minus main (S4-only files per `git diff badf404 w3-s4`). MED-1 fixed: `a_stage_the_user_gated_must_be_approved_too` raises b through `pipeline_set_gate`; M7 (manifest gate for `pd::effective`) re-run, now RED at pipeline_status_tests.rs:257; files restored, tree clean. LOW-2 fixed: count over `live` (archived rows only while search text is set). LOW-3 fixed: `pipeFilterOf` replaces the two default filter objects, `pipeShowArch` (pipe_board.js:56-62) is the one place that sets `.pipe-show-archived` and the label; the button lookup works (wrap's parent is the page, which holds the bar). Merge b480421: no log entry lost (union of both parents' 63 entries present, no conflict markers). Baseline pipeline_status 18 passed. NEW MED-4 src/app/pipeline_status_tests.rs:347-348: the assert matches a two-line JS snippet with a literal LF, but `include_str!` reads the file as checked out, and this repo checks out CRLF (core.autocrlf=true in the main tree, `git ls-files --eol`: ui/app.js w/crlf; pipe_board.js is w/lf here only because the builder wrote it). Proven: the same test run against CRLF copies of pipe_board.js/pipe_status.js goes RED, so it fails in the main tree after merge. Fix: split it into two single-line asserts (`const on = !!f.q.trim() || !!f.showArch;` and `wrap.classList.toggle("pipe-show-archived", on);`), or compare against `board.replace("\r\n", "\n")`. Preview flake: `preview::build_tests::an_agents_upload_is_checked_and_staged` passed 3/3 alone; it asserts the process-global `preview::cloud::busy()`, so it can race other cloud tests in the parallel suite; S4 touches no preview code and can't cause it. local_eval stuck-run not checked.
- 2026-12-05 | rereview2-w3-s4 | 938ffac e352014 e54e20d b480421 7925675 e4359ee 665d803 | PASS | Fresh Opus 5.5 diff-only check of `git diff 3f223e8 938ffac` (pipeline_status_tests.rs only). MED-4 fixed: the two-line snippet is now two single-line asserts, and the comment-stripping join uses "\n"; the pipeline_status tests run against CRLF copies of ui/pipe_board.js and ui/pipe_status.js pass (18/18), files restored, tree clean. Merge e352014 (main 94501d3, Slice 5): its tree equals `git merge-tree --write-tree 938ffac 94501d3` except docs/review-log-pipeline.md; the log is the exact union of both parents (66 entries, 0 lost, 0 duplicated, no conflict markers). S4 + S5 coexist: S5's pipe_board.js hunk (thumb src via pipeFileUrl) is disjoint from S4's filter/archive code; app.css keeps S4 rules under `/* pipe: status */` and S5's under `/* pipe: sheet */`. Full `cargo test -q` on e352014: 993 passed, 0 failed, 26 ignored (hidden, BelowNormal).
- 2026-12-05 | review-plan-w4 | dbbdebc | FIX-REQUIRED | Fresh Opus 5.5 plan review of docs/pipeline-wave4-plan.md; details in docs/review-plan-w4.md. Anchors match main except `pipeline_timing` (a store field); ≤3 parallel, stubs per slice, seals/routes/USER_OPS/opener stub sound, mutation lists present, Opus HIGH only on S0-S3 (justified). HIGH-1 S3 P28: canonical path is `\?\C:\…` (Explorer rejects it) and explorer.exe splits on commas while check_path allows `,` → strip `\?\`, refuse `,;"` and `/`-led components, test + mutation. MED-2 S1 needs protocol doc + mcp.rs:280 check text, owned by S2 → S0 writes both. MED-3 S1 also changes decide_checked fingerprint, pipeline_decide override note, scan tldr (pipeline_app.rs:120), and takes hash order → widen ownership, add check-cell Redo take test. MED-4 P20 migration missing (Q9): old check stages without `pass` start blocking, finished/archived items un-finish, Needs-you/push burst → document, pre-S1 manifest test, batch first-scan notify. MED-5 S3 parallel with S2 but checked_dir is an Err stub → S0 implements checked_dir. MED-6 P3: young file skipped + unchanged dir mtime cached → never taken → no cache when something was skipped. MED-7 P3: up to 50k plain-file checks per scan, also after every pipeline_update → per-scan budget, reuse preview plain-file check, lock the cache. LOWs 8-14: decide_record moves d; Windows device names (con/nul) pass check_id; fold newlines/escape `|!()` in report; per-item time from started/finished; agent replace vs re-add; prune trail files; /api/open also runs `cmd /c code` (web.rs:467). Not run: no code built or tested (plan review).
- 2026-12-05 | rereview-plan-w4 | dbbdebc dc6ed37 | PASS-WITH-NITS | Fresh Opus 5.5 diff-only re-review of `git diff c87d3f7 dc6ed37 -- docs/pipeline-wave4-plan.md`. All 14 closed: HIGH-1 S0 `shell_safe` (no `\?\`, `,;"`, control chars, `/`-led components) used by P28 and both /api/open Explorer branches, tests + mutations; MED-2 S0 writes protocol:56 + mcp.rs:280 text; MED-3 S1 owns decide_checked 188-220, the Approve branch, tldr 120, evidence hash in the fingerprint only (hashes stay output-aligned, takes test + mutation); MED-4 Q9 + changelog + pre-S1 manifest test; one push per scan confirmed in pipeline_cast.rs:53, and Q9 "set the stage to auto" is valid (pipeline_set_gate takes looser gates); MED-5 `checked_dir` real in S0 (pipeline_dir.rs + own tests), round A fully parallel; MED-6 mtime+pending cache, young-file test + mutation; MED-7 1,000-check budget, names already in outputs skipped, open_plain reused, one Mutex per workspace; LOWs 8-14 folded in as proposed. /api/open fix sound: no `cmd /c`, code.cmd/.exe resolved to an absolute file and run with args, metachar refusal before spawn (fail closed), static "no \"/c\" in web.rs", repro-first. New LOW-15 web.rs:412: `base` is client-given, so `resolve_path` can return a relative path (e.g. starting with `-`) that `code -g`/explorer would read as a switch; refuse a non-absolute (no drive letter) path before any spawn. New LOW-16 S2: the `<app data>/pipeline-watch/` files of removed pipelines are never pruned; reuse S0`s prune hook (`good` list) as S5 does for trails. Accepted, cheap to fold into S2/S3 briefs. Not run: plan review only.
- 2026-12-05 | review-w4-s0 | 3405f94 | FIX-REQUIRED | Fresh Opus 5.5 review of main..w4-s0 against docs/pipeline-wave4-plan.md S0. MED-1 src/app/pipeline_dir.rs:40-47: the reparse walk starts below the base, so a `root` that is itself a junction pointing elsewhere inside the workspace is never checked; the canonical base-in-workspace check passes, and the module doc's "no link or junction from the base down" and "nothing in .orchestrator" claims fail. Proven with a probe test (not committed): root `studio` = junction to `<ws>/.orchestrator`, output_dir `pipelines` -> Ok(`<ws>\.orchestrator\pipelines`). Fix: walk `root`'s parts too (start at ws, root parts then rel parts) and add that probe as a test that must fail without the fix. LOW-2 src/app/digest_app.rs:75-79: `since` is read before `digest_last = now()`, but a failed send restores `held` and not `digest_last`, so the next digest's pipeline line misses the window. Fix in S4: keep the line's own "since" mark, or restore it on a failed send. Rest OK: signatures match the plan (shell_safe pub(crate) re-exported, also refuses UNC/relative/`-`; agreed); decide_record calls the trail hook with &d before the insert; watch before observe; trail/watch prune after the stall prune; create refuses an existing or broken id under the LOCK; opener is a cfg(test) recording stub, and the real explorer.exe spawn runs shell_safe; protocol/mcp.rs wording as in the plan; one test stub per slice; routes, never-a-route list and seal test extended. Dead-code warnings only on the agreed seams. `cargo test -q` (shared target): 1007 passed, 0 failed, 26 ignored. Mutations (scripted, each restored), red: reparse walk, base canon check, whole canon check, plain_path/device names, app dirs, is_dir, keep `\?\`, UNC refusal, comma, drive-letter rule, `/` component, item-exists, create only_new guard, seal dropped (compile error), routes row dropped, open_folder->WindowForNow, real opener under cfg(test) (compile error), open_folder in USER_OPS, open_folder as /api route. Survived, both accepted as redundant defense in depth: dir-in-base canonical half (unreachable after plain_path + walk without a race) and the item check_id (the item must already be in the manifest). Symlink test really ran (symlinks can be created on this machine).
- 2026-12-05 | rereview-w4-s0 | 3405f94 2536744 | PASS | Fresh Opus 5.5 diff-only re-review of `git diff 3405f94 2536744 -- src/` (2536744 touches only pipeline_dir.rs + pipeline_dir_tests.rs). MED-1 fixed: the reparse walk now starts at the workspace and covers `root`'s parts, then `output_dir`'s; the canonical check moved into `contained()` unchanged in logic (base in workspace, folder in base, key + within). The expectation change in root_junction_leaving_the_workspace_is_refused ("leaves the workspace" -> "link or junction") is legitimate, not a weakening: the same case is still refused, now by the earlier walk, and the canonical check it used to cover has its own direct test (contained_refuses_a_base_or_folder_outside_after_links_resolve, including the prefix-sibling case). New root_junction_inside_the_workspace_is_refused covers the MED-1 repro (root junction into .orchestrator, and a junction deeper in a multi-part root). Mutations (each restored), all red: root parts not walked; walk from the base (old code); contained() without base-in-workspace; contained() without folder-in-base (survived in review-w4-s0, now red); reparse refusal dropped. Full `cargo test -q` on 2536744 (shared target): 1009 passed, 0 failed, 26 ignored. LOW-2 (digest `since` after a failed send) stays with S4.
