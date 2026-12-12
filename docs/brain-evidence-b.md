# Brain Part B (window view): evidence

Branch `brain-b` (from `brain-a` 37b4c98). Files: `ui/brain.js`, `ui/test/brain_ui.test.js`, `ui/index.html`,
`ui/app.js`, `ui/app.css`, `src/web.rs`, `src/main.rs`, `src/api/routes.rs`, `src/app/brain_app.rs`,
`src/app/brain_app_tests.rs`, `src/app.rs` (mod line), `src/mcp.rs` (two test lists only).

## Integration wiring (UI action -> route/op -> handler), all wired

| UI action (ui/brain.js) | Route / op | Registered at | Handler |
|---|---|---|---|
| open Brain tab (`app.js` `openBrain`, `renderBrain`), pick Workspace/Central | `GET /api/brain/list?scope=ws\|central` | `src/web.rs` `.route("/api/brain/list")` -> `brain_list` | `App::brain_list_json` (`brain_app.rs`) |
| click a note / wikilink | IPC `brain_note` | same | `App::brain_note_json(&WindowSeal, scope, rel)` (`.md` rel; `brain::guard` inside `Brain::read`) |
| Pin / Unpin | IPC `brain_pin` | `USER_OPS` (main.rs, 21 ops), `user_op` arm; `IPC_COVERAGE` `WindowAlways` | `App::brain_pin_user(&WindowSeal, scope, rel, pinned)` |
| "Commit this workspace's Brain to git" checkbox | IPC `brain_commit` | same | `App::brain_set_commit(&WindowSeal, on)` -> `brain::set_commit` + `ProjectNotes.brain_commit` |
| "Open in Obsidian" (vault, or one note; shown only if the list reports `obsidian: true`) | IPC `brain_open` | same | `App::brain_open_obsidian(&WindowSeal, scope, rel)` -> `brain::obsidian_uri` -> `obsidian_opener()` (`reg.exe` check on click only; rundll32 from `%SystemRoot%`, `CREATE_NO_WINDOW`; `cfg(test)` stub records) |
| script load | `GET /static/brain.js` | `src/web.rs` `BRAIN_JS` const + route; `<script>` in `ui/index.html` | n/a |
| tab pane | `#pane-brain` in `ui/index.html`; `activate()` toggle in `ui/app.js` | n/a | `renderBrain()` -> `makeBrain().mount()` |

The "🧠 Brain" opener sits next to the Brief opener in the orchestrator chat's crumb bar. Nothing launches without a
click: mounting the tab only does the two GETs (a JS test asserts zero IPC on mount).

## Tests

- `cargo build -q` green; `cargo test -q` green (1251 unit + 27 other passed, 0 failed, 29 ignored).
- New Rust: `src/app/brain_app_tests.rs` (list+note both scopes, escapes refused, pin+commit, opener records only an
  `obsidian://open?path=` URI, real opener is rundll32 + no window). `ipc_coverage_is_complete` and the mcp.rs guards
  cover the 3 new ops.
- `node ui/test/brain_ui.test.js` (4 tests), `node --check ui/*.js`.

## Mutations

| # | Mutation | Result |
|---|---|---|
| M-B1 | call `brain_open_obsidian` from a web.rs route (`brain_list`) | RED: `http_api_has_no_route_to_queue_decisions` ("web.rs must not call brain_open_obsidian"); restored, green |
| M-B2 | classify `brain_open` as `V1("x")` in `IPC_COVERAGE` | RED: `v1_has_no_window_only_route` ("brain_open must stay window only"); restored, green. `op.starts_with("brain_")` added to the window-only list |
| M-B3 | `textContent` -> `innerHTML` in the body renderer (`ui/brain.js`) | RED: 2 JS tests fail (XSS text test, wikilink text test); restored, 4/4 green |

Deviations: `Brain` has no `root()` accessor (Part A is closed), so `brain_open_obsidian` builds the root path itself
(`<ws>/.orchestrator/brain`, `<data>/brain`) and still calls `Brain::open` first; Obsidian detection uses
`reg.exe query` (hidden, once, cached) because windows-sys has no registry feature and Cargo.toml isn't Part B's.
Bug caught by the tests on the way: a double store lock in `brain_list_json` (fixed).


## Review round 1 fixes (b243fcf)

1. List/note reads moved to IPC (`brain_list`, `brain_note`), HTTP routes and handlers removed from web.rs. Test
   `no_http_or_v1_route_serves_the_brain_reads` was red first (routes present), green after. Mutation: route
   `/api/brain/list` put back in web.rs -> RED ("web.rs must not serve Brain notes"); restored.
2. `visibility` in `note_meta`; the tab shows it (`brain-vis`, `textContent`; missing = orchestrator-only). JS test added.
3. Reads use `Brain::open_read` (never writes; `None` when the folder is missing). Test `reads_create_nothing`.
   Mutation: list via `Brain::open` -> RED ("a read made .orchestrator"); restored.
4. `reg.exe` runs only when "Open in Obsidian" is clicked (`brain_open_obsidian`); the button is always shown.
5. `Brain::root()` added; `brain_open_obsidian` uses it.
6. Removed `brainBodyParts` global and `state` export.
