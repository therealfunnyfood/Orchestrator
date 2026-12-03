# Handoff: 0.7.3 slice A (settings, spend and budget from the phone)

Branch `api-073a` in worktree `..\orch-073a`. Build with
`CARGO_TARGET_DIR=%USERPROFILE%\orch-shared-target` (shared with slice B; builds serialize).
Design: docs/api-design.md "### 0.7.3: settings, spend and budget from the phone (design)"
(≈ lines 2262-2368). Not pushed.

**Note (2026-12-02):** after the app crash at 20:18 the pre-crash builder process kept
running orphaned (PID 40304) and wrote/committed 42498c3..12bf1be while the resumed session
also edited; it exited at 20:33. Reviewed: coherent. Only one builder since.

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
- 12bf1be `target` in taint::TAINTED_FIELDS.
- c2a3b6a tests strengthened (local backend with a configured local model; setreq past
  its switch). 13 mutation runs, all killed (list in the commit message).
- 8e51af7 vectors: setting / spend / setreq intents (incl. the setreq target pair) and a
  `settings_fields_hash` section for every op; `settings_v1::encode`.
- (this commit) docs/api-0.7.3-settings-notes.md: the orchestrator-api.md delta, every
  decision, and the effort-prompt follow-up (left `403 window_only`: they're ask_user
  questions, not a configure call).

## Next steps

1. Fresh Opus reviewer over 75c08cf..HEAD (crypto/signing area: Opus HIGH), log in
   docs/review-log-<area>.md listing every commit hash.
2. Owner of orchestrator-api.md folds in docs/api-0.7.3-settings-notes.md.
3. Merge after slice B (both touch src/api/clients.rs: here only SCOPES,
   NATIVE_ALLOW_SCOPES, the check_grants sign_key rule and LABELS; clients_app.rs 2 lines).
