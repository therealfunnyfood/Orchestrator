# Content pipeline manifest (v1)

A content pipeline is a list of **items** (an episode, a post, a product listing) that each go through the same
**stages** (script, visuals, voice, edit...). One JSON file per pipeline tells the app what exists, where each item
stands and what each stage produced, so the window can show it all on one board.

Any workspace can have pipelines. Agents in the app write them with the `pipeline_update` tool; other tools and
scripts can read the same file.

## Where it lives

`<workspace>/.orchestrator/pipelines/<pipeline-id>.json`

`.orchestrator/` is the app's folder in the workspace (it has a `.gitignore` of `*`). The app writes the file
atomically (a temp file, then a rename), so a reader sees the old file or the new one, never half of one.

## Format

UTF-8 JSON, at most 1 MB, at most 500 items and 30 stages (50 roles; per item stage: 100 outputs, 20 choices).

```json
{
  "schema": "content-pipeline/1",
  "id": "shorts",
  "title": "Short videos",
  "root": "studio",
  "roles": [
    {"id": "writer", "label": "Scriptwriter", "thread": "writer-1"}
  ],
  "stages": [
    {"id": "script", "label": "Script", "role": "writer", "output_dir": "items/{item}/script",
     "kinds": ["text"], "gate": "user", "needs": []},
    {"id": "voice", "label": "Voice", "kinds": ["audio"], "gate": "check"}
  ],
  "items": [
    {"id": "ep-012", "title": "Episode 12", "created": "2026-12-02T10:00:00Z",
     "stages": {
       "script": {"status": "review", "agent": "writer-1",
                  "started": "2026-12-02T10:05:00Z", "finished": "2026-12-02T10:20:00Z",
                  "outputs": ["items/ep-012/script/v2.md"],
                  "choices": [{"id": "a", "label": "Warm voice", "path": "items/ep-012/voice/a.mp3"}],
                  "check": {"result": "pass", "evidence": "items/ep-012/script/report.md"},
                  "note": "v2 after redo"}
     }}
  ]
}
```

| Field | Meaning |
|---|---|
| `schema` | Always `"content-pipeline/1"`. |
| `id` | The pipeline id; the same as the file name. |
| `title` | Shown on the board (≤ 200 characters). |
| `root` | Optional folder, relative to the workspace, that every path in the file resolves under. |
| `roles[]` | `id`, `label`, optional `thread` (the session that usually does this role). |
| `stages[]` | In order. `role` must be a role id. `output_dir` may use `{item}` for the item id. `kinds`: `text`, `image`, `audio`, `video`, `pdf`, `data`. `gate`: `user` (the user approves), `check` (a check stage: passes only when its `check.result` is exactly `pass` (status review/done); anything else, including no `check`, waits for the user (override or redo)), `auto`. A missing gate is `user`. `needs`: stage ids that come first (missing: the previous stage). |
| `items[]` | `id`, `title`, `created` (RFC 3339), optional `cover`, and `stages`: one entry per stage id that has started. |
| `cover` | cover: one of the item's listed files (an output, a choice's `path` or a check's `evidence` of one of its stages), shown as the item's thumbnail on the board. Anything else (a path no stage of this item lists, or one that isn't a plain relative path) is ignored with a reason, never an error. The board fetches it like any preview, through the stage that lists it. |
| `output_dir` watch | Files that appear in a stage's `output_dir` while it is working, in review or redo are added to its outputs by the app (only when `output_dir` has `{item}`: a folder shared by items isn't watched); files you removed from `outputs` are not added back. |
| item stage | `status`: `todo`, `working`, `review`, `done`, `redo`, `failed`, `skipped`. `agent`, `started`, `finished`, `outputs` (files), `choices` (options for the user: `id`, `label`, `path`), `check` (`result`: `pass`, `fail` or `warn`; `evidence`: a file), `note` (≤ 2000 characters). |

**Ids** (pipeline, role, stage, item, choice) are 1-64 characters of `a-z`, `0-9` and `-`, unique in their list.

