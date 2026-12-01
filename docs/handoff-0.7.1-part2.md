# Handoff: finishing API 0.7.1 (part 2)

Written mid-build on 2026-11-29, so the next thread can finish 0.7.1 without re-deriving the
first half. Read `docs/handoff-0.7.1.md` first (the original brief), then this note, then
the files named below. Scope is still exactly docs/api-design.md §8 "0.7.1"; nothing from
0.7.2.

## Done (commits on main, not pushed, no version bump)

- `10791df` (1/n): registry and pairing.
  - `src/api/clients.rs`: `Client`, grants (`check_grants`: 0.7.1 scopes only, no `"*"`
    chat), `lp()`, `req_string`, `enroll_pop_string`, `check_bundle`
    (`deny_unknown_fields`, PoP, equal keys refused), and `verify` (DER, high-S accepted).
  - `src/app/clients_app.rs`: `V1` (guard, pairing, `started_s` that is always set),
    `client_enroll_begin/_bundle/_confirm/_cancel`, `client_revoke(id, &By)`,
    `client_used`, `client_suspect`, `clients_verify` (the startup `CLIENT_ENROLLED`
    check), and `announce_client`.
  - The announcement goes to the hub (`{"kind":"v1","event":"client_enrolled"}`), an
    urgent toast, `notify::toast` and the push to every business workspace's channel,
    ignoring busy mode and digests.
  - `main.rs`: IPC ops `client_enroll_begin/_bundle/_confirm/_cancel`, `client_revoke`
    and `client_clear_suspect`. Replies go through `UiEvent::Pairing` and then
    `evaluate_script("window.orchPairing(...)")`, never on the hub.
  - `IPC_COVERAGE` (WindowAlways) and the mcp.rs protected list are updated.
  - UI: Settings → "API clients".
- `23c1c4b` (2/n): request auth, the router and every read route.
  - `src/api/auth.rs` `Guard::authenticate`. The order is: header, known, revoked, ts,
    start + 1 s, signature, rate limit, nonce. Rate limits count valid signatures only.
  - `src/api/v1.rs`: one `any` handler, merged in web.rs **after** the token-guard layer.
    It does its own Host check, refuses any Origin, reads the raw target, then
    `match_route` against `ROUTES`, auth, dispatch, redaction of JSON replies, and stores
    the reply for idempotent retries.
  - `src/api/v1_routes.rs`: the read handlers, `tagged()` (ETag/304), and `rev_of`.
  - `src/api/v1_writes.rs`: a **stub** (`dispatch` answers 404). This is where the write
    routes go.
  - `events.rs`: `Hub::page()` reads by mid. mid = transcript line number. There's a
    per-key offset index, and the epoch is a hash of the first line. `emit` adds an
    `epoch_seed` to a new transcript's first line.
  - The user agreed: a reset doesn't change the epoch; §4 and Appendix A are updated.
  - Vectors: `v1` in docs/api-vectors.json (req ×2, enroll-pop). `tests/ref_signer.py` is
    the Python reference signer; `python -I tests/ref_signer.py check
    docs/api-vectors.json` cross-checks the vectors.
  - Tests: `src/api/v1_tests.rs` has `serve()`, `T::pair()`, `T::req()` and
    `v1_refuses_agent_credentials`. That last one walks every `ROUTES` entry and
    substitutes `{ws} {t} {item} {name} {mid} {id} {target} {action}`, so new routes are
    covered automatically if they use those parameter names.
