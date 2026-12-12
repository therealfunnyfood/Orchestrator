# Plan: Brain (task-19), a notes vault per workspace + one central

Plan only (no build), rewritten 2026-12-10 for the **new base**: main = tag v0.8.2 (`2e32b4f`) + the 7 ui-bugs
commits (`63fe684`…`3c7ed94`) + docs (`docs/main-split-audit.md`). Every file, line range and signature below was
re-checked on that tree (detached worktree at v0.8.2 + the 7 cherry-picks per audit §4; no cargo). The parked 0.9.0
shared-workspace work (`park-090`) is not on this line, so this plan has **no `src/share/*` and no guest scoping**.
Design input: `docs/research-second-brain.md`.

User decisions (12-10 00:03, unchanged): name **Brain**; workspace Brain **gitignored by default**, per-workspace
toggle; **threads write only their own workspace's Brain**; only orchestrators and the user pin or write central; tidy
**weekly + when over budget**, always an **approve-the-diff card**; lessons/brief/rules/tuning **migrate into pinned
notes**, old tools stay as wrappers (closes task-12).

## TL;DR

- 6 parts: **A** core library → **B** window view, **C1** agent tools + spawn recall, **C2** injection + wrappers +
  migration (B/C1/C2 in parallel) → **D** tidy → **E** integration, audit, docs, live E2E → **R** release prep.
- Every builder Sonnet in its own worktree; every part review **Opus medium**; mutation checks on the path guard,
  secret refusal, write scoping and window-only ops. No auth/pairing/signing/crypto touched, so no HIGH review.
- **Ship as v0.8.3** from main (the 0.8.x line). 0.9.0 keeps its name for the parked shared-workspace release.
- From T0 = "go": **likely T0+11:30, worst T0+16:00** to "ready, say release" (T0 01:00 → 12:30 / 17:00).
- Cost ≈ **$145 likely** ($110-190) at API rates; week 40% → ~50% (worst ~54%); each 5h window it spans ~25-35%.

## Code facts on the new base (v0.8.2 + ui-bugs)