**Paths** are relative to the workspace (or to `root` inside it). Refused: absolute paths, `..` (or any part made
only of dots and spaces), drive letters, UNC paths and anything with `:`, and control characters. Both `/` and `\`
separate folders.

**Unknown fields** are kept and ignored, so later versions can add fields.

## Decisions are not in the file

Approving a stage, asking for a redo and picking a choice are the user's decisions. The app keeps them in its own
data and shows them over the file. **Any decision-like field in the manifest is ignored**: a field whose name
contains `approv`, `decision`, `decide`, `verdict`, `pick`, `reject`, `redo`, `accept`, `select` or `chose` (so `chosen` too) is dropped when the file is read (the read
API lists what it dropped under `ignored`), and the `pipeline_update` tool refuses it.

The user approves a stage, or asks for a redo with a note, in the window (one Needs-you entry per item and stage
that waits for review: a stage gated by the user whose status is `review` or `done`). A decision is bound to a
fingerprint of that stage's listed outputs: a SHA-256 over the list and each file's bytes. If a byte or the list
changes, the decision no longer counts and the stage waits for review again. Every output must be one plain file
under the workspace (or `root`) to be approved, checked the same way as previews: no symlink or junction, one hard
link, not a folder, not in the app's own folders, at most 200 MB; anything else shows why and can't be approved
(a redo can still be asked). The board reuses a file's hash while its size, its created, modified and change
times and its file id are unchanged, for at most 10 minutes; the Needs-you check (every 30 s) rehashes approved
stages without that cache, and Approve always hashes afresh. If the pipeline file is removed, renamed or broken
while a stage waits for review, its Needs-you entry stays open, saying so, until the user dismisses it. Approving tells the workspace's orchestrator
(`approved: <pipeline>/<item>/<stage>`); a redo sends the note, as the user's message, to the stage's role thread
(or the orchestrator if the role has no thread of this workspace).

## Writing it: the `pipeline_update` tool

Available to the orchestrator and every thread of a workspace, for that workspace only (the workspace comes from the
session, not an argument). Each call reads the file, applies the change, validates the result and writes it; an
invalid result writes nothing.

```json
{"pipeline": "shorts", "title": "Short videos",
 "roles": [{"id": "writer", "label": "Scriptwriter"}],
 "stages": [{"id": "script", "role": "writer", "kinds": ["text"]}],
 "items": [{"id": "ep-012", "title": "Episode 12"}],
 "updates": [{"item": "ep-012", "stage": "script", "status": "review", "started": "now",
              "outputs": ["items/ep-012/script/v1.md"]}]}
```

- `pipeline` is required; the pipeline is created if it doesn't exist.
- `roles`, `stages` and `items` are added or changed by id (items: `title`, `created` and `cover` only). A `cover`
  that isn't one of the item's listed files (after this call's `updates`) isn't saved; the reply says so.
- `updates` set the given fields of one item's stage; `outputs` and `choices` replace the list. `"now"` is accepted
  for `started`, `finished` and `created`.
- A stage's gate can be made stricter (`auto` → `check` → `user`) but never looser; leaving `gate` out keeps it.
  The file is not what the app trusts, though: it keeps its own **gate floor** per pipeline and stage id (the
  strictest gate it has seen, and every `needs` dependency it has seen), kept even if the file is edited by hand,
  deleted and recreated, or a stage is renamed or loses its `needs`. The gate that counts is the stricter of the
  floor and the file. In a pipeline the app has never seen, a stage starts at `user`, or `check` if the file says
  so; never `auto`. Once the app knows the pipeline, every new stage id (a renamed one too) starts at `user`, and
  in a workspace where the app already knows a pipeline, every stage of a file it hasn't seen (a renamed or
  recreated file too) starts at `user`. The
  floor is kept under the file's name (`<id>.json`), never the `id` inside it; a file whose `id` doesn't match its
  name has an error, and a file with errors gets no board state, no review entries and no decisions. Only the user
  can loosen a floor, in the window.

## Reading it

The window reads the current workspace's pipelines over the app's local API:

- `GET /api/pipelines` → `{"v": 1, "workspace": "...", "pipelines": [{"id", "title", "stages", "items", "ok",
  "errors", "ignored"}]}` (`stages` and `items` are counts).
- `GET /api/pipelines/<id>` → `{"v": 1, "id", "pipeline": <the manifest, normalized>, "ok", "errors", "ignored",
  "app"}`. `pipeline` is `null` when the file doesn't parse; `errors` says why. `app` is the app's own state over
  it (`null` if the file has errors): `{"gates": {"<stage>": {"gate", "needs"}}, "cells": {"<item>/<stage>":
  {"state", "fingerprint", "problem", "note", "at", "blocked_by"}}}` with `state` `approved`, `redo`, `awaiting` or
  `""`; `problem` says why the outputs can't be approved (null if they can); `blocked_by` lists needed stages gated
  by the user and not approved for that item.

There is no route that approves or redoes: the window does it over its private channel, never with the API token.

When a pipeline changes through the tool, the window gets a `{"kind": "pipeline", "workspace", "id"}` event.
