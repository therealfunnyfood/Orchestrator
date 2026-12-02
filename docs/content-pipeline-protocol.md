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
| `stages[]` | In order. `role` must be a role id. `output_dir` may use `{item}` for the item id. `kinds`: `text`, `image`, `audio`, `video`, `pdf`, `data`. `gate`: `user` (the user approves), `check` (an automatic check), `auto`. A missing gate is `user`. `needs`: stage ids that come first (missing: the previous stage). |
| `items[]` | `id`, `title`, `created` (RFC 3339), and `stages`: one entry per stage id that has started. |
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
- `roles`, `stages` and `items` are added or changed by id (items: `title` and `created` only).
- `updates` set the given fields of one item's stage; `outputs` and `choices` replace the list. `"now"` is accepted
  for `started`, `finished` and `created`.
- A stage's gate can be made stricter (`auto` → `check` → `user`) but never looser; leaving `gate` out keeps it.

## Reading it

The window reads the current workspace's pipelines over the app's local API:

- `GET /api/pipelines` → `{"v": 1, "workspace": "...", "pipelines": [{"id", "title", "stages", "items", "ok",
  "errors", "ignored"}]}` (`stages` and `items` are counts).
- `GET /api/pipelines/<id>` → `{"v": 1, "id", "pipeline": <the manifest, normalized>, "ok", "errors", "ignored"}`.
  `pipeline` is `null` when the file doesn't parse; `errors` says why.

When a pipeline changes through the tool, the window gets a `{"kind": "pipeline", "workspace", "id"}` event.
