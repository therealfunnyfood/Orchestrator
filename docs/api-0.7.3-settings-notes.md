# 0.7.3 settings, spend and budget from the phone: delta for orchestrator-api.md

What slice A built (branch `api-073a`), for the owner of `orchestrator-api.md` to fold in.
Design: docs/api-design.md "### 0.7.3: settings, spend and budget from the phone (design)".
The allowlist and field lists are the code's: `src/api/settings_v1.rs` (`SETTINGS_V1`).

## Scopes, labels, kinds

- New scopes `settings` and `spend`. Like `decide`, each needs a phone's `sign_key` and the
  native Allow dialog when granted (`clients::NATIVE_ALLOW_SCOPES`). A program on this PC
  can't hold them.
- New intent kinds and labels: `setting` = `orch/v1 setting\0`, `spend` = `orch/v1 spend\0`,
  `setreq` = `orch/v1 setreq\0`.
- Strings (after `label ‖ lp(install_id) ‖ lp(client)`, ending `lp(ts) lp(nonce)`):
  - `setting` / `spend`: `lp(ws or "*") lp(op) lp(target) lp(old_hash) lp(new_hash)`
  - `setreq`: `lp(ws) lp(request_id) lp(op) lp(target) lp(old_hash) lp(new_hash) lp(decision)`,
    `decision` ∈ `approve`, `reject`; `ws` is always the route's workspace, also for an
    app-wide op.
- Vectors: `docs/api-vectors.json` → `intents` (kinds `setting`, `spend`, `setreq`, incl. a
  setreq pair with two targets and equal fields) and `settings_fields_hash` (every op).

## Switches

Four, all off by default, turned on in the window only (Settings → Phone; IPC op
`set_phone_settings {kind: "settings"|"spend", scope: "ws"|"app", on}`):
per workspace `phone_settings`, `phone_spend`; app-wide `phone_settings_all`,
`phone_spend_all`. The decisions switch does not gate `setting`, `spend` or `setreq`.
Each change is audited `PHONE SETTINGS|SPENDING ON|OFF [(app-wide)] by=…`.

## Routes

| Route | Scope | Auth |
|---|---|---|
| `GET /settings/v1` | read on `"*"` | req |
| `GET /workspaces/{ws}/settings/v1` | read | req |
| `PUT /settings/{op}` `{target?, fields, old_hash}` | the op's scope on `"*"` + app-wide switch | intent `setting` or `spend` (the op picks) |
| `PUT /workspaces/{ws}/settings/{op}` `{target?, fields, old_hash}` | the op's scope (+ `chat` for `schedule`) + the workspace's switch | intent `setting` or `spend` |
| `GET /workspaces/{ws}/setting-requests` | read | req |
| `POST /workspaces/{ws}/setting-requests/{id}/answer` `{decision, fields, old_hash}` | the op's scope (on `"*"` + app-wide switch for an app-wide op) | intent `setreq` |
| `PUT /workspaces/{ws}/phone` adds `settings?`, `spend?` | stop | req; `true` → `403 window_only` |
| `PUT /phone` `{settings?, spend?}` | stop on `"*"` | req; `true` → `403 window_only` |

View reply: `{ops: [{op, kind, target?, fields, fields_hash}], switches: {settings, spend},
absent: [{op, fields_hash}]}` (one entry per schedule, line and thread for targeted ops;
`absent` is the old hash for adding a schedule or line). Setting-requests reply:
`{requests: [{id, setting, name, old_text, new_text, why, who, careful, revert_minutes,
op, kind, app_wide, target, old_fields, new_fields, old_hash, new_hash, stale}]}`, or
`window_only: true` instead of the op fields.

## Ops (SETTINGS_V1) and fields, in signing order

| op | kind | where | target | fields |
|---|---|---|---|---|
| `busy` | setting | app | — | `on` bool, `until` int (epoch s, 0 = until off) |
| `user.orch_effort`, `user.thread_effort`, `user.theme` | setting | app | — | `value` text |
| `user.auto_handoff_at` | setting | app | — | `value` int |
| `user.check_updates` | setting | app | — | `value` bool |
| `digests` | setting | ws (business) | — | `times` list |
| `notify` | setting | ws (business) | — | `events` list, `phone` text (`""` none) |
| `schedule` | setting | ws (business) | schedule id (`""` adds) | `time`, `days` (`Mon,Wed`; `""` every day), `message`, `thread` (`""` orchestrator) text, `enabled` bool |
| `lesson_scope` | setting | ws | — | `scope` text |
| `thread_model` | setting | ws | thread name | `backend`, `model`, `effort` text |
| `budget` | spend | ws (business) | — | `day`, `week` cents |
| `capacity` | spend | ws (business) | — | `five_hour`, `week`, `week_stop`, `share` percent, `fallback` bool, `cap` cents |
| `mix` | spend | ws | — | `value` int 0–10 |
| `line` | spend | ws (business) | line id (new id adds) | `name`, `status` text, `weekly_budget` cents, `kill_criteria`, `start`, `end` text |

