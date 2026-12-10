# Plan: Brain (task-19), a notes vault per workspace + one central

Plan only, 2026-12-10 00:40. Design input: `docs/research-second-brain.md` (761d56e). User decisions (12-10 00:03):
name "Brain"; workspace Brain gitignored by default with a per-workspace toggle; threads write `inferred` notes to
their own workspace Brain only; only orchestrators and the user pin or write central; tidy weekly + when over budget,
always an approve-the-diff card; slice 3 migrates lessons/brief/rules/tuning into pinned notes, old tools stay as
wrappers (closes task-12).

## TL;DR

- 6 parts: **A** core library → then **B** (window view), **C1** (MCP tools + share scoping + spawn recall),
  **C2** (prompt injection + wrappers + migration) in parallel → **D** (tidy) → **E** (merge, audit, docs, one live E2E).
- Disjoint files per part (table below); every builder is Sonnet; every review is Opus medium. No part touches auth,
  pairing, signing or crypto, so no HIGH review. C1 touches `src/share/scope.rs` + `pathrule.rs` lists only (isolation,
  not auth): Opus medium with mandatory mutation checks; escalate to HIGH only if a fix spills into `share/guest.rs`,
  `api/auth.rs` or pairing.
- **Base: main. Ship as 0.10.0 after 0.9.0 is out.** Not from v0.8.x (reason in "Base and release line").
- Likely "ready to release" **11:45** (best 08:45, worst 15:45). Cost about **$140** (range $100-200) at API rates;
  roughly 25-35% of each 5h window it spans and +9-13% of the week (40% → ~51%).

## Code facts this plan is built on (grepped on main 761d56e)

| What | Where |
|---|---|
| UI tools (every session) | `src/mcp.rs:14-186` `ui_tools()`; orchestrator tools `thread_tools()` ~`:500-760` (save_lessons def `:633-646`, save_tuning `:647-653`, save_project_notes `:691-699`) |
| Tool allowlist (60) + test | `src/mcp.rs:243-255` `MCP_TOOL_ALLOWLIST`; `mcp_tool_set_is_exactly_the_allowlist` |
| Dispatch | `src/mcp.rs:935` `call()`; spawn_thread `:994-1035` (task sent at `app.send_to_thread(n, task, …)` ~`:1030`); save_lessons `:1401-1413`; save_tuning `:1458-1463`; save_project_notes `:1465-1475` |
| Tool list per session / shared gate | `src/mcp.rs:1533-1570` (`shared_gate`, `session_tools`) |
| "never reachable from MCP" static test | `src/mcp.rs:2059` (list of user-only fns) |
| Shared allow/deny lists | `src/share/scope.rs:11-28` (`SHARED_ALLOW`, `SHARED_DENY`; `save_lessons` is DENY, `save_project_notes` is ALLOW) |
| Shared read-deny roots | `src/share/pathrule.rs:~488-497` `share_scope()` (data_dir already read-denied → central Brain is covered) |
| Store notes | `src/store.rs:200-215` (`lessons`, `dev_lessons`, `business_lessons`, `lessons_scoped`), `:419-440` `ProjectNotes` (`brief`, `rules`, `tuning`, `lessons`, `lesson_scope`, `kind`) |
| Limits | `src/app.rs:6766-6775` `LIMIT_*` |
| Orchestrator prompt sections | `src/app.rs:3024-3068` `notes_sections()`; Command chat: `src/app/command_app.rs:460` `command_lessons()` |
| Thread prompt (rules) | `src/app.rs:3229-3247` `thread_prompt()` / `worker_prompt()` |
| Housekeeping (squeeze) | `src/app.rs:2067`, `:3110-3205` `housekeeping_note/text` |
| Writers | `src/app.rs:3254` `save_lessons`, `:3803` `save_tuning`, `:4019` `save_notes`; window state `:742` (brief/rules/tuning) |
| Window user ops (IPC only) | `src/main.rs:139-141` `USER_OPS`, `:143` `user_op()`, `:376` `handle_ipc()` |
| HTTP routes | `src/web.rs:99-185`; `open_url` `:824-840` (rundll32, HTTP-reachable, so NOT reused for Obsidian) |
| UI | `ui/index.html:83-91` panes; `ui/app.js:2058` `renderBrief()`, lessons editor `:2067-2108` |
| Path guards to reuse | `src/tasks.rs:190` `confined()`, `:213` `no_links()`, `:231` `prepare()` (writes `.orchestrator/.gitignore` = `*`) |
| Redaction | `src/vault.rs:121` `redact_clip(s, Shape, Cut) -> (String, usize)` |
| Schedules / needs | `src/app.rs:4748` schedule tick; `src/app/needs_app.rs:287` `need_add`, `:522` `need_user` |
| Data dir | `src/config.rs:317` `paths.data_dir` (ORCH_HOME in tests) |