| What | Where |
|---|---|
| UI tools (every session) | `src/mcp.rs:14-185` `fn ui_tools() -> Value`; last entry `batch_tool()` at `:184` |
| Orchestrator tools | `src/mcp.rs:517` `fn thread_tools()`; `save_lessons` def `:633`, `save_tuning_notes` `:647`, `save_project_notes` `:691` |
| Batch lists | `src/mcp.rs:216` `BATCHABLE: [&str; 12]` (read-only only; its enum is the batch schema), `:223` `NEVER_BATCH: [&str; 27]` |
| Tool allowlist (60) | `src/mcp.rs:243-255` `MCP_TOOL_ALLOWLIST: [&str; 60]`; test `mcp_tool_set_is_exactly_the_allowlist` `:2073` |
| Dispatch | `src/mcp.rs:903` `async fn call(app: &Arc<App>, key: &str, name: &str, args: &Value) -> Result<String, String>`; `spawn_thread` arm `:962-1000` (task sent `:996` `app.send_to_thread(n, task, "orchestrator", vec![], false)?`); `save_lessons` `:1364-1375`; `save_tuning_notes` `:1430-1435`; `save_project_notes` `:1436-1446` |
| Per-session gate | `src/mcp.rs:1477-1501` `fn may_call(app, key, name)` (non-orchestrator allow list `:1490`); `:1504-1527` `fn session_tools(app, key) -> Vec<Value>`; `:1535` `batch_one` |
| HTTP static tests | `src/mcp.rs:2011` `http_api_has_no_route_to_queue_decisions` (fn list web.rs must not call), `:2048` `http_api_has_no_route_that_acts_as_the_user` (route list + `handle_ipc must handle` op list `:2063`) |
| Window ops | `src/main.rs:128-130` `USER_OPS: [&str; 18]`; `:132` `async fn user_op(seal: &WindowSeal, app, msg) -> Result<Value, String>`; `notes_user` `:242`, `lessons_user` `:248`; `:297` `WindowSeal(())`; `:344` `handle_ipc(app, body)`; need buttons `"need"` arm `:760-768`; mod list `:10-53`; 30 s loop `:1020-1030` (`schedule_tick`, `business_tick`, `needs_tick`) |
| IPC classification | `src/api/routes.rs:248` `IPC_COVERAGE`; tests `ipc_coverage_is_complete` `:393` (parses every `"op" =>` arm and `USER_OPS` in main.rs), `v1_has_no_window_only_route` `:406` |
| App mod list | `src/app.rs:16-78` (`mod …_app;` lines) |
| App ctor | `src/app.rs:475-593` `pub fn new(paths: Paths, token: String) -> Arc<App>` |
| Window state JSON | `src/app.rs:722` `state_json_in(ws)`; project notes object `:732-745` (brief/rules/tuning/lessons `:736-737`) |
| Prompt sections | `src/app.rs:2994-3034` `fn notes_sections(&self, ws: &str) -> Vec<(String, String)>` (Command → `command_lessons()`) |
| Housekeeping (lesson sort) | `src/app.rs:2060` call; `:3078` `housekeeping_note`, `:3108-3175` `housekeeping_text` |
| Thread prompt | `src/app.rs:3193` `thread_prompt(&ThreadRow)`; `:3205-3215` `fn worker_prompt(&self, ws: &str) -> String` (rules block) |
| Writers | `src/app.rs:3222-3360` `pub fn save_lessons(&self, key, from: Option<&str>, l: Lessons) -> Result<String,String>`; `:3771-3779` `pub fn save_tuning(&self, ws, tuning)`; `:3987-4000` `pub fn save_notes(&self, ws, brief: Option<&str>, rules: Option<&str>)` |
| Schedules | `src/app.rs:4696` `schedule_tick` (business workspaces only, so tidy gets its own tick) |
| Limits | `src/app.rs:6714-6720` `LIMIT_*`; `Lessons<'a>` `:6724` |
| Prompt-cache test | `src/app.rs:7421` `system_prompts_stay_byte_identical_as_live_stats_change` (must pass unmodified) |
| Command chat | `src/app/command_app.rs:99` `is_command_ws`; `:460-475` `command_lessons()` |
| Needs | `src/app/needs_app.rs:287` `need_add(Need) -> String`; `:522` `need_user(by: &api::By, action, id, ws, v)` (reachable by window **and** phone/v1); window-only precedent `:660` `preview_build_decide(_seal: &WindowSeal, …)`; `Need` struct `src/needs.rs:21` |
| Store | `src/store.rs:153` `Store` (`lessons :201`, `dev_lessons :208`, `business_lessons :210`, `lessons_scoped :213`); `:412-425+` `ProjectNotes` (`brief, rules, tuning, lessons, lesson_scope, kind`); `:493` `notes(ws)` |
| Path guards | `src/tasks.rs:190-205` `confined(root, rel)` (always under `root/.orchestrator`), `:213-227` `no_links(root, path)`, `:231-250` `prepare(root, rel)` (writes `.orchestrator/.gitignore` = `*\n`, `create_new`, refuses links); junction helper for tests `:965-975` |
| Redaction | `src/vault.rs:45` `redact(s)` replaces **saved vault values only** (no shape detection); `:95` `redact_clip(s, Shape, Cut) -> (String, usize)` |
| Opener precedent | `src/app/pipeline_export.rs:32-50` `Opener` + `opener()` (cfg(test) stub `record`), `explorer_exe()` from `%SystemRoot%`; `:74` `pipeline_open_folder(_w: &WindowSeal, …)` |
| HTTP | `src/web.rs:96-185` `router`; static JS consts `:23-40`, routes `:100-117`; `open_url` `:824-840` (HTTP-reachable, so not reused) |
| UI | `ui/index.html:83-92` panes, `:130-144` script tags; `ui/app.js:517` tab label, `:570-595` `activate()`, `:600` `openBrief`, `:1392` `renderBrief()`, `:1749` `needCard(v, o)`; JS tests run as `node ui/test/<x>.test.js` |
| Data dir / uninstall | `src/config.rs:309` `paths.data_dir` (`ORCH_HOME` in tests); `src/uninstall.rs:50` delete-data prompt text |
| Release | `Cargo.toml:3` `version = "0.8.2"`; `CHANGELOG.md` top; `tools/guard/release.py`, `tools/release-check.ps1`, `docs/review-log-release.md` |

New facts vs the old plan: (1) `vault::redact` only masks saved secrets, so Part A adds a **secret-shape detector**;
(2) `tasks::confined` is hard-wired to `.orchestrator/`, so A generalises it (no copy); (3) every new window op must
be classified in `src/api/routes.rs` `IPC_COVERAGE`; (4) `need_user` is phone-reachable, so tidy approval is a
separate window-only op; (5) `schedule_tick` is business-only, so tidy gets `brain_tidy_tick` in the 30 s loop.

## Design choices (2 lines each)

1. **No watcher, no new crate.** In-memory BM25 index rebuilt when a stamp (file count + newest mtime) changes, checked
   per search/read. Files are the source of truth; edits made in Obsidian are seen next call.
2. **Core budgets sized to today's data:** workspace pinned core 4500 tokens, central 2500 (chars/4). Over budget →
   tidy trigger, never a silent cut.
