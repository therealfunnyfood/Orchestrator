# Review log: pipeline (content pipelines)

- 2026-12-02 | pipe-a | 34353a6+00a884d | FIX-REQUIRED | slice A (manifest v1, read API, pipeline_update): 0 HIGH, 4 MED (1 dead code), 5 LOW; mutation runs pending (Opus 5.5 medium, fresh)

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