Note: the design doc says `scope.rs:23` exposes `save_lessons` to guests; on main it's in `SHARED_DENY`. Fine.

## Design choices made here (deviations from the sketch, 2 lines each)

1. **No file watcher, no new crate.** The in-memory BM25 index is rebuilt when a cheap stamp (file count + newest mtime
   per Brain) changes, checked on each search/read. Files stay the source of truth; Obsidian edits are seen next call.
2. **Core budget sized to today's data:** workspace pinned core 4500 tokens, central 2500 (chars/4). The sketch's 1.5k
   would put every migrated workspace over budget on day one. Over budget → tidy trigger, never a cut.
3. **Migration = one pinned note per legacy field** (e.g. "Project rules", "Lessons about the user"), not a per-line
   split. Lossless; tidy proposes splits later. Wrappers **dual-write** the note and the old store field for one
   release, so a downgrade to 0.9.0 still works. The note is the source of truth for injection.
4. **Tidy's model pass is the orchestrator itself:** the app sends it the deterministic report (as housekeeping does
   today); it answers with `brain_tidy_propose`, which makes the card. No new model runner.
5. **Shared workspaces get no Brain in v1:** brain tools in `SHARED_DENY`, `<ws>/.orchestrator/brain` read-denied, no
   index/recall injection. The pinned core keeps exactly today's shared behaviour (brief + rules, which shared sessions
   already see). A host opt-in is a later task.

## Layout and format (all parts)

```
<data_dir>/brain/                  central (Command chat + orchestrators read; orchestrators/user write)
<ws>/.orchestrator/brain/          workspace (gitignored by default)
  INDEX.md   BRAIN.md   log.md
  decisions/ how-to/ gotchas/ rules/ facts/ people/ glossary/ archive/
```
Note = YAML frontmatter (`title, type, tags, created, updated, source, confidence, pinned, expires, supersedes`) +
body, as in the sketch §4.2. File name = slug of the title (`[a-z0-9-]`, max 80) under the folder for `type`. Agents
never pass a write path. `BRAIN.md` template is neutral text (no user, machine or path).

## Parts

### Part A: core library (Sonnet builder, Opus medium review)

Files: `src/brain.rs` (new), `src/brain_tests.rs` (new), `src/main.rs` (one line `mod brain;` in the mod list
`:10-54`), `src/tasks.rs` (none: `confined`/`no_links` are already `pub`), `src/store.rs` (new fields only),
`src/uninstall.rs:50` (prompt text adds "Brain notes").

