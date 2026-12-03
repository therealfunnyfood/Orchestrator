# Handoff: 0.7.3 slice A (settings, spend and budget from the phone)

Branch `api-073a` in worktree `..\orch-073a`. Build with
`CARGO_TARGET_DIR=%USERPROFILE%\orch-shared-target` (shared with slice B; builds serialize).
Design: docs/api-design.md "### 0.7.3: settings, spend and budget from the phone (design)"
(≈ lines 2262-2368). Not pushed.

**Warning (2026-12-02 20:2x):** while this session worked, a second writer edited this
worktree (src/api/v1_tests.rs pair(), and most of src/api/v073_settings_tests.rs), making
the same fixes minutes apart; the orchestrator's app server was unreachable to sort it out.
Before continuing, make sure only one builder works in `..\orch-073a`.

## Commits

- 75c08cf `settings_v1.rs`: SETTINGS_V1, SETTINGS_USER_KEYS, fields_hash (earlier session).
- 42498c3 scopes `settings`/`spend` (clients.rs SCOPES, NATIVE_ALLOW_SCOPES, check_grants
  sign_key rule, LABELS) + the 2 native-Allow lines in clients_app.rs (orchestrator OK'd)
  + v1_tests pair() presses Allow for all three.
- ed0a269 routes and app side: kinds, Scope::Settings/Spend, routes rows (one block),
  second_kind for the two PUT rows, IPC_COVERAGE (setting_req → V1, new
  set_phone_settings), v1_settings.rs (handlers), settings_v1_app.rs (fields view,
  apply via window functions, switches, settings_changed, SETTING audit),
  setreq_app.rs (request → op mapping, setreq_v1 / list / answer; check_model_id shared),
  schedule_user_in / line_user_in, Schedule.origin/via (sent "via"), store switches,
  main.rs IPC op, ui/app.js toggles + pairing ticks.
- d20657c tests (10, all pass) + routes drop the router's `tainted` list from body fields.

## Decisions to record in docs/api-0.7.3-settings-notes.md (not written yet)

Orchestrator-approved: thread_model targets only a thread of that ws ("orchestrator" →
403 window_only), backend plan|api|auto, model passes the setreq model-id rule;
setting_req's IPC_COVERAGE row → V1. Builder choices: PUT and answer bodies carry
`old_hash` (so a stale view is 409, not bad_signature); every field is required (only a
schedule's removal sends none); the view's `absent` list gives the all-absent hash for
adding a schedule/line; `fields` in views carry the router's `tainted` list, which phones
drop before hashing (the server drops it from bodies); timed busy-mode requests (on:N)
are window_only (their end depends on approval time); setreq target is always "" today
(SetreqV1.target, signed); settings_changed is emitted by the window's own setters
`{op, ws: id|"*", target}` to "*" read clients; the API adds `SETTING <op>[ target]
by=user via=client:<fp>` (setreq: `SETTING <op> request <id> approved|rejected …`); the
app-wide spend switch gates no op yet (no app-wide spend op). Previous-session decisions
are listed in the old version of this file (git show 75c08cf:docs/handoff-073a.md).

## Next steps

1. **Mutation runs** (none done for the new tests yet; do them with no other writer in
   the tree): drop `target` from the setreq rebuild in v1_settings.rs `answer` →
   `a_setting_request_is_answered_for_its_stored_target` must fail; add a key fallback
   (verify with read_key) / skip `pick` → `a_spend_change_is_made_like_the_window…` must
   fail; skip `switch_on` → `switches_and_star_gate_the_ops`; drop the chat `need` for
   schedule → `schedules_need_chat…`; drop `NATIVE_ALLOW_SCOPES` check in clients_app →
   `settings_and_spend_grants_need_the_native_allow`; drop check_cloud_backend /
   check_model_id / the orchestrator refusal in thread_of → `thread_model_takes…`; drop
   target from change_parts → `a_line_change_is_bound_to_its_target`; flip an
   IPC_COVERAGE row to WindowForNow → `settings_v1_is_well_formed`.
2. **Missing tests** from the design list: a setreq vector pair (two targets, same
   fields_hash); an unclassified settings_user key (exists: settings_v1.rs, mutation
   done earlier).
3. **Vectors** (src/api/vectors.rs `intent_vectors` + `intent_vector_string`, then
   `ORCH_WRITE_VECTORS=1 cargo test api_vectors`): one per kind (setting, spend, setreq)
   and a `settings_fields_hash` section per op incl. a list, free text with `\n`, and a
   setreq pair with two targets whose fields_hash is equal.
4. **Effort prompts as setreq thread_model**: not started; only if it maps cleanly onto
   the window's effort-prompt function, else leave 403 window_only and note it.
5. **Docs**: docs/api-0.7.3-settings-notes.md (delta for orchestrator-api.md: routes,
   kinds, labels, SETTINGS_V1 field lists, encoding, errors settings_off / spend_off /
   window_only / stale_view, the decisions above).
   Full run at 731fe32: 617 passed, 2 failed: `api_vectors` ("no intent vector for
   setting": step 3) and `every_agent_written_field_is_listed_as_tainted` (the views'
   `target`: fixed by adding `target` to taint::TAINTED_FIELDS; it failed before the fix).
6. Full `cargo test -q` (known flaky: a_file_planted_beside_the_runtime_stops_the_server,
   a_revoked_id_is_no_way_around_the_unknown_id_bucket), then a fresh Opus reviewer.
