# Content pipelines: design (ideas, waves, protocol)

Status: DESIGN ONLY, nothing built. 2026-12-02.

**TL;DR.** Add a generic **content pipeline** to any workspace: a small manifest file lists *items* (one video,
one product listing…), the *stages* each item passes through, each stage's *status*, *output files* and the
*role/agent* doing it. The app draws it as a board (items × stages), previews each stage's output in the
window, and lets the user approve or redo a stage with one tap; review requests land in Needs you.
**Recommendation:** build the first wave (P1 manifest, P2 writer tool, P5 board, P9 previews, P13 approve/redo)
before anything else; everything later reads the same manifest.

The app knows nothing about any particular project. Two example shapes this has to fit:
- linear media: brief → script → voice-over → captions → visuals → music → render, roles like director,
  scriptwriter, editor, each stage writing into its own output folder;
- a short check-gated flow: design → trademark check → listing.

## 0. What the app already has (to build on)

- **Needs you** (`src/needs.rs`, `src/app/needs_app.rs`): questions, action steps, heads-ups plus the approval queue,
  priorities, Today's 3, `TODO-FOR-YOU.md` mirror. Stage reviews should appear here, not in a new inbox.
- **Tasks** (`src/tasks.rs`): `.orchestrator/tasks/task-N.md`, written only by the app from one template via
  `task_create`/`task_update`. Same model for the pipeline: agents write through a tool, the format can't drift.
- **show_media** (`src/mcp.rs:755`, `MEDIA_EXTS`): an agent shows an image/video/audio/PDF in its thread.
- **Media serving** (`src/api/v1_media.rs`): ids resolved only via stored data, `open_checked` checks the opened
  handle (no reparse points, one hard link, final path, allowed type), JPEG thumbnails, range reads. Reuse it.
- **update_plan** (`src/mcp.rs`): live per-session task list; a source for "what is this agent doing now".
- **Threads** (`spawn_thread`/`send_to_thread`, per-thread status/priority): a role maps onto a thread.
- **ask_user with options** (`src/needs.rs` options/labels): the base for A/B pick cards.
- **Signed phone intents** (`src/api/intents.rs`): the only off-window path for safety-relevant actions.
- **Business lines as data** (`src/lines.rs`): precedent for agent-proposed data the user approves.
- **Digests/busy mode** (`src/digest.rs`): when "ready for review" notifications go out.

## 1. Idea menu

Size: S ≈ a day or less, M ≈ a few days, L ≈ a week+. ★ = first wave. Numbers are IDs, not order.

### Protocol / integration
- **P1 ★ Pipeline manifest v1 + validator + doc page** (M): one documented file any workspace or script can write;
  everything else reads it.
- **P2 ★ `pipeline_update` MCP tool** (S): agents change status/outputs through the app (like `task_update`), so
  writes are serialised and validated, and the board updates live.
- **P3 Output-folder watch** (M): if a stage declares `output_dir`, new files there show up as outputs even when the
  agent forgets to report them.
- **P4 Starter templates** (S): generic manifests (short video, podcast episode, blog post, product listing) so a
  new workspace starts in one click.
- **P6 Phone board + signed approve/redo** (M): the same board read-only over API v1, decisions as signed intents.
  *Built in 0.8.0:* read routes for the board and its files, and signed approve / redo / pick for stages gated `user`
  (check stages and gate changes stay in the window); the wire protocol is api-design §3.10, and it needs Phone decisions
  turned on again ("Include pipeline stages") for switches that were on before 0.8.0.

### Overview / board
- **P5 ★ Pipeline board: items × stages grid** (M): one glance shows where every piece of content is; colour per
  status (todo, working, needs review, approved, redo, failed, skipped).
- **P7 Item timeline card** (S): one item top to bottom: each stage, who did it, when, what it produced, decisions.
- **P8 Filters and "where is it?" search** (S): by status, stage, role, "waiting on me", title.
- **P10 Bottleneck strip** (S): per stage column, how many items wait and the median time there.
- **P11 Item cover thumbnail** (S): first visual output (or a declared cover) on the item's row.

### Previews
- **P9 ★ Inline stage previews** (M): click a cell to see its output in the window: image, audio player, video
  player, text/markdown (as plain rendered text), PDF; no hunting through folders.
- **P12 Compare with previous take** (M): after a redo, side by side (images) or a text diff (scripts, captions).
- **P14 Contact sheet** (S): a stage with many images (visuals, design variants) as a grid with a lightbox.
- **P15 Final cut with stage markers** (L): play the final output with toggles/markers for what each stage
  contributed (captions on/off, music track list).