No route: `notes`, `lessons`, and the never list (permission, xws, workspace kind, the API
key, vault, CLI/backend paths, `orch_model`/`thread_model` defaults and every other
window-only `settings_user` key): `404 not_found`.

## Encoding

`fields_hash = sha256hex(lp(f1) ‖ … ‖ lp(fn))` in the op's order. Text raw UTF-8; bool
`0`/`1`; int, cents, percent decimal; list `lp(count) ‖ lp(e1) ‖ …`, the whole as one
field; absent or null = `""`. A key that isn't one of the op's fields is `400`.
The bytes are published as `encoded_hex` in the vectors.

## Errors

`403 settings_off` / `spend_off` (the op's switch), `403 window_only` (turning a switch on;
a request for a setting with no op; the orchestrator as `thread_model` target),
`403 missing_scope` (incl. no `"*"` for an app-wide op, no `chat` for `schedule`),
`409 stale_view` (old hash ≠ current; for `setreq` also: the setting moved since the
agent asked, or the body's fields aren't the request's), `401 bad_signature` (wrong kind
for the op, a chat or read_key signature, a target other than the one signed), `404
not_found` (unknown op, wrong place, business-only op in another workspace, unknown
schedule).

## Effects

Every change goes through the window's own function (`set_budget_in`, `schedule_user_in`,
`line_user_in`, `configure_thread`, `update_settings`, …). Those functions emit
`settings_changed {op, ws: <id>|"*", target}` (to `"*"` read clients), so a window change
and a phone change send the same event and write the same setter audit line; the API adds
`SETTING <op>[ <target>] by=user via=client:<fp>` (setreq: `SETTING <op> request <id>
approved|rejected by=user via=client:<fp>`). A phone-made schedule records
`origin: "client:<fp>"` and its message is sent "via" that client, never "you".

## Design clarifications (decided during the build)

Orchestrator-approved:
- `thread_model` targets only a thread of that workspace; `orchestrator` → `403
  window_only` (its model/backend are app-wide; its effort is `user.orch_effort`). Backend
  `plan|api|auto` only (no `local`); the model must pass the setreq model-id rule (≤80
  chars of `A-Za-z0-9-._:[]/`, no leading `-`).
- `setting_req` IPC_COVERAGE: WindowAlways → V1 (setreq answers allowlisted ops).
- Phone-safe `settings_user` keys are `user.<key>` ops; `orch_model`/`thread_model`
  defaults stay window only; busy as an end time; schedule with every field absent =
  removal; lines have no playbook field and no delete (status `killed`).

Builder choices (flag in review):
- PUT and answer bodies carry `old_hash`, so a stale view is `409`, not `bad_signature`.
- Every field is required, except a schedule's removal (none).
- View `fields` objects carry the router's per-object `tainted` list like every v1 object;
  phones drop it before hashing, and the server drops a `tainted` array from body
  `fields` too. `target` was added to `taint::TAINTED_FIELDS`.
- Timed busy-mode requests (`on:N`) are `window_only`: their end depends on when they're
  approved, so no field list can be signed ahead.
- The setreq target is taken from the stored request (`""` for every op a request maps
  to today) and signed; the body never names it.
- No app-wide spend op exists yet, so the app-wide spend switch gates nothing today; the
  "PUT /phone {spend:false} blocks at once" test uses the workspace spend switch and
  `PUT /phone {settings:false}` for the app-wide one.
- Request → op map: `busy_mode`→`busy`, `lesson_scope`, `budget_*`→`budget`,
  `usage_gates`/`gate_*`/`paid_api_*`→`capacity`, `plan_api_mix`→`mix`,
  `notify_*`→`notify`, `digest_times`→`digests`, `orch_effort`/`thread_effort`/
  `auto_handoff_at`/`check_updates`/`theme`→`user.*`; anything else `window_only`.

## Effort prompts (design changed to match)

- Effort prompts are not answered as `setreq` with op `thread_model` (the earlier design
  text): they are `ask_user` questions raised by `approved_effort` (mcp.rs) and answered
  through the question path (the thread may not exist yet), not through
  `configure_thread`, so they don't map onto the op's fields. They stay `403 window_only`
  (`v1_permission_view`). docs/api-design.md's 0.7.3 § now says so (review-073a LOW 4).
- Kind change: changing a workspace's kind turns its phone decisions, settings and
  spending switches off (fail closed; audited `PHONE <SWITCH> OFF (the workspace kind
  changed)`), since what settings and spend cover depends on the kind.