Store fields (all `#[serde(default)]`, added once here so later parts don't touch store.rs):
`ProjectNotes { brain_commit: bool }`; `Store { brain_migrated: u32 /*schema version, 0 = not yet*/,
brain_tidy_last: f64, brain_tidy_rejected: Vec<String> /*hash of rejected proposals*/ }`.

Signatures (`src/brain.rs`, no `App` dependency, all sync):
```rust
pub enum Scope { Workspace(PathBuf /*ws root*/), Central(PathBuf /*data_dir*/) }
pub struct Brain { root: PathBuf, idx: Mutex<Option<(Stamp, Bm25)>>, write: Mutex<()> }
pub struct Note { pub title: String, pub kind: Kind, pub tags: Vec<String>, pub created: String, pub updated: String,
  pub source: String, pub confidence: Confidence, pub pinned: bool, pub expires: Option<String>,
  pub supersedes: Vec<String>, pub body: String }
pub enum Kind { Rule, Decision, HowTo, Gotcha, Fact, Person, Glossary }  pub enum Confidence { Stated, Inferred }
pub struct Hit { pub title: String, pub rel: String, pub kind: Kind, pub snippet: String, pub score: f32 }
pub enum WriteError { Secret, Traversal(String), BrokenLink(String), TooLong(usize), Io(String) }

impl Brain {
  pub fn open(scope: &Scope) -> Result<Brain, String>;            // makes dirs + BRAIN.md; ws: via tasks::prepare
  pub fn search(&self, q: &str, limit: usize) -> Vec<Hit>;          // BM25, title×3 tags×2 body×1
  pub fn read(&self, rel_or_title: &str) -> Result<Note, String>;   // guard → parse; ≤8000 chars body
  pub fn write(&self, n: &Note) -> Result<String /*rel*/, WriteError>; // redact check, links exist, atomic temp+rename, INDEX.md, log.md
  pub fn set_pinned(&self, rel: &str, pinned: bool) -> Result<(), String>;
  pub fn list(&self) -> Vec<(String /*rel*/, Note)>;               // frontmatter only, body cut to hook
  pub fn pinned_core(&self, budget_tokens: usize) -> (String, bool /*over*/); // rendered, redacted, never cut silently
  pub fn index_slice(&self, max_tokens: usize) -> String;           // pinned + 30 most recently updated titles + hooks
}
pub fn guard(root: &Path, rel: &str) -> Result<PathBuf, String>;    // tasks::confined + no_links + .md only, no ':' (ADS),
                                                                    // no reserved names, no trailing dot/space, not INDEX/BRAIN/log
pub fn slug(title: &str) -> String;
pub fn set_commit(ws_root: &Path, on: bool) -> Result<(), String>;  // rewrites .orchestrator/.gitignore only if it is
        // exactly "*\n" or our "*\n!brain/\n!brain/**\nbrain/.obsidian/\n"; any other content → Err (never clobber)
pub fn obsidian_uri(root: &Path, rel: Option<&str>) -> Result<String, String>; // guard, then obsidian://open?path=<pct-encoded>
pub const CORE_TOKENS_WS: usize = 4500; pub const CORE_TOKENS_CENTRAL: usize = 2500;
pub const INDEX_TOKENS: usize = 600; pub const RECALL_TOKENS: usize = 800;
```
Redaction rule: `write` runs `vault::redact_clip(body+title+tags, Shape::AsIs, Cut::Chars(usize::MAX))`; if the text
changed, the write is **refused** with `WriteError::Secret` ("looks like a secret; not saved"), never saved redacted.
Reads/injection also pass through `redact_clip` (user may paste secrets in Obsidian).

Tests (`src/brain_tests.rs`): round-trip frontmatter; slug; BM25 ranking (title beats body); stamp rebuild after an
external file edit; INDEX.md regenerated; `set_commit` on/off/refuse-custom; `obsidian_uri` encodes and refuses
outside paths; budget over-flag. **Mutation checks (builder and reviewer run and list):**
- M-A1 remove `..` check in `guard` → `read("../../x.md")`, `read("decisions/../../../x.md")` tests fail.
- M-A2 remove `no_links` → junction-under-brain test fails (copy the link technique from `tasks.rs:1098-1110`).
- M-A3 remove the ADS/reserved-name/absolute/UNC checks one at a time → `a.md:evil`, `CON.md`, `C:\x.md`,
  `\\?\C:\x.md`, `\\srv\s\x.md` tests fail.
- M-A4 remove the redact check in `write` → secret-in-body, secret-in-title, saved-vault-value tests fail.
- M-A5 make `set_commit` overwrite unknown content → refuse-custom test fails.

### Part B: window view (Sonnet, Opus medium)

Files: `ui/brain.js` (new), `ui/index.html:83-91` (add `#pane-brain`, script tag), `ui/app.js` (tab entry + call
`renderBrain()`; ≤20 lines near the tab switcher and `renderBrief` `:2058`), `ui/app.css` (append), `src/web.rs`
(static route next to `:115`; `GET /api/brain/list?scope=ws|central`, `GET /api/brain/note?scope&rel`),
`src/main.rs:139-141` + `user_op()` arms, `src/app/brain_app.rs` (new) + one `mod brain_app;` line in `src/app.rs:16-40`,
`ui/test/brain_ui.test.js` (new).

Wiring:
| UI action | Route | Handler |
|---|---|---|
| open Brain tab, pick scope | `GET /api/brain/list` | `App::brain_list_json(ws, scope) -> Value` |
| click a note (read-only render, wikilinks clickable) | `GET /api/brain/note` | `App::brain_note_json(ws, scope, rel) -> Result<Value,String>` (guard) |
| Pin / Unpin | IPC user op `brain_pin` | `App::brain_pin_user(ws, scope, rel, bool)` |
| "Commit this workspace's Brain to git" toggle (Settings → Workspace) | IPC `brain_commit` | `App::brain_set_commit(ws, bool)` → `brain::set_commit` + `ProjectNotes.brain_commit` |
| "Open in Obsidian" | IPC `brain_open` | `App::brain_open_obsidian(ws, scope, rel: Option)` → `brain::obsidian_uri` → `rundll32 url.dll,FileProtocolHandler` with `CREATE_NO_WINDOW` |

Rules: pin/commit/open are **IPC user ops only** (add to `USER_OPS`; they change what every agent sees, what goes to
git, or start a program). The button shows only when `HKCR\obsidian` exists (read-only registry check); nothing runs
without a click. GET routes are read-only, return 404 for shared workspaces' Brain when called for a guest (guests
don't reach `/api/*` today; assert it in a test). Add `brain_pin_user`, `brain_set_commit`, `brain_open_obsidian` to
the `mcp.rs:2059` not-reachable list (**that line is the one mcp.rs touch in B**; C1 must not edit line 2059).

Tests: JS (list renders, no inline HTML from note bodies: text nodes only, wikilink to missing note is plain text);
Rust: user-op arms refuse traversal (`rel = "..\\x"`); `open_command`-style static test that `brain_open_obsidian`
spawns only `rundll32` with the `obsidian://` URI and the no-window flag; HTTP has no route reaching it.
Mutation: M-B1 add `brain_open` to an HTTP route → the not-reachable test fails; M-B2 drop `textContent` for
`innerHTML` in note render → JS XSS test fails. UI checks run headless (node test), never a visible window.

### Part C1: agent tools, share scoping, spawn recall (Sonnet, Opus medium; HIGH only if it spills into auth)

Files: `src/mcp.rs` (defs in `ui_tools()` after `:186`; allowlist `:243-255` 60→63 and array type; `call()` arms near
`:1401`; spawn_thread `:1030` recall; tool tests), `src/app/brain_agent.rs` (new) + `mod brain_agent;` in
`src/app.rs:16-40`, `src/share/scope.rs:21-28` (`SHARED_DENY` += 3), `src/share/pathrule.rs:~490` (read-deny
`<root>/.orchestrator/brain`), `src/share/scope_tests.rs`, `src/share/pathrule_tests.rs`.

Tools (every non-shared session; Command chat central only):
- `brain_search(query, scope = ws|central|both, limit = 8)`
- `brain_read(path | title, scope)`
- `brain_write(title, body, type, tags?, scope = ws, pinned?, supersedes?, expires?)`

Rules in `App::brain_write_agent(key, args) -> Result<String,String>` (`brain_agent.rs`): the workspace always comes
from `ws_of(key)`, never an argument. Thread key → `scope=ws` only, `pinned` refused, `confidence=inferred`,
`source=thread:<name>`. Orchestrator → ws or central, may pin (`confidence=stated` required to pin). Command chat →
central only. `brain_search/read` for threads: own ws + central read. Also `App::brain_recall(ws, task) -> String`
(top 3-5 hits ≤ `RECALL_TOKENS`, appended to the spawn task under "Possibly relevant notes"; skipped for shared ws).

Tests + **mutation checks:**
- M-C1 drop the thread-scope check → "thread writes central" and "thread pins" tests fail.
- M-C2 take the ws from an argument → "thread writes other workspace via args" test fails.
- M-C3 remove a brain tool from `SHARED_DENY` → `shared lists cover the allowlist` + "shared session can't list/call
  brain_*" tests fail (direct call and inside `batch`).
- M-C4 remove the pathrule read-deny entry → "shared session can't Read `.orchestrator/brain/x.md`" test fails.
- M-C5 drop the shared check in recall → "shared spawn has no recall text" test fails.

### Part C2: injection, wrappers, migration (Sonnet, Opus medium)

Files: `src/app.rs` only in these ranges: `:742` (window state reads notes), `:2067` + `:3110-3205` (housekeeping →
over-budget triggers tidy instead of the char-cap sort; keep the business/dev sort logic), `:3024-3068`
`notes_sections()`, `:3229-3247` `worker_prompt()`, `:3254-3330` `save_lessons` persistence tail, `:3803` `save_tuning`,
`:4019` `save_notes`, `:6766-6775` (LIMIT_* stay as per-call caps for the wrappers), startup hook for migration;
`src/app/command_app.rs:460` `command_lessons()`; `src/app/brain_core.rs` (new: `migrate_v1`, `pinned_sections`) +
`mod` line; tests in `src/app/brain_core_tests.rs`.

- `fn migrate_v1(&self)`: once per store (`brain_migrated == 0`): each non-empty legacy field → one pinned note,
  `source: import`, `confidence: stated`, then `brain_migrated = 1`. Idempotent; never deletes store fields.
- Wrappers: `save_notes/save_tuning/save_lessons` keep their signatures and checks, write the pinned note **and** the
  store field.
- Injection: `notes_sections` = pinned core (≤ budget) + `INDEX_TOKENS` index slice + one line pointing at the tools.
  `worker_prompt` = pinned `type: rule` notes of the ws + index slice. Shared ws: pinned brief + rules only (today's
  exact content), no index. Prompt-cache rule: sections stay byte-identical between turns unless a note changes
  (existing test `system_prompts_stay_byte_identical_as_live_stats_change` at `:7478` must still pass, unmodified).
- Over budget: core is rendered whole with a flag, and `brain_tidy_due` is set (D reads it). Never cut.

Tests: migration lossless (every legacy line present in some note, byte-equal); idempotent; wrapper dual-write;
budgets; shared-ws prompt has no index/unpinned text; redaction on injection (secret pasted into a note file is not
in the prompt). Mutation: M-C6 remove the shared branch → shared-prompt test fails; M-C7 remove redact on injection →
pasted-secret test fails; M-C8 skip the `brain_migrated` check → idempotence test fails.

### Part D: tidy (Sonnet, Opus medium). Starts from A + C1 + C2 merged.

Files: `src/brain_tidy.rs` (new: deterministic checks: expired, stale+unread, orphans, broken links, trigram
near-duplicate titles, cross-scope duplicates, over budget) + `src/brain_tidy_tests.rs`; `src/app/brain_tidy_app.rs`
(new) + `mod` line; `src/mcp.rs` (one tool `brain_tidy_propose`, orchestrator only; allowlist 63→64;
`SHARED_DENY` +1 in `src/share/scope.rs`); `src/app.rs:4748` (weekly + over-budget trigger, ~6 lines); `ui/brain_tidy.js`
(new, diff card) + one hook line in the needs renderer in `ui/app.js`; `src/main.rs` USER_OPS `brain_tidy_apply`.

Flow: trigger (weekly from `brain_tidy_last`, or over budget, or a button in the Brain tab) → app builds the report →
sends it to the workspace orchestrator as a housekeeping message → orchestrator calls
`brain_tidy_propose(items: [{op: merge|archive|edit|split|unpin, notes, new_body?, reason}])` → `need_add(kind:
"brain_tidy")` with a per-item diff → user ticks items in the window → IPC `brain_tidy_apply` applies only the ticked
items through `Brain::write` (same guards) → rejected item hashes go to `brain_tidy_rejected`. Never auto-applied; not
answerable over HTTP or phone in v1 (fail closed).
Mutation: M-D1 apply without the IPC seal (call from HTTP/MCP) → not-reachable test fails; M-D2 auto-apply on propose
→ "nothing changes until approve" test fails; M-D3 skip the rejected-hash filter → "rejected not re-proposed" fails.

### Part E: integration (Sonnet medium + one Opus medium audit)

Branch `brain-int`: merge A, then B, C1, C2, then D (merge commits, no rebase). `docs/review-log-brain.md` union-merge.
- Integration audit (Opus medium, read-only, `docs/integration-audit-brain.md`): every UI action → route/op → handler
  is wired; every new tool in exactly one of SHARED_ALLOW/DENY; no dead code; no personal paths/names (privacy scan
  of the whole diff); nothing opens a window without a click.
- Docs (Sonnet, parallel with the audit): `docs/brain.md` (layout, format, tools, budgets, tidy, git toggle, privacy),
  README feature line, CHANGELOG draft entry for 0.10.0.
- **One live E2E** (own instance only: `target\debug\orchestrator.exe`, scratch `ORCH_HOME`, fake CLI, hidden): migrate
  a seeded store → pinned notes exist and the prompt matches; fake thread `brain_write` lands in ws Brain, refused for
  central/pin; secret write refused; Brain tab lists via HTTP GET (no window: drive the page headless or via the API);
  commit toggle rewrites `.gitignore`; tidy report → propose → apply one item via the test IPC hook. Evidence block in
  `docs/brain-e2e.md`. "Open in Obsidian" checked only as the built URI, never launched.

## Disjoint files (who owns what)

| File | A | B | C1 | C2 | D |
|---|---|---|---|---|---|
| src/brain.rs, brain_tests.rs, store.rs, uninstall.rs | ✔ | | | | |
| src/main.rs | mod line | USER_OPS + arms | | | USER_OPS (after B merged) |
| ui/brain.js, index.html, app.css, ui/test/brain_ui.test.js | | ✔ | | | |
| ui/app.js | | tab hook | | | needs hook (after B) |
| src/web.rs, src/app/brain_app.rs | | ✔ | | | |
| src/mcp.rs | | line 2059 only | defs/allowlist/arms/spawn | | 1 tool (after C1) |
| src/app/brain_agent.rs, share/scope.rs, share/pathrule.rs (+tests) | | | ✔ | | scope.rs +1 (after C1) |
| src/app.rs | | mod line | mod line | ranges above + mod line | `:4748` + mod line (after C2) |
| src/app/command_app.rs, src/app/brain_core*.rs | | | | ✔ | |
| src/brain_tidy*.rs, src/app/brain_tidy_app.rs, ui/brain_tidy.js | | | | | ✔ |

`mod` lines in `src/app.rs:16-40` from B, C1, C2 are adjacent one-liners: trivial merge, done by E. D shares files
with B/C1/C2 only after they are merged, so it branches from `brain-int` after M3.

## Reviews (proportional)

Per part: build → fresh **Opus medium** review (verdict PASS / PASS-WITH-NITS / FIX-REQUIRED, logged in
`docs/review-log-brain.md` with every hash) → 1-2 fix rounds with diff-only re-review. Reviewers re-run the part's
mutation list. Part A's guard/redaction and C1's scoping are the security surface; that's where the mutation checks
sit. Integration audit once at the end; no separate release-review gate beyond the normal release flow.

## Base and release line

main holds the parked 0.9.0 work (150 commits past v0.8.1, incl. `src/share/scope.rs` +192 lines, `app.rs` +81,
`mcp.rs` +70); 0.8.2 is on `hotfix-082`. Brain has to extend `SHARED_DENY`/pathrule, which exist only on main.
Shipping from v0.8.x means building without share scoping, then re-merging Brain into 0.9.0's changed `mcp.rs`/`app.rs`
and adding the scoping later: two merges and a gap where a later share release could leak Brain notes.
**Recommendation: branch from main now, ship as 0.10.0 after 0.9.0 releases** (merge main into `brain-int` once 0.9.0
is FF'd, run the release flow). Don't hold 0.9.0 for Brain. Overlap with 0.9.0 fixes is small (fixsweep's
`ui/app.js`); E resolves it.

## Merge order

M1 A → brain-int (after A PASS). M2 B, C1, C2 (any order; each after its PASS). M3 integration test of brain-int.
M4 D (branched from brain-int after M2). M5 merge main (0.9.0) into brain-int → audit + E2E on the result → release
review per normal flow → FF main → release.py 0.10.0.

## ETA (clock times 12-10, from 00:40; one cargo build machine-wide; 3 threads busy now incl. this one, so ≤4 free)

| Step | Best | Likely | Worst |
|---|---|---|---|
| Spawn A builder (worktree `orch-brain-a`) | 00:45 | 00:50 | 01:00 |
| A built + tests + mutation list | 01:45 | 02:15 | 03:00 |
| A review → fixes → re-review PASS, merged M1 | 02:30 | 03:30 | 04:45 |
| B, C1, C2 start (from A's API commit, ~02:15; merge A's fixes in later) | 02:00 | 02:20 | 03:05 |
| B / C2 built | 03:30 | 04:15 | 05:15 |
| C1 built (largest) | 03:45 | 04:45 | 05:45 |
| B, C1, C2 reviews + 1-2 fix rounds, all PASS (cargo serialised) | 05:00 | 06:30 | 08:45 |
| D built (from brain-int after M2) | 06:15 | 07:45 | 10:00 |
| D review + fixes PASS, merged | 07:00 | 08:45 | 11:30 |
| E: merge + full test + audit + docs (parallel) | 07:45 | 09:45 | 12:45 |
| E: live E2E + evidence (+ one fix round in likely/worst) | 08:45 | 11:00 | 14:30 |
| **Ready for release (waits on 0.9.0 being out)** | **08:45** | **11:45** | **15:45** |

Threads at peak (02:20-06:30): B, C1, C2 + one reviewer = 4, inside the 6 cap with today's 2 other busy threads.
If 0.9.0 work resumes and takes slots, C2 waits behind C1 (+1.5 h on likely).

## Cost (rough, API rates)

| Item | $ |
|---|---|
| 5 Sonnet builders (A, B, C1, C2, D) incl. fix rounds | 45-70 |
| 5 Opus medium reviews + 5-8 diff-only re-reviews | 40-70 |
| Integration audit (Opus medium) + docs (Sonnet) + E2E (Sonnet) | 15-30 |
| Orchestrator overhead | 5-10 |
| **Total** | **~100-200, likely ~140** |

Plan usage: spread over three 5h windows (resets 03:20, ~08:20, ~13:20): about 25-35% of each window at peak, and
+9-13% of the week (40% now → about 51%, worst ~55%). Week resets 12-14 11:00.
