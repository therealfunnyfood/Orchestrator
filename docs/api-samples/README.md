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

## Pairing by QR code and Replace (0.7.3)

Captured the same way (a throwaway test against the real router, 0.7.3 `rel-073`), with the
QR window replaced by the tests' stand-in (it records the line instead of showing it). The
keys are the test suite's fixed test keys, never real ones; the install id, challenge, client
ids and request ids are random per run, so don't hard-code them. Design: `docs/api-design.md`
§1.3 step 7 and §1.3.1; contract notes: `docs/api-0.7.3-pairing-notes.md` §1.

| Route / step | File |
|---|---|
| GET /api/v1/pairing | `pairing-get.http` |
| POST /api/v1/pairing, request body | `pairing-post-body.json` |
| first valid bundle: held | `pairing-post-202-held.http` |
| a resend of the held bundle, waiting for the user's Allow | `pairing-post-200-waiting.http` |
| a resend after Allow: `enrolled`, with the new client id | `pairing-post-200-enrolled.http` |
| a second device's valid bundle burns the offer | `pairing-post-409-offer-contested.http` |
| the first device's resend after a burn | `pairing-post-200-contested.http` |
| no pairing waiting for this code (every such case is the same answer) | `pairing-post-410-offer-gone.http` |
| a JSON array body, or an unknown field | `pairing-post-400-array-body.http`, `pairing-post-400-unknown-field.http` |
| the QR line and its manual-code form | `pairing-qr-line.txt` |
| Replace: the new client's first signed request, then the replaced client's | `replace-new-client-first-request.http`, `replace-old-client-after.http` |

**The two pairing routes take no credentials.** Send `Host: 127.0.0.1:<port>` and
`Content-Type: application/json`, and nothing else: an `Authorization`, `Orch-Intent`, token
or MCP-secret header, a query string, or any `Origin` is refused (401 / 403). Only these exact
spellings skip request auth: `GET` or `POST` on `/api/v1/pairing` (no trailing slash, lower
case). The body is `{"bundle": {…}}`, at most 4 KiB, where the bundle is the v1 enrolment
bundle (`v`, `dev`, `read_key`, `sign_key`, `pop_r`, `pop_s`; `docs/api-vectors.json` has the
signing strings). Objects only: a JSON array is `400`.

**The QR line** is `orch-pair:v1:<install_id>:<challenge>`: the 26-character install id (the
same one `GET /api/v1/pairing` returns) and a 10-character challenge, both Crockford base32
(`0-9 A-H J K M N P-T V-Z`). Check it in full: at most 64 characters, then
`^orch-pair:v1:[0-9A-HJKMNP-TV-Z]{26}:[0-9A-HJKMNP-TV-Z]{10}` anchored at the true end of the
string (a full-match call, or `\z`; not a `$` that also matches before a trailing newline).
The manual form is `ORCH-XXXX-XXXX-XX` (the challenge alone). When typed, case, dashes, spaces,
`O`/`0` and `I`/`L`/`1` don't matter, and the `ORCH-` prefix is optional. `docs/api-vectors.json`
→ `qr_line` has valid lines, refused lines and typed codes with the reason each is refused.

**Answers.** Keep the exact bundle bytes you sent and resend them (every few seconds) to hear
the state: a resend is a bundle with the same `dev`, `read_key` and `sign_key`, whatever its
signature bytes. `waiting` until the user allows it on the PC (typing the fingerprint the phone
shows), then `enrolled` with `client` (use it as `client=` in your first signed request).
`cancelled`, `contested` and `expired` are the other end states; an end state is answered for
60 seconds after it's reached, then `410`. A different valid bundle for the same code is a
second device: it gets `409 offer_contested` and the first device then hears `contested`.
`410 offer_gone` is the same body for every "no pairing is waiting for this code" case. Under
load, a request may get `503 busy` with `Retry-After: 1` (not captured): retry it; a bundle
that verifies is never refused for load.

**Replace.** A new pairing can replace an existing paired phone (the user picks it on the PC,
and the Allow window names it). The old client keeps working until the new client's first
signed request authenticates. That request revokes the old client (and any other pairing
attempt aimed at it that never connected), in one step, so: keep the old client's keys until
your new client's first request succeeds, then delete them. The old client's stream gets
`client_revoked`, and its later requests get `401 revoked_client`
(`replace-old-client-after.http`).