### Decisions
- **P13 ★ One-tap approve / redo-with-note per stage** (M): stages marked `gate: "user"` raise a Needs-you entry;
  approve moves the item on, redo sends the note to the stage's agent. In-window or signed only.
- **P16 A/B(/C) pick cards** (M): stage offers choices (voices, looks, thumbnails, titles) with previews side by
  side; the pick is recorded and passed to the agent. Builds on ask_user options.
- **P17 Batch review mode** (S): a full-screen queue of everything waiting, keys to approve/redo/next; clears ten
  reviews in a minute.
- **P18 Gate settings per stage** (S): the user chooses which stages need them and which run on auto.
- **P19 Redo reason chips** (S): quick reasons ("too long", "wrong tone", "redo audio levels") plus free text.
- **P20 Check stages with evidence** (S): pass/fail stages (e.g. a rights or trademark check) show the verdict and
  a link to the evidence file; a fail blocks the next stage until the user decides.
  *Built (wave 4 S1):* the app runs no check; the verdict is the agent's `check.result`. A check stage passes only
  when it is ready (review/done) and the result is exactly `pass`; `fail`, `warn`, no `check` or anything else is a
  cell the user reviews (Override or Redo), and blocks the stages that need it, also in files written before this
  (the item un-finishes, archived or not; one notice per workspace per scan). An override binds to the outputs,
  the evidence file's bytes and the result: another result word, an edited or different evidence file, or changed
  outputs void it. The same files with the same result again (fail → pass → fail) are the state the user
  overrode, so the override holds, as user-gate approvals do.

### Roles / agents
- **P21 Cast view** (S): each role, the thread playing it, its current item and stage, idle/working, a colour
  used on the board.
- **P22 Click role → thread** (S): open the thread or send it a note straight from the board.
  *Built (wave 4 S5):* a role chip whose thread is in this workspace opens it in the side pane, where the user
  types. No send box on the board: one send path.
- **P23 Handoff trail** (S): per item, who handed what to whom, from the manifest's history.
  *Built (wave 4 S5):* from the app's own record, not the manifest's (it has no history): status changes the app
  sees between scans (none on its first look, so none while it was closed) and the user's decisions; checked ids
  only, no notes, labels or paths; 30 events per item, 256 KB per pipeline.

### Progress / ETA
- **P24 Per-item progress and ETA** (M): bar per item, ETA from the median time of each remaining stage (history
  kept by the app), shown as a range.
- **P25 Stalled-stage heads-up** (S): a stage "working" for more than 3× its median raises a heads-up.
- **P26 Throughput line in the digest** (S): "3 items finished, 2 wait on you" in the existing digests.
  *Built (wave 4 S4):* "approved since the last digest" instead of "finished" (the app keeps no finish times):
  "Pipelines: 2 wait on you · 3 approved since the last digest · 1 stalled", counts only (open reviews, the user's
  approvals and picks, open stall heads-ups) of this workspace, zero parts left out, no line at all zero. Only on a
  digest that goes out anyway; "since" is the last digest that really went out (a failed send keeps it).

### Polish
- **P27 Ready-for-review notifications** (S): through the existing notify/digest/busy rules.
- **P28 Open folder** (S): reveal a stage's output folder in Explorer (in-window button only).
- **P29 Item report export** (S): markdown summary of an item: stages, outputs, decisions, time taken.
- **P30 Archive finished items** (S): done items collapse off the board but stay searchable.


## 2. Waves

**First wave (must come first, in this order):**
1. P1 manifest + validator + doc page: the contract; nothing else can be built without it.
2. P2 `pipeline_update` tool: so agents write the file safely and the window gets live events.
3. P5 board: the "where is everything" view, the user's main ask.
4. P9 previews: "what did each stage produce", reusing the media checks.
5. P13 approve/redo via Needs you: "what's waiting on me", with the security model settled once.

**Second wave:** P16 A/B picks, P21 cast view, P24 progress/ETA, P7 item timeline, P18 gate settings,
P27 notifications, P6 phone board. Later: the rest, by user pull.

## 3. Protocol sketch (manifest v1)

File: `<workspace>/.orchestrator/pipelines/<pipeline-id>.json` (open question Q1). JSON (the `//` notes below are
illustration only), UTF-8, ≤ 1 MB,
≤ 500 items, ≤ 30 stages. Unknown fields are kept and ignored (forward compatible).

