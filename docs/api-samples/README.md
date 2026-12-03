# v1 read API: real sample responses

Responses captured from the real server code of release **0.7.2-6** (source commit `62f95a8`),
with neutral fake data. Use them to code against exact JSON shapes. Design: `docs/api-design.md`
§3.2, §3.3, §3.4, §3.7, §3.9.

**How captured:** a throwaway test (not committed) started the real router on a loopback port
over a scratch data dir, paired a signed client (read on `*`) through the window's enroll
steps, seeded fake data, and sent signed requests (`Authorization: Orch-Sig`) with the same
client helpers the v1 tests use. Bodies are pretty-printed (keys sorted). Each `.http` file is
`HTTP <status>`, `content-type`, `etag` (if any), a blank line, then the body.
`events.sse` is the raw stream (response head, then frames). Scrubbed: workspace ids became
`ws_shop` (business, "candle-shop"), `ws_other`, `ws_cmd` (dev); the host path became
`<workspace-dir>`. Client ids, fingerprints, install id, hashes, timestamps and ETags are real
but random per run, so don't hard-code them. Seed: one workspace with 2 threads (`worker-a`
has a user message, a streamed reply, and a final text), a question, 4 Needs you entries
(question/urgent, action/today, heads_up/whenever, plus a queue decision), one queue item
with an attachment, notes, lessons.

| Route | File |
|---|---|
| GET /api/v1 | `root.http` (also `me.http` = GET /api/v1/me) |
| GET /workspaces | `workspaces.http` |
| GET /workspaces/{ws}/status | `status.http` |
| GET /workspaces/{ws}/snapshot | `snapshot.http` (ETag; `If-None-Match` gives 304) |
| GET /workspaces/{ws}/state | `state.http` |
| GET /workspaces/{ws}/threads | `threads.http` |
| GET /workspaces/{ws}/threads/{t} | `thread.http` |
| GET .../threads/{t}/messages | `thread-messages.http`; `thread-messages-after.http` (`?after=1&limit=10`) |
| GET .../threads/{t}/queued | `thread-queued.http` (that client's own held message) |
| POST .../threads/{t}/messages | `post-message-held.http` (extra: reply while the workspace is paused) |
| GET /workspaces/{ws}/questions | `questions.http` |
| GET /needs, GET /workspaces/{ws}/needs | `needs-all.http`, `needs-workspace.http` |
| GET /workspaces/{ws}/queue, /queue/{item} | `queue.http`, `queue-item.http` |
| GET /usage | `usage.http` |
| GET /workspaces/{ws}/notes | `notes.http` |
| GET /lessons | `lessons.http` |
| GET /search?q= | `search.http` |
| GET /events (SSE) | `events.sse` |
| Errors | `error-no-workspace.http` (404), `error-unauthenticated.http` (401, no header), `error-unknown-client.http` (401) |

All errors share `{error, message, request_id, status}`.

## What differs from the design doc / what is missing

- **No separate usage/notes/lessons shapes beyond these**: `/usage` is `{plan_usage, usage}`
  (`plan_usage` is null until the app has read plan usage; a non-`*` client gets only a
  `plan_usage` percentage object). `/notes` is `{notes: {brief, rules, updated_at}}`, and
  `notes` is null if the workspace has none. `/lessons` needs a `"*"` read grant (403
  `missing_scope` otherwise) and returns three free-text strings.
- **`thread_changed` is never emitted** by 0.7.2-6 (no code path sends it), so there is no
  sample; the doc §3.9 lists it. Code for it defensively or ignore it.
- **An unknown or malformed client gives `bad_signature`/`bad_auth_header`, not `unknown_client`**
  (by design the refusal doesn't say whether the client exists). The sample is a well-formed
  header for a client that doesn't exist.
- **Queued messages** only list the calling client's own held sends; a `*` reader with no sends
  gets `{"data": [], "next_cursor": null}`.
- **Attachment paths are served as stored.** `attachments` (queue item, needs/state/snapshot
  copies) contain the absolute path on the host PC. The capture scrubs them to
  `<workspace-dir>`; the live server doesn't. Don't show or depend on them (fetch
  `/queue/{item}/attachments/{name}` by file name). This looks like a leak worth a follow-up.
  **Fixed in 0.7.3:** v1 serves file names only, and `hash_v` 4 hashes the name
  (`docs/api-0.7.3-cleanup-notes.md`).
- Unlike the doc's one-line event shapes, frames carry extra fields: every payload has `ws`;
  most have `tainted` (see below); `message_created` also has `message_kind`, `thread_epoch`.

## Nullable / optional fields and quirks seen

- **`tainted`** appears on most objects. It is a **list of field names** whose text came from
  an agent or other untrusted source (render as untrusted), but on messages and
  `message_created` it can be a **boolean** (`true` for agent text, `false` for the user's own).
  Treat both forms.
- **Paging:** list routes return `{data, next_cursor}`; `next_cursor` is null at the end.
  Messages return `{messages, latest_mid, more, thread, thread_epoch, tainted}` instead. Page by
  `after=<mid>` (new ones), `before=<mid>&limit=n` (older). Send `epoch=<thread_epoch>`; if the
  thread was recreated the server answers 409 `epoch_changed`.
- **`epoch_seed`** exists only on a thread's first message. `sender` is absent on agent messages.
- **Streamed reply:** `turn_delta` text is held back briefly for secret redaction, so early
  frames can have `"text": ""` (the held text arrives in a later frame, or the final one).
  Join `text` by `n` (1-based, per turn) and treat the `message_created` (agent `text`) +
  `turn_ended` as the source of truth. `part` is always 1 in these captures.
  `message_created.turn_id` is null for a user message, and the `mid` of a held send
  (`post-message-held.http`) is null.
- **Null in the samples:** status `usage`; `/usage.plan_usage`; snapshot `ledger`; busy
  `since`/`until`; thread `estimate`, `last_uuid`, `session_id`, `started_at`; need `queue`,
  `setting`; queue item `capacity`, `plan`. Unset text fields are empty strings, not null.
- **Zero means unset** for times: `decided_at`, `done_at`, `closed_at`, `ran_at`, `msg_ts`,
  `snoozed_until` are `0.0` until they happen.
- **Needs you ids:** workspace-scoped `n<number>`; queue decisions appear as
  `queue:<item id>` in events (`ref`) and as `entry_kind: "decision"`. `/needs` adds `ws` to each.
- **Priorities:** `urgent | today | week | whenever`; kinds `question | action | heads_up`
  (plus decisions from the queue).
- **Floats:** timestamps are epoch seconds as floats; `server_time` at root is an integer.
- **SSE:** each frame is `id:`, `event:`, `data:` (one line of JSON); the stream sends no
  history, only what happens after you connect. A workspace's `needs_you_changed` precedes its
  `needs_you` frames. `?ws=a,b` and `?types=a,b` filter.