- **Live test, passed 19/19** (own instance, ORCH_HOME `orch-test-home-api`, CDP 9337, fake
  CLI confirmed, no real claude.exe). The script is `%USERPROFILE%\orch-scratch-071\live.py`.
  - Paired a client with a Python `cryptography` key through the window IPC, and the
    fingerprints matched.
  - The challenge was absent from state.json, audit.log and orchestrator.log.
  - Read `/`, workspaces, the snapshot (its rev equals the legacy feed's), the 304, and
    messages with `after=` and a stale `epoch` (409).
  - The token header, `?t=`, the MCP secret header, the MCP secret as Bearer, and Origin
    were all refused.
  - The fake notifier logged the announcement. The client is still enrolled in that
    scratch home (`live-client.json` in the scratch folder).

## Left for 0.7.1

Add each route to `ROUTES` (src/api/routes.rs) and its arm to `v1_writes::dispatch`. Bodies
are `#[serde(deny_unknown_fields)]` structs, read with `Ctx::body_as`. Call app functions
with `c.by()` (that's `By::Client(proof)`, with `ProofKind::Request`; `may_start()` is
false and `name()` is `"client"`). Any new protected app function goes in mcp.rs's list.

1. **Stop** (scope `stop`, Class::Stop, so never refused for a full cache):
   - `POST …/threads/{t}/stop`: see web.rs's `stop` handler for the app call.
   - `PUT …/pauses/{target}` `{paused:true}` only; `false` gives 403 `window_only`
     (0.7.2 adds the intent). Use `set_outbound_paused` / `set_workspace_paused` with
     `c.by()`. Check that `by: "client"` and `via: "client:<fp>"` land in the event and
     audit (S7), and that the 0.6.8 push rate limit applies. Look at `outbound_pause_core`,
     which may only know "agent"/"user" today.
   - `PUT /kill-switch` `{on:true}`: only the client's granted business workspaces;
     `scope:"all"` only for a `"*"` grant (S8). `{on:false}` gives 404 or `window_only`.
   - `PUT …/phone` `{feed:false}` / `{decide:false}`: turning either on gives 403
     `window_only`.
2. **Act** (scope `act`):
   - `POST …/needs/{id}/{action}` on non-alert entries, through `need_user(c.by(), …)`.
     Alert entries (urgent, or with a payment, deadline, usage gate, budget or kill-switch
     source) give 401 `intent_required`; `decision`/`manual` entries give 409
     `use_queue_route`.
   - `POST …/queue/{item}/files` (manual file, adds only).
   - `POST …/digests/send-now`, `POST …/notifications/test` (fixed text, R11),
     `POST /usage/refresh`, `POST /app/show`.
   - Check that `stuck` text is never pushed.
3. **Chat** (scope `chat`, per workspace only):
   - `POST …/threads/{t}/messages` `{text, turn_id, attachments?, queue?}`. It's recorded
     with `origin: "client:<fp>"`, and the agent sees "(via <name>)". It must **not** run
     in a paused business workspace: check how `submit_orchestrator`/`send_to_thread` mark
     a message as "you" and add a non-you origin.
   - Dedup `turn_id` over the client's last 200, answering `dup: true`. Put `turn_id` on
     the stored user event and on the replies.
   - `PATCH …/messages/{mid}` (own messages only).
   - `POST /workspaces/{ws}/threads` `{name, task?}` (default model and backend).
   - The queued routes (own messages only; `now` while paused gives 409
     `workspace_paused` and the message stays held).
   - `GET …/questions` and `POST …/questions/{id}/answer` ("via client").
   - `POST …/needs/{id}/answer` on non-alert entries.
4. **SSE** `GET /api/v1/events?ws=&types=`. It's signed like any GET, but it needs a
   streaming `Reply::Raw`; see web.rs's `feed_events`.
   - Visibility per §3.9: read clients get their workspaces' events; status-only clients
     get the counter events with their text removed; events with no workspace go to
     `"*"` read clients only; `client_enrolled` goes to everyone.
   - On `{"kind":"v1","event":"client_revoked","client":id}`, send `client_revoked` to
     that client's stream, then close it.
   - Run `vault::redact` when sending.
   - Add `message_created {thread, mid, thread_epoch, turn_id, origin}` and `turn_delta
     {thread, turn_id, n, text}`. The hub's `delta` broadcasts have no `turn_id` or `n`
     yet.
5. **Tests still owed** (§8 0.7.1):
   - kill switch for A only;
   - queued `now`/`DELETE` on another client's message gives 404;
   - an unsigned pause gives `by:"client"`;
   - an unsigned send doesn't run while paused and is recorded via client;
   - Needs you: alert done, and `use_queue_route`;
   - `stuck` never pushed;
   - events: none for B, status-only `kill_switch` carries no text, no-workspace events
     go to `"*"` only;
   - a duplicate `turn_id` gives `dup: true`;
   - the announcement still goes out during busy mode and with digests on. Add a test:
     the code ignores both, but there's no test yet.
6. **Docs:**
   - orchestrator-api.md (the only file in the private integrations folder you may edit): a short v1 section.
     Pairing, Orch-Sig, the routes and their errors, and that the legacy routes are
     unchanged. Not written yet.
   - CHANGELOG `## 0.7.1 (unreleased)`: not written yet.
7. **Live test again** once writes and SSE exist. Re-run the scratch `live.py` (it pairs a
   new client each run), then add stop, pause and SSE checks.

## Known rough edges to look at

- `status.usage` filters `plan_usage` keys by name (pct/percent/utilization). Check the
  real shape of `plan_usage` and pick the fields explicitly.
- `GET /usage` with a full `"*"` read returns `usage_json()`, which is the window's current
  workspace's split. Make it explicit-ws or app-wide.
- `state` calls `state_json_in` and picks fields from it, which is heavy but correct. A
  leaner builder would be better.
- Unknown client ids: when the shared bucket is empty, the answer is still 401
  `unknown_client`, plus `Retry-After`.