3. **Migration = one pinned note per legacy field** (lossless; tidy proposes splits later). Wrappers **dual-write** note
   + store field for this release, so a downgrade to 0.8.2 still works. Notes are the source for injection.
4. **Tidy's model pass is the orchestrator:** the app sends it a deterministic report; it answers with
   `brain_tidy_propose`, which makes the card. No new model runner.
5. **Window reads over token GETs, scoped like `/api/state`:** `/api/brain/*` serve only the window's current workspace
   + central, read-only (same exposure as `/api/state`, which already returns brief/rules/lessons). Writes are IPC.
6. **Secrets are refused, never saved redacted:** saved vault values (`vault::redact`) + generic shapes (PEM private
   key, AI-provider API-key prefixes, GitHub token prefixes, cloud access-key IDs, chat-app bot tokens, JWT, and
   `password|token|secret|api_key = <16+ chars>`; exact patterns live in `brain.rs`, fixtures built at runtime).

## Layout and format

```
<data_dir>/brain/                  central: Command chat + orchestrators read/write; threads read
<ws>/.orchestrator/brain/          workspace: gitignored by default (.orchestrator/.gitignore = "*")
  INDEX.md  BRAIN.md  log.md   decisions/ how-to/ gotchas/ rules/ facts/ people/ glossary/ archive/
```
Note = YAML frontmatter (`title, type, tags, created, updated, source, confidence, pinned, expires, supersedes`) + body.
File = `<type folder>/<slug(title)>.md` (`[a-z0-9-]`, ≤80). Agents never pass a write path. `BRAIN.md` is neutral
generic text (no user, machine, path or project name). Migration map: `Store.lessons` → central "Lessons about the
user"; `dev_lessons`/`business_lessons` → central, tagged `dev`/`business`; `ProjectNotes.brief/rules/tuning/lessons` →
workspace "Project brief" (fact), "Project rules" (rule), "Tuning notes" (how-to), "Project lessons" (gotcha).

## Parts

### Part A: core library (Sonnet builder, Opus medium review). Worktree `orch-brain-a`, branch `brain-a`

Files: `src/brain.rs` (new), `src/brain_tests.rs` (new), `src/main.rs:10-53` (`mod brain;` one line),
`src/tasks.rs:186-227` (generalise), `src/store.rs` (fields only: `Store` after `:213`, `ProjectNotes` after `:425`),
`src/uninstall.rs:50` (prompt text: "…conversations, project notes and Brain notes").

`src/tasks.rs` change (behaviour-neutral, existing tasks tests untouched and green):
```rust
pub fn confined_under(base: &Path, rel: &str) -> Result<PathBuf, String>; // body of today's confined, base-relative
pub fn no_links_under(base: &Path, path: &Path) -> Result<(), String>;    // body of today's no_links
pub fn confined(root: &Path, rel: &str) -> Result<PathBuf, String> { confined_under(&root.join(DIR), rel) }
pub fn no_links(root: &Path, path: &Path) -> Result<(), String> { no_links_under(&root.join(DIR), path) }
```
Store fields (all `#[serde(default)]`, added once so later parts never touch store.rs):
`ProjectNotes { brain_commit: bool }`; `Store { brain_migrated: u32 /*0 = not yet*/, brain_tidy_last: BTreeMap<String /*scope key*/, f64>,
brain_tidy_rejected: Vec<String> /*sha256 of rejected items*/, brain_tidy_due: BTreeSet<String> }`.

