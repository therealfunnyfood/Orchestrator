# Handoff: 0.7.3 slice A (settings, spend and budget from the phone)

Branch `api-073a` in worktree `..\orch-073a` (from main 854fa45). Build with
`CARGO_TARGET_DIR=%USERPROFILE%\orch-shared-target` (shared with slice B; builds serialize).
Design: docs/api-design.md "### 0.7.3: settings, spend and budget from the phone (design)"
(grep it; ≈ lines 2262-2368). Brief: .orchestrator/tasks/task-2.md, subtask A.

## Done (commit on api-073a)

- `src/api/settings_v1.rs` (pure): `SETTINGS_V1` (op, kind setting/spend, app-wide or per
  workspace, window op, target meaning, fixed field list with types), `SETTINGS_USER_KEYS`
  (every key `App::update_settings` reads, phone-safe or not), `encode_field` /
  `fields_hash` (lp per field; text raw; bool 0/1; int, cents, percent decimal; list =
  lp(count) then lp(each), all inside the field's lp; absent/null = ""; unknown keys refused),
  `all_absent`, `change_parts`, `setreq_parts`.
- Tests there: `every_settings_user_key_is_classified` (parses update_settings in app.rs),
  `settings_v1_is_well_formed`, `the_encoding_is_length_prefixed_and_typed`. All pass.
  Mutation run: adding `get("mutant_key")` to update_settings fails the classification test
  (seen, restored). Not yet run: flipping an IPC_COVERAGE row back to WindowForNow (should
  fail `settings_v1_is_well_formed`).
- `IPC_COVERAGE`: the eleven ops moved to `V1("… 0.7.3")`.
- `src/api/mod.rs`: `#[allow(dead_code)] pub mod settings_v1;` — remove the allow once the
  routes use it.

Decisions taken (flag in review, and in docs/api-0.7.3-settings-notes.md):
- Phone-safe settings_user keys: orch_effort, thread_effort, auto_handoff_at,
  check_updates, theme, as ops `user.<key>` (the design's op `thread_model` is the configure
  op, so settings_user keys can't use bare names). orch_model/thread_model defaults stay
  window only (free-form ids reach the CLI command line).
- `busy` fields are `on`, `until` (epoch s, 0 = until off) so a view doesn't go stale as
  time passes; the route converts until → minutes for `set_busy`.
- `schedule`: target = schedule id ("" adds); every field absent = remove; enable = edit
  with `enabled`.
- `line`: target = line id (new id adds); no playbook field (a path); no delete (status
  `killed` instead). All-absent for line → 400.

## Next steps (in order)

1. **Kinds and labels.** `intents.rs` KINDS: `("setting","orch/v1 setting\0")`,
   `("spend","orch/v1 spend\0")`, `("setreq","orch/v1 setreq\0")`; same three in
   `clients.rs` LABELS (slice B also edits clients.rs: keep the edit minimal).
   String: `intent_string(kind, install, client, Some(ws or "*"), parts, ts, nonce)` with
   `settings_v1::change_parts` / `setreq_parts` (setreq: ws is always the route's ws).
2. **Scopes.** `clients.rs` SCOPES add `settings`, `spend`; `check_grants`: both need a
   sign_key (like decide). `routes.rs` Scope::Settings, Scope::Spend; `v1.rs` scope_name.
   Check the window's Clients pane offers them (it reads `clients::SCOPES`).
3. **Switches (store + app).** Per-workspace `phone_settings`, `phone_spend` next to
   `phone_decide` in the per-workspace notes struct (store.rs); app-wide
   `phone_settings_all`, `phone_spend_all` on the store root. Off by default. App fns like
   `set_phone_decide` (app.rs ≈5266): on only when `by.is_window()`, audit, touch. New window
   IPC op(s) (e.g. `set_phone_settings {kind, scope: "ws"|"app", on}`) in main.rs
   handle_ipc + IPC_COVERAGE row `V1("off: stop 0.7.3; on: window only")` + a toggle in the
   Settings → Phone pane (src/web/, find the phone_decide toggle).
4. **Routes** (routes.rs, plus one contiguous block in v1_routes.rs — shared with slice B):
   - `GET /settings/v1` (Read on "*"), `GET /workspaces/{ws}/settings/v1` (Read): each op's
     `{op, kind, target?, fields, fields_hash}` from current state (one entry per schedule /
     line / thread for targeted ops).
   - `PUT /settings/{op}` and `PUT /workspaces/{ws}/settings/{op}`: Auth::Intent("setting")
     with `second_kind` → "spend" (add both rows to `second_kind` and update the
     `routes_are_unique_and_intents_are_0_7_2` test: allowed releases add "0.7.3", intent rows
     may have scope Settings/Spend, the two-kind list grows). Handler: find op (unknown or
     wrong place → 404 not_found; never-ops have no route), `c.pick(op.kind.name())` (a spend
     op under setting → bad_signature), scope check (`need(client, ws or "*", Settings|Spend)`;
     app-wide needs "*"), switch check (ws switch or app-wide switch → `403 settings_off` /
     `spend_off`; the decisions switch is NOT consulted: use `ws(scope, false)`), body
     `{target?, fields, old_hash}` (deny_unknown_fields), new = `fields_hash(op, fields)`,
     verify over `change_parts(op, target, old_hash, new)`, then current hash == old_hash
     else `409 stale_view`, consume, apply through the window's `_in(ws)` function
     (set_digests_in, set_notify_in, set_lesson_scope_in, set_budget_in,
     set_capacity_settings_in, set_mix_in, set_busy, update_settings, configure_thread /
     configure_orchestrator; schedule and line need `_in(ws)` variants of schedule_user /
     line_user — add them and make the window versions call them), emit `settings_changed`
     to "*" read clients (find how v1_events.rs publishes events), audit
     `SETTING <op> by=user via=client:<fp>`.
   - schedule: also `need(client, ws, Chat)` (403 missing_scope), its thread must be in that
     ws (400), and the schedule records `origin: "client:<fp>"` so its later message is sent
     "via" (schedule_tick sends with "you" today: add an origin field to Schedule).
   - `GET /workspaces/{ws}/setting-requests` (Read): pending agent requests of that ws, each
     with `{id, op, target, old fields, new fields, old_hash, new_hash}`; map setreq SPECS
     keys → ops (busy_mode→busy, lesson_scope, budget_*→budget, usage_gates/gate_*/
     paid_api_*→capacity, plan_api_mix→mix, notify_*→notify, digest_times→digests,
     orch_effort/thread_effort/auto_handoff_at/check_updates/theme→user.*; everything else
     (backends, api_mix, max_effort, permission*, models) → not answerable: window_only).
   - `POST /workspaces/{ws}/setting-requests/{id}/answer` `{decision, fields}`:
     Auth::Intent("setreq"); target and op from the STORED request (never the body); scope is
     the op's own (+ "*" and the app-wide switch for an app-wide op; + chat for schedule);
     verify `setreq_parts(id, op, stored_target, old_hash_now, fields_hash(body.fields),
     decision)`; then body hash must equal the request's new hash and current must equal its
     old (409 stale_view); consume; `setreq_decide(id, Approve|Deny)` (the window's own path).
     Effort prompts (perm_prompt entries, v1b_app.rs:209) answered as op thread_model: not
     started — decide with the orchestrator whether it's in this slice.
   - `PUT /workspaces/{ws}/phone`: extend its body with `settings?`, `spend?` (false only;
     true → `403 window_only`). `PUT /phone {settings?, spend?}`: Stop on "*", false only.
5. **Vectors** (src/api/vectors.rs `intent_vectors` + `intent_vector_string`, then
   `ORCH_WRITE_VECTORS=1 cargo test api_vectors`): one per kind; a fields_hash vector per op
   (add a `settings_fields_hash` section: op, fields, encoded hex, hash), including a list,
   free text with `\n`, and a setreq pair with two targets whose fields_hash is equal.
6. **Tests** (new src/api/v073_settings_tests.rs, model on v1b_intent_tests.rs): every item
   under the design's "Tests:" list, each with a mutation run (remove the guard, see it fail,
   restore). Key ones: setreq target A vs stored B → bad_signature (mutation: drop target
   from rebuild); chat/read_key signature → bad_signature (mutation: key fallback);
   `PUT /phone {spend:false}` blocks at once.
7. **Docs:** write docs/api-0.7.3-settings-notes.md (the orchestrator-api.md delta for its
   owner: routes, kinds, labels, field lists from SETTINGS_V1, encoding, errors
   settings_off/spend_off/window_only/stale_view).
