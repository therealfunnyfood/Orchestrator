# Handoff: finishing API 0.7.1 (part 3)

Written 2026-11-29 by the thread that built the writes and SSE. Read part 2 first. Scope is
still §8 "0.7.1".

## Built (in the working tree, uncommitted at the time of writing)

- `src/app/v1_app.rs`: `v1_send` (origin `client:<fp>`, `via` = the client's name, turn_id
  dedup over the last 200, held while paused and never injected then), `v1_edit` (own
  messages only), the queued routes (own only; `now` while paused gives 409
  `workspace_paused`), `v1_need` (alert → 401 `intent_required`, decision/manual → 409
  `use_queue_route`, message/setting → 403 `window_only`), `v1_answer` (`answer_via`),
  `v1_pause` (unsigned push limit), `v1_kill_switch` (granted business workspaces only;
  `scope:"all"` needs a `"*"` stop grant), `v1_scrub` (vault + token + MCP secrets).
- `Queued` has `via` and `turn_id` (Default derive). `user_event` records `via`, `origin`
  and `turn_id`; the agent reads `(via <name>) <text>` (`Queued::agent_text`).
- `events.rs`: per-key turn (`turn_start`/`turn_end` in the worker loop), replies carry
  `turn_id`, deltas carry `turn_id` and `n`, `turn_ended`, and `message_created` (only while
  a v1 stream is open: `v1_subs`).
- `src/api/v1_writes.rs` (every stop/act/chat route) and `src/api/v1_events.rs` (SSE,
  `visible()` holds the §3.9 rules).
- Router: `Guard::precheck` before the body; `routes::body_cap` per route.
- Review-071a fixes done: structured enrolment records with grants bound and revokes
  re-applied at startup (`app_records`), queue item ETag over the whole redacted item,
  bad-sig list capped, body after auth, saturating page math, rev over the redacted body,
  phone ⇔ sign_key, the IPC handler checks the page's origin, `/settings` drops
  `permission`, token and MCP secrets redacted in replies.

## Done since

- Tests for every §8 item and the review's missing tests (`cargo test`: 191 pass).
- The window shows "via <client>" on chat and queued messages.
- CHANGELOG `0.7.1 (unreleased)`; orchestrator-api.md gets one line (`by: "client"` in
  `pause_changed`), the only the companion app-facing change.
- Live test `%USERPROFILE%\orch-scratch-071\live2.py <pid>`: 27/27 on the fake CLI.

## Left

- Release 0.7.1 (version bump) when the user asks. `/usage/refresh` needs act for `"*"`
  (it runs a plan turn for the whole app) and `/app/show` act anywhere: a build choice
  §3.7 doesn't state.