```json
{
  "schema": "content-pipeline/1",
  "id": "shorts",                       // [a-z0-9-], unique in the workspace
  "title": "Short videos",
  "root": "studio",                     // optional, relative to the workspace; all paths resolve under it
  "roles": [
    {"id": "writer", "label": "Scriptwriter", "thread": "writer-1"}   // thread optional
  ],
  "stages": [
    {"id": "script", "label": "Script", "role": "writer",
     "output_dir": "items/{item}/script",  // relative; {item} = item id
     "kinds": ["text"],                    // text | image | audio | video | pdf | data
     "gate": "user",                       // user | auto | check
     "needs": []}                          // stage ids that must be approved/done first (default: previous)
  ],
  "items": [
    {"id": "ep-012", "title": "Episode 12", "created": "2026-12-02T10:00:00Z",
     "stages": {
       "script": {"status": "review",      // todo|working|review|done|redo|failed|skipped
                  "agent": "writer-1", "started": "…", "finished": "…",
                  "outputs": ["items/ep-012/script/v2.md"],
                  "choices": [{"id": "a", "label": "Warm voice", "path": "…/a.mp3"}],
                  "check": {"result": "pass", "evidence": "…/report.md"},
                  "note": "v2 after redo"}
     }}
  ]
}
```

App-owned state is **not** in the manifest: decisions (approved / redo + note / picked choice), their time and
who made them, and per-stage timing history live in the app's data, keyed by workspace/pipeline/item/stage and
the output fingerprint. The board merges both. An agent writing `"approved"` into the file means nothing.

## 4. Security notes

- **Manifest is untrusted input** (agent- or script-written). Strict parse, caps above, all text shown escaped;
  markdown/text previews render as text, never HTML; no URLs fetched, no scripts run from it.
- **Paths:** only relative paths, no `..`, no drive letters/UNC/ADS (`:`), resolved under the workspace (or `root`
  inside it). Then the existing `open_checked` rules on the opened handle: regular file, no reparse point, one
  hard link, final path equals the resolved path, type in `MEDIA_EXTS` (+ `.md/.txt/.srt/.vtt/.json` as text,
  size-capped), never under the app's data/config dirs. Every refusal looks the same.
- **Serving:** previews go through ids the app assigns (pipeline/item/stage/index), never a client-given path;
  same range caps and thumbnails as `v1_media.rs`; `Content-Type` from the checked extension, `nosniff`, no
  inline HTML/SVG. Video/audio don't autoplay.
- **Approve / redo / pick** are safety-relevant (they release work and spend usage): only from the window over wry
  IPC or from the phone as a new signed intent kind (`pipeline_decide`: pipeline, item, stage, verdict, output
  fingerprint, note). Never via HTTP with the shared token, never via an MCP tool an agent can call. The
  fingerprint (a SHA-256 over the listed paths and each file's bytes) means the user approves the exact outputs
  they saw; if a byte changes, the decision is void. Outputs are opened with the preview's checks (plain file, no
  link/junction, one hard link, not a folder, not in the app's dirs, ≤ 200 MB) and hashed from that handle;
  anything else can't be approved. The board caches hashes by size + created/modified/change times + file id
  for ≤ 10 min; the 30 s Needs-you scan rehashes approved cells without the cache; Approve always rehashes.
- **Redo notes** reach the agent as user-authored text through the normal send path (existing taint rules apply).
- **Open folder** (P28) is in-window only and opens only a resolved, checked folder.
- Mutation tests for each guard (path escape, junction, hard link, decision-in-manifest ignored, stale fingerprint).

## 5. Open questions for the user

- Q1 Where does the file live: `.orchestrator/pipelines/` (app tool writes it, recommended) or a plain file in the
  project anyone's own scripts can write too? (Recommendation: tool-written, plus a read-only "import" of an
  external file.)
- Q2 Which stages should wait for you by default: only the last one, or every creative stage (script, voice,
  look)?
- Q3 Video previews: is the built-in player with no thumbnails OK for wave 1, or do you want poster frames (needs a
  frame grabber such as ffmpeg if installed)?
- Q4 Should redo go straight back to the agent, or wait in Needs you for the orchestrator to schedule it?
- Q5 Phone: board read-only first, or approve/redo from the phone in the first release too?
- Q6 One board per pipeline, or one combined "all my content" board across workspaces?