Signatures (`src/brain.rs`, no `App` dependency, sync):
```rust
pub enum Scope { Workspace(PathBuf /*ws root*/), Central(PathBuf /*data_dir*/) }
pub struct Brain { root: PathBuf, idx: Mutex<Option<(Stamp, Bm25)>>, write: Mutex<()> }
pub struct Note { pub title: String, pub kind: Kind, pub tags: Vec<String>, pub created: String, pub updated: String,
  pub source: String, pub confidence: Confidence, pub pinned: bool, pub expires: Option<String>,
  pub supersedes: Vec<String>, pub body: String }
pub enum Kind { Rule, Decision, HowTo, Gotcha, Fact, Person, Glossary }   pub enum Confidence { Stated, Inferred }
pub struct Hit { pub title: String, pub rel: String, pub kind: Kind, pub snippet: String, pub score: f32 }
pub enum WriteError { Secret(&'static str /*which detector*/), Path(String), BrokenLink(String), TooLong(usize), Io(String) }
impl Brain {
  pub fn open(scope: &Scope) -> Result<Brain, String>;              // ws: tasks::prepare(root, "brain/BRAIN.md"); central: create_dir_all + no_links_under
  pub fn search(&self, q: &str, limit: usize) -> Vec<Hit>;            // BM25, title×3 tags×2 body×1; snippets redacted
  pub fn read(&self, rel_or_title: &str) -> Result<Note, String>;     // guard → parse; body ≤ 8000 chars via redact_clip
  pub fn write(&self, n: &Note) -> Result<String /*rel*/, WriteError>; // secret check, links exist, temp+rename, INDEX.md, log.md
  pub fn set_pinned(&self, rel: &str, pinned: bool) -> Result<(), String>;
  pub fn list(&self) -> Vec<(String /*rel*/, Note)>;                  // frontmatter + 1-line hook
  pub fn pinned_core(&self, budget_tokens: usize) -> (String, bool /*over*/); // redacted, whole, never cut
  pub fn index_slice(&self, max_tokens: usize) -> String;             // pinned + 30 most recent titles + hooks
}
pub fn guard(root: &Path, rel: &str) -> Result<PathBuf, String>;     // tasks::confined_under + no_links_under + ".md" only,
   // no ':' (ADS), no reserved names (CON, NUL, COM1…), no trailing dot/space, not INDEX/BRAIN/log, not .obsidian/
pub fn secret_like(s: &str) -> Option<&'static str>;                 // vault::redact(s) != s  OR a generic shape (choice 6)
pub fn slug(title: &str) -> String;
pub fn set_commit(ws_root: &Path, on: bool) -> Result<(), String>;    // rewrites .orchestrator/.gitignore only if it is exactly
   // "*\n" or ours "*\n!brain/\n!brain/**\nbrain/.obsidian/\n"; anything else → Err (never clobber); refuses links
pub fn obsidian_uri(root: &Path, rel: Option<&str>) -> Result<String, String>; // guard, then obsidian://open?path=<pct-encoded>
pub const CORE_TOKENS_WS: usize = 4500; pub const CORE_TOKENS_CENTRAL: usize = 2500;
pub const INDEX_TOKENS: usize = 600; pub const RECALL_TOKENS: usize = 800; pub const NOTE_MAX_CHARS: usize = 8000;
```
Secret rule: `write` runs `secret_like(title + tags + body)`; any hit → `WriteError::Secret`, nothing written, log.md
gets "refused: looks like a secret" (no content). Reads and every injection pass through `vault::redact_clip`.

Tests (`src/brain_tests.rs`, scratch dirs under `%TEMP%`, removed): frontmatter round-trip; slug; BM25 title beats body;
stamp rebuild after an external edit; INDEX.md regenerated; `set_commit` on/off/refuse-custom/refuse-link;
`obsidian_uri` encodes spaces/unicode and refuses outside paths; over-budget flag; tasks.rs tests unchanged.
**Mutation checks (builder and reviewer run each, list result):**
- M-A1 drop the `..` component check in `confined_under` → `read("../../x.md")`, `read("decisions/../../../x.md")` fail.
- M-A2 drop `no_links_under` in `guard` → junction-under-brain test fails (junction helper as `tasks.rs:965`).
- M-A3 drop ADS / reserved / absolute / UNC checks one at a time → `a.md:evil`, `CON.md`, `C:\x.md`, `\\?\C:\x.md`,
  `\\srv\s\x.md` tests fail.
- M-A4 drop the `secret_like` call in `write` → secret-in-body, secret-in-title, saved-vault-value, PEM tests fail.
- M-A5 drop the generic-shape half of `secret_like` → the provider-key / GitHub-token / cloud-key-ID tests fail (vault half alone passes;
  test fixtures are concatenated at runtime so the repo's privacy hook never sees a literal token).
- M-A6 make `set_commit` overwrite unknown content → refuse-custom test fails.

### Part B: window view (Sonnet, Opus medium). `orch-brain-b`, branch `brain-b` (from A's API commit)

Files: `ui/brain.js` (new), `ui/test/brain_ui.test.js` (new), `ui/index.html:83-92` (`#pane-brain`) + `:144` (script
tag), `ui/app.js` (`:517` tab label, `:570-595` `activate()` toggle + `renderBrain()`, `:600` `openBrain`, a "🧠 Brain"
entry next to the Brief opener; ≤20 lines), `ui/app.css` (append), `src/web.rs` (`:23-40` `BRAIN_JS` const, `:100-117`
static route, 2 GET routes after `:148`), `src/main.rs:128-130` (`USER_OPS` 18→21) + `user_op` arms after `:256`,
`src/api/routes.rs:248+` (3 × `WindowAlways`), `src/app/brain_app.rs` (new) + `mod brain_app;` in `src/app.rs:16-78`,
`src/mcp.rs` **tests only**: `:2011` fn list += `brain_pin_user, brain_set_commit, brain_open_obsidian`, `:2063` op list += 3.

Wiring:
| UI action | Route / op | Handler (`src/app/brain_app.rs`) |
|---|---|---|
| open Brain tab, pick Workspace/Central | `GET /api/brain/list?scope=ws\|central` | `App::brain_list_json(&self, scope: &str) -> Result<Value, String>` (ws = `self.workspace()`) |
| click a note (read-only, wikilinks clickable) | `GET /api/brain/note?scope&rel` | `App::brain_note_json(&self, scope: &str, rel: &str) -> Result<Value, String>` (guard) |
| Pin / Unpin | IPC `brain_pin` | `App::brain_pin_user(&self, _w: &WindowSeal, scope, rel, pinned: bool) -> Result<(), String>` |
| "Commit this workspace's Brain to git" toggle (Brain tab header; off by default) | IPC `brain_commit` | `App::brain_set_commit(&self, _w: &WindowSeal, on: bool)` → `brain::set_commit` + `ProjectNotes.brain_commit` |
| "Open in Obsidian" (shown only if `HKCU/HKCR\Software\Classes\obsidian` exists, read-only check) | IPC `brain_open` | `App::brain_open_obsidian(&self, _w: &WindowSeal, scope, rel: Option<&str>)` → `brain::obsidian_uri` → `obsidian_opener()` = `%SystemRoot%\System32\rundll32.exe url.dll,FileProtocolHandler <uri>`, `CREATE_NO_WINDOW`; cfg(test) stub records (pattern of `pipeline_export.rs:32-50`) |

Rules: pin/commit/open are window-only (each needs `&WindowSeal`; listed `WindowAlways`). Nothing launches without the
user's click; Obsidian itself is the only window that appears, and only then. GET routes never write and never take a
workspace argument. Note bodies render as text nodes; wikilinks to missing notes are plain text.

Tests: JS (`node ui/test/brain_ui.test.js`, jsdom-free like `imgview.test.js`): list renders; body with `<img onerror>`
stays text; missing wikilink is text. Rust: `brain_note_json("ws", "..\\x")` refused; opener stub records only an
`obsidian://` URI with the no-window flag; `ipc_coverage_is_complete` green with the 3 ops.
Mutation: M-B1 call `brain_open_obsidian` from a web.rs route → `http_api_has_no_route_to_queue_decisions` fails;
M-B2 classify `brain_open` as `V1(..)` → `v1_has_no_window_only_route`/coverage test fails (add `brain_` to the
window-only prefix list `:418`); M-B3 `textContent` → `innerHTML` in note render → JS XSS test fails.

### Part C1: agent tools + spawn recall (Sonnet, Opus medium). `orch-brain-c1`, branch `brain-c1`

Files: `src/mcp.rs` (defs in `ui_tools()` before `batch_tool()` `:184`; `MCP_TOOL_ALLOWLIST` `:243` 60→63;
`BATCHABLE` `:216` 12→14 += `brain_search, brain_read`; `may_call` non-orchestrator list `:1490` += 3; `call()` arms
near `:1364`; recall line before `:996`; tool tests in the mod tests), `src/app/brain_agent.rs` (new) + `mod` line.

Tools (every session; Command chat gets central only):
- `brain_search(query, scope = ws|central|both, limit = 8)`; `brain_read(path | title, scope)`;
- `brain_write(title, body, type, tags?, scope = ws, pinned?, supersedes?, expires?)` (not batchable).

`src/app/brain_agent.rs`:
```rust
pub fn brain_search_agent(&self, key: &str, args: &Value) -> Result<String, String>;
pub fn brain_read_agent(&self, key: &str, args: &Value) -> Result<String, String>;
pub fn brain_write_agent(&self, key: &str, args: &Value) -> Result<String, String>;
pub fn brain_recall(&self, ws: &str, task: &str) -> String; // top 3-5 hits ≤ RECALL_TOKENS, "" if none
```
Scoping (the ws always comes from `self.ws_of(key)`, never an argument; unknown args refused):
| Caller | read | write | pin |
|---|---|---|---|
| thread | own ws + central | own ws only, `confidence: inferred`, `source: thread:<name>` | refused |
| orchestrator | own ws + central | own ws or central | yes (`confidence: stated`) |
| Command chat | central | central | yes |
Recall: `spawn_thread` appends "Possibly relevant notes (Brain)" + `brain_recall(ws, task)` to the task when non-empty.

Tests + **mutation checks**:
- M-C1 drop the thread-scope check → "thread writes central" and "thread pins" fail.
- M-C2 read ws from an argument → "thread writes another workspace via args" fails.
- M-C3 drop the `secret_like` path (write directly) → "agent secret write refused" fails (end-to-end through `call()`).
- M-C4 add `brain_write` to `BATCHABLE` → batch-lists test (`:2500`) and "write not batchable" fail.
- M-C5 remove a name from the allowlist → `mcp_tool_set_is_exactly_the_allowlist` fails.

### Part C2: injection, wrappers, migration (Sonnet, Opus medium). `orch-brain-c2`, branch `brain-c2`

Files: `src/app.rs` only at: `:475-593` (`App::new` tail: `self.brain_migrate()`), `:732-745` (state JSON adds
`brain_commit`, `brain_over`), `:2060` + `:3078-3175` (housekeeping: over budget → `brain_tidy_due` insert instead of the
char-cap sort; business/dev sort logic kept), `:2994-3034` `notes_sections`, `:3205-3215` `worker_prompt`, `:3222-3360`
`save_lessons` persistence tail, `:3771-3779` `save_tuning`, `:3987-4000` `save_notes`, `:6714-6720` (LIMIT_* stay as
per-call caps); `src/app/command_app.rs:460-475` `command_lessons`; `src/app/brain_core.rs` (new) + mod line;
`src/app/brain_core_tests.rs` (new).

```rust
pub fn brain_migrate(&self);                                   // brain_migrated == 0 → one pinned note per non-empty
   // legacy field (`source: import`, `confidence: stated`), then = 1; idempotent; never deletes store fields
fn brain_sections(&self, ws: &str) -> Vec<(String, String)>;   // pinned core + index slice + one tools line
fn brain_rules(&self, ws: &str) -> String;                     // pinned type=rule notes (worker_prompt)
```
- Wrappers keep signatures, checks and LIMIT_* caps; they write the pinned note **and** the store field.
- `notes_sections` = `brain_sections`; `worker_prompt` rules block = `brain_rules` (same heading text as today).
- Byte-stability: sections change only when a note changes (`system_prompts_stay_byte_identical…` unmodified, green).
- If a secret sits in a legacy field, migration writes the note with that value **redacted** (`[secret:NAME]`) and adds a
  Needs-you heads-up; legacy store text is untouched. (Only migration may write redacted; agents are refused.)

Tests: migration lossless (every legacy line byte-present, except redacted vault values); idempotent; dual-write;
budgets/over flag; worker prompt = today's rules text for a migrated store; Command chat sections = central only.
Mutation: M-C6 skip the `brain_migrated` check → idempotence test fails; M-C7 drop redaction on injection → "secret
pasted into a note file is not in the prompt" fails; M-C8 skip the store half of the dual-write → downgrade test fails.

### Part D: tidy (Sonnet, Opus medium). `orch-brain-d`, branch from `brain-int` after M2

Files: `src/brain_tidy.rs` + `src/brain_tidy_tests.rs` (new: expired, stale+unread, orphans, broken links, trigram
near-dup titles, cross-scope dups, over budget; item hash = sha256 of op+notes+new_body); `src/app/brain_tidy_app.rs`
(new) + mod line; `src/main.rs` (`:1025` loop += `a.brain_tidy_tick();`, `USER_OPS` += `brain_tidy_apply` + arm);
`src/api/routes.rs` (+1 `WindowAlways`); `src/mcp.rs` (`brain_tidy_propose` in `thread_tools()` `:517` so orchestrators
only; allowlist 63→64; `NEVER_BATCH` 27→28); `src/app/needs_app.rs:522` (`need_user` refuses `answer` on kind
`brain_tidy`: dismiss = reject all); `ui/brain_tidy.js` (new, diff card) + `ui/app.js:1749` one hook line in `needCard`
+ `src/web.rs` static route + `ui/index.html` script tag; `ui/test/brain_tidy.test.js`.

```rust
pub fn brain_tidy_tick(self: &Arc<Self>);  // weekly per scope from brain_tidy_last, or brain_tidy_due → report to the orchestrator
pub fn brain_tidy_propose(&self, key: &str, args: &Value) -> Result<String, String>; // → need_add(kind "brain_tidy")
pub fn brain_tidy_apply(&self, _w: &crate::WindowSeal, need_id: &str, ticked: &[String]) -> Result<(), String>;
```
Flow: trigger → report sent to the workspace orchestrator (central: the Command chat) as a housekeeping message →
`brain_tidy_propose(items: [{op: merge|archive|edit|split|unpin, notes, new_body?, reason}])` → card with a per-item
diff → user ticks items → IPC `brain_tidy_apply` applies only ticked items through `Brain::write` (same guards);
unticked hashes → `brain_tidy_rejected`. Never auto-applied; not answerable from HTTP or phone (phone shows "decide
on the desktop").
Mutation: M-D1 route apply through `need_user` → "phone can't approve tidy" fails; M-D2 apply on propose → "nothing
changes until approve" fails; M-D3 skip the rejected-hash filter → "rejected not re-proposed" fails; M-D4 let a thread
call `brain_tidy_propose` (move to `ui_tools`) → orchestrator-only test fails.

### Part E: integration (Sonnet medium + Opus medium audit). Branch `brain-int` from main

- Merge A, then B, C1, C2 (any order), then D (merge commits, no rebase). `docs/review-log-brain.md` union-merged.
- Full `cargo build -q && cargo test -q` + `node ui/test/*.test.js` once on `brain-int` (tail -40).
- **Integration audit** (Opus medium, read-only → `docs/integration-audit-brain.md`): every UI action → route/op →
  handler wired; every new op in `IPC_COVERAGE` as `WindowAlways`; every tool in allowlist + correct batch list +
  `may_call`; no dead/duplicate code; privacy scan of the whole `main..brain-int` diff (no personal names, paths,
  machine names; generic `BRAIN.md`); nothing opens a window without a click; no new kill/process code.
- **Docs** (Sonnet, parallel with the audit): `docs/brain.md` (layout, format, tools, budgets, tidy, git toggle,
  privacy, secret refusal), README feature line.
- **One live E2E** (own instance only: `target\debug\orchestrator.exe`, scratch `ORCH_HOME`, scratch workspace, fake
  CLI, started hidden + BelowNormal inside a Job Object the tester owns; never the installed app): seeded 0.8.2 store
  → migration → pinned notes exist and the orchestrator prompt matches; fake thread `brain_write` lands in ws Brain,
  refused for central/pin; secret write refused; note reads are IPC-only (`brain_list`/`brain_note`), and `/api/brain` returns 404; commit toggle via the test IPC
  hook rewrites `.gitignore`; tidy report → propose → apply one ticked item via the IPC hook; "Open in Obsidian" checked
  as the built URI only (never launched). Evidence block → `docs/brain-e2e.md`. Job ended; scratch deleted + logged.

### Part R: release prep (Sonnet medium + Opus medium release review)

- Version bump `Cargo.toml:3` 0.8.2 → **0.8.3** (+ `Cargo.lock` package entry), `CHANGELOG.md` "## 0.8.3 — <date>"
  entry (Brain, migration note, gitignore default, downgrade note: dual-write keeps 0.8.2 working).
- One release build via `tools/release-check.ps1` (hidden), then a **fresh Opus medium release review** of the full
  `v0.8.2..brain-int` diff → `docs/review-log-release.md` with every hash. Fix round if needed (diff-only re-review).
- FF main to `brain-int` (FF-only), `python tools/guard/release.py` checks green → **"ready, say release"**. Push/tag/
  publish only after the user says release.

## Shared workspaces: what the 0.9.0 merge must add later

None in v1 (no `src/share/*` on this line). When `park-090` merges this main: brain tools into `SHARED_DENY`
(`share/scope.rs`), read-deny `<ws>/.orchestrator/brain` and `<data_dir>/brain` in `share/pathrule.rs`, no index/recall
for shared sessions, shared prompt = pinned brief + rules only, guests 404 on `/api/brain/*`; mutation tests for each.
**Guests get no Brain access.** Record this as a blocking item in the 0.9.0 resume notes.

## Disjoint files (who owns what)

| File | A | B | C1 | C2 | D |
|---|---|---|---|---|---|
| src/brain.rs, brain_tests.rs, tasks.rs, store.rs, uninstall.rs | ✔ | | | | |
| src/main.rs | mod line | USER_OPS + arms | | | loop + USER_OPS (after M2) |
| ui/brain.js, ui/test/brain_ui.test.js, app.css | | ✔ | | | |
| ui/index.html, ui/app.js, src/web.rs | | ✔ | | | +1 line each (after M2) |
| src/api/routes.rs | | +3 | | | +1 (after M2) |
| src/app/brain_app.rs | | ✔ | | | |
| src/mcp.rs | | tests `:2011`,`:2063` only | defs/lists/may_call/arms/spawn | | 1 tool (after M2) |
| src/app/brain_agent.rs | | | ✔ | | |
| src/app.rs | | mod line | mod line | ranges above + mod line | mod line (after M2) |
| src/app/command_app.rs, brain_core*.rs | | | | ✔ | |
| src/brain_tidy*.rs, brain_tidy_app.rs, ui/brain_tidy.js, needs_app.rs | | | | | ✔ |

Adjacent mod lines in `src/app.rs:16-78` and the two mcp.rs regions (B: tests ~`:2011-2064`; C1: everything else) are
trivial merges done in E. D branches from `brain-int` after M2, so it never races B/C1/C2.

## Reviews and gates (per part)

Build → builder's evidence block (tests run, mutation list with red/green) → fresh **Opus medium** review (PASS /
PASS-WITH-NITS / FIX-REQUIRED, HIGH/MED/LOW at file:line, every hash in `docs/review-log-brain.md`; reviewer re-runs
the mutations) → 1-2 fix rounds, each a diff-only re-review → merge. Then E (audit + E2E), then R (release review).
Builders STOP AND ASK if a line range or signature here is wrong. One cargo build machine-wide at a time.

## Merge order

M1 A → `brain-int` (after PASS). M2 B, C1, C2 (each after PASS; B/C1/C2 started from A's first green commit and merge
A's fix commits before review). M3 full test on `brain-int`. M4 D. M5 audit + docs + E2E on `brain-int`. M6 R:
version/CHANGELOG, release review, FF main, release.py → ready. Base: whatever main is when E starts (main-split's new
main); if main-split hasn't landed at T0, A starts from v0.8.2 + the 7 ui-bugs commits (same code) and `brain-int`
merges the new main before M5.

## ETA (from "go" = T0; clock column for T0 = 01:00 12-10; one cargo at a time; ≤6 threads in all workspaces)

| Step | Best | Likely | Worst | Likely clock (T0 01:00) |
|---|---|---|---|---|
| A builder spawned (`orch-brain-a`) | +0:05 | +0:10 | +0:20 | 01:10 |
| A built + tests + mutations | +1:00 | +1:30 | +2:15 | 02:30 |
| B, C1, C2 start from A's green commit | +1:05 | +1:35 | +2:20 | 02:35 |
| A review + fixes PASS, M1 | +1:45 | +2:45 | +4:00 | 03:45 |
| C1 built | +2:15 | +3:00 | +4:00 | 04:00 |
| B built | +2:30 | +3:15 | +4:15 | 04:15 |
| C2 built (largest) | +2:45 | +3:30 | +4:30 | 04:30 |
| B, C1, C2 reviews + 1-2 fix rounds PASS, M2 + M3 | +4:00 | +5:30 | +7:45 | 06:30 |
| D built | +5:15 | +6:45 | +9:15 | 07:45 |
| D review + fixes PASS, M4 | +6:00 | +7:45 | +10:45 | 08:45 |
| E: full test + audit + docs (parallel) | +6:45 | +8:45 | +12:00 | 09:45 |
| E: live E2E + evidence (+1 fix round likely/worst) | +7:30 | +10:00 | +13:45 | 11:00 |
| R: version + CHANGELOG + release build | +8:00 | +10:30 | +14:30 | 11:30 |
| R: fresh release review PASS (+fix in worst) | +8:30 | +11:15 | +15:30 | 12:15 |
| **R: FF main + release.py green → "ready, say release"** | **+8:45** | **+11:30** | **+16:00** | **12:30** |

Clock for T0 01:00: best **09:45**, likely **12:30**, worst **17:00** (12-10). Peak threads +1:35 → +5:30: B, C1, C2 +
one reviewer = 4, so 2 other threads may run elsewhere; if fewer than 4 slots are free, C2 queues behind C1 (+1:30 on
likely). Cargo contention between three builders is already in the times.

## Cost (API rates) and plan usage

| Item | $ |
|---|---|
| 5 Sonnet builders (A, B, C1, C2, D) incl. fix rounds | 40-65 |
| 5 Opus medium reviews + 5-10 diff-only re-reviews | 40-70 |
| Integration audit (Opus) + docs, E2E, release prep (Sonnet) | 18-35 |
| Release review (Opus medium) | 6-12 |
| Orchestrator overhead | 6-10 |
| **Total** | **110-190, likely ~145** |

Usage (reading 00:16: week 40%, 5h 10%; 5h resets 03:20, then ~08:20, ~13:20; week resets 12-14 11:00): about
25-35% of each 5h window it spans (window 1 ends ~40-45%), and **+10% of the week likely (→ ~50%), worst +14% (→ ~54%)**.

## Open questions for the user

1. Version **0.8.3** for Brain (keeps 0.9.0 for shared workspaces)? Alternative: 0.9.0 for Brain, shared becomes 0.10.0.
2. Threads may **read** central (which holds the "lessons about the user"). OK, or orchestrators-only for central reads?
