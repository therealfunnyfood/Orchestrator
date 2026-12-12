# Legacy `/api/*` scrub audit (K3, bounded)

**Purpose.** Scrub plan `docs/plan-scrub-sink.md` §3 "K3 legacy audit, bounded": one pass over every
legacy route, to see whether stored free text reaches a reply without redaction. No code was changed.
**Scope.** The 48 `.route("/api/...` lines in `src/web.rs:123-189` (the `/api/settings` line holds GET and POST).
`/ws`, `/mcp/{key}`, `/file`, `/static/*` are not `/api` and are covered elsewhere (plan §1 rows 19-20).
The public `/api/v1` router is outside this audit (it scrubs its own bodies).

**Guard.** Every route sits behind `guard` (`web.rs:65-82`): the Host must be `127.0.0.1:<port>` or
`localhost:<port>`, and a token (header `x-orch-token` or `?t=`, constant-time compare) is required except
for `/static/`. The test `api::legacy_tests::legacy_guard_loopback_and_token` (`src/api/legacy_tests.rs:312`)
pins it: a non-loopback or other-port Host gives 403 "bad host"; a missing, wrong, short token or wrong `?t=`
gives 403 "bad token". Callers are the app's own window and local agents, which already hold the token.

## STOP items

**None.** No legacy route returns a stored vault value. The only secret-adjacent fields are names or flags:
`secrets` in `state_json` is `{name, scope, added_at}` (`app.rs:784-788`); `preview_secrets_json` is names and
set times (`app.rs:3864`); `settings_json` gives `api_key_set` / `local_token_set` booleans (`app.rs:2534`);
queue items list secret *names* (`feed_item`, `app.rs:5438`). The app token is returned by `/` and by
`state_json.project.preview` (`app.rs:770`): that is the caller's own token, not a vault value.

## Route table

"Hub" = text went through `hub.emit` / `broadcast`, which redact at write (`events.rs:197`, `:258`); the
transcript on disk is the redacted line. "Store" = `store.json` row or note, stored raw.

| route | method | handler | returns stored free text? | redacted at write or read? |
|---|---|---|---|---|
| `/api/upload` | POST | `web.rs:363` | no (saved path) | n/a |
| `/api/open` | POST | `web.rs:479` | no (ok / "not found: path") | n/a |
| `/api/doc` | POST | `web.rs:458` | yes: any `.md/.txt` file by path | NO (user file viewer, see below) |
| `/api/handoff` | POST | `web.rs:325` | no (fixed delivery word; error strings) | n/a |
| `/api/popout` | POST | `web.rs:548` | no | n/a |
| `/api/claude-projects` | GET | `web.rs:558` | no (paths, counts) | n/a |
| `/api/past-sessions` | GET | `web.rs:569` | yes: titles and first/last prompts of the user's own Claude Code sessions (`claude_projects.rs:165`) | NO (read from the CLI's own files; see Gap 4) |
| `/api/open-url` | POST | `web.rs:830` | no | n/a |
| `/api/check-update` | POST | `web.rs:848` | no (release metadata) | n/a |
| `/api/setup/status` | GET | `web.rs:812` | no (CLI version, login method, email) | n/a |
| `/api/setup/install-cli` | POST | `web.rs:133` | no (ok / error string) | n/a |
| `/api/setup/login` | POST | `web.rs:817` | no | n/a |
| `/api/setup/finish` | POST | `web.rs:823` | no | n/a |
| `/api/efficiency` | GET | `web.rs:136` -> `app.rs:4129` | yes, small: `recent[].task`, `.note` (agent verdict notes) | NO (Gap 3) |
| `/api/timing` | GET | `web.rs:137` -> `app.rs:4040` | no (numbers) | n/a |
| `/api/pipelines` | GET | `web.rs:140` -> `pipeline.rs:475` | yes: manifest titles and parse errors | NO (agent-authored manifest; Gap 5) |
| `/api/pipeline-queue` | GET | `web.rs:631` -> `app/pipeline_queue.rs:20` | yes: output paths, choice labels | NO (Gap 5) |
| `/api/pipelines/{id}` | GET | `web.rs:602` | yes: manifest, board, extras (trail, status, watch) | NO (Gap 5) |
| `/api/pipelines/{id}/file` | GET | `web.rs:617` -> `pipeline_preview.rs:186` | yes: text output files listed in the manifest (`Kind::Text`) | NO (by design, see below) |
| `/api/pipelines/{id}/take` | GET | `web.rs:639` -> `pipeline_takes.rs:328` | yes: a previous take's file | NO (by design, see below) |
| `/api/tuning` | POST | `web.rs:807` | no (ok) | n/a (writes the note raw into the store field, Gap 2) |
| `/api/show` | POST | `web.rs:153` | no | n/a |
| `/api/plan-usage/refresh` | POST | `web.rs:576` | no (usage numbers; error string) | n/a |
| `/api/inbox` | POST | `web.rs:582` | no (saved path) | n/a |
| `/api/queue/drop` | POST | `web.rs:801` | no (saved path) | n/a |
| `/api/money` | GET | `web.rs:158` -> `app.rs:5792` | no: the configured lines and numeric totals per line (`business::Ledger`: week, last week, all time, 8 weekly nets), keyed by the ledger's line column; no ledger rows or thread names | n/a (numbers and line ids) |
| `/api/business` | GET | `web.rs:159` -> `app.rs:5378` | no (ids, names) | n/a. Phone feed |
| `/api/business/{ws}/snapshot` | GET | `web.rs:647` -> `app.rs:5446` | yes: pending items (summary, payload, command, why), needs, schedule messages | queue items refused at write if they hold a vault value (`contains_secret`, `app.rs:6527`); otherwise raw. Phone feed, signed; out of scope of this audit |
| `/api/business/{ws}/events` | GET | `web.rs:665` | yes: business events | bus (redacted at write) + `bound()`. Phone feed; out of scope |
| `/api/business/{ws}/attachment/{item}/{name}` | GET | `web.rs:707` | file bytes (thumb or full) | n/a. Phone feed; out of scope |
| `/api/business/{ws}/decide` | POST | `web.rs:737` | no (refusal text is fixed) | n/a. Phone feed, signed; out of scope |
| `/api/business/{ws}/revise` | POST | `web.rs:768` | no (revision id + hash; payload is checked with `contains_secret`, `app.rs:5818`) | n/a. Phone feed; out of scope |
| `/api/business/{ws}/pause` | POST | `web.rs:775` | no | n/a. Phone feed; out of scope |
| `/api/business/{ws}/unpause` | POST | `web.rs:785` | no | n/a. Phone feed, signed; out of scope |
| `/api/business/{ws}/manual/{item}/file` | POST | `web.rs:790` | no | n/a. Phone feed; out of scope |
| `/api/business/{ws}/manual/{item}/done` | POST | `web.rs:795` | no | n/a. Phone feed, signed; out of scope |
| `/api/needs` | GET | `web.rs:171` -> `app/needs_app.rs:217` | yes: Needs-you title, details, tldr (agent text) | NO (Gap 2) |
| `/api/xws/rules` | GET | `web.rs:172` -> `app/xws_app.rs:500` | no (ids, folder names) | n/a |
| `/api/state` | GET | `web.rs:173` -> `app.rs:741` | yes: thread rows, plans, queued messages, project notes, queue, digest (see Gaps 1, 2) | mixed: Hub-redacted transcripts are not in it; store text is NO |
| `/api/all-threads` | GET | `web.rs:174` -> `app.rs:840` | yes: thread rows (`last_result`, `last_prompt`, `resolved_note`, plan, queue) | NO (Gap 1) |
| `/api/events/{key}` | GET | `web.rs:306` -> `events.rs:312` | yes: raw transcript lines | Hub (redacted at write; transcript is the redacted line) |
| `/api/search` | GET | `web.rs:312` -> `app.rs:326` | yes: transcript snippets | Hub (same transcripts) |
| `/api/stop` | POST | `web.rs:320` | no (bool) | n/a |
| `/api/workspace` | POST | `web.rs:331` | no (path) | n/a |
| `/api/pick-folder` | POST | `web.rs:336` | no (path) | n/a |
| `/api/settings` | GET / POST | `web.rs:180`, `save_settings` `:351` -> `app.rs:2534` | no (settings; key and token as set-flags only) | n/a |
| `/api/image-gen` | GET | `web.rs:182` -> `app.rs:2519` | no (counts; error strings from lookups) | n/a |
| `/api/auth-check` | POST | `web.rs:189` -> `app.rs:2569` | yes, small: `detail` = a failed probe turn's text or error | NO (Gap 3) |

## Gaps (follow-ups; not fixed in K3)

1. **`/api/state`, `/api/all-threads`: thread rows are raw.** `last_result = r.text` and
   `"[failed] {e}"` (`app.rs:1768, 1792`), `last_prompt` (`app.rs:1322, 1570`) and `resolved_note` (`app.rs:4280`,
   clipped only) are written to the store unredacted; `thread_json` returns them whole (`app.rs:674`, via
   `serde_json::to_value`). Queued messages (`m.text`, `app.rs:708`) and plans (`set_plan`, `app.rs:2647`;
   only the emitted copy is redacted) are the same. The Hub copies of these are fine. Fix: redact at the
   store write (`vault::redact_clip` at those five lines), or run `thread_json` through `redact` once.
2. **Project notes and Needs-you text in `/api/state` and `/api/needs`.** `project.brief/rules/tuning/lessons`
   come from the store field copy, set raw (`app.rs:3935-3938`; `brain_convert.rs:556` stores raw `text`, redacting
   only the Brain note body at `:551`). Needs `title/details/tldr` are agent text held raw in the store.
   Fix: redact the field copy where it is set, and `vault::redact_clip` the Needs fields when they are built.
3. **Small agent- or CLI-sourced strings.** `/api/efficiency` `recent[].note/task` (`app.rs:4129`) and
   `/api/auth-check` `detail` (`app.rs:2604-2605`: `r.text` of an error turn, or `e`). Fix: wrap each field in
   `vault::redact_line` before `json!`.
4. **`/api/past-sessions`** returns prompts parsed from Claude Code's own session files (`claude_projects.rs:165`,
   cut to 200 chars only). They are the user's CLI history, not app output, but a pasted secret would show. Fix:
   `redact_line` in `SessionInfo::to_json` (low priority; same data the user can already read in that tool).
5. **Pipelines.** `/api/pipelines`, `/api/pipelines/{id}`, `/api/pipeline-queue` return manifest titles, labels,
   paths and parse errors (`pipeline.rs:475`, `:174`, `pipeline_queue.rs:36`), written by agents, never redacted.
   Fix: `redact_line` on titles, labels and error strings in `list_json`, `to_json` and `pipeline_queue`.

Not gaps: `/api/events/{key}` and `/api/search` (Hub-redacted at write; a secret added to the vault *after*
a line was written is not retro-redacted, which is the same limit as every transcript consumer).

## Files read straight from disk by path

- `/api/doc` (`web.rs:458`): reads any `.md/.markdown/.mdx/.txt` file the caller names, up to 4 MB, and returns the
  text unredacted. **By design: user file viewer.** It shows the user's own notes and docs; redacting it would
  change what the user sees in their own files, and the same caller could read the file with any tool. Residual:
  an agent holding the token can read any such file on disk. That is a path-access question (the guard), not
  a redaction one. Not filed as a gap.
- `/file` (`web.rs:401`): media extensions only (binary), not text. By design.
- `/api/pipelines/{id}/file` and `/take` (`pipeline_preview.rs:186`, `pipeline_takes.rs:328`): text outputs
  listed in the pipeline manifest, within the workspace and served dirs, fail-closed. By design: the board's
  output preview shows what the user is asked to approve; a redacted copy would no longer match the reviewed hash.
- `/api/business/{ws}/attachment/...`: file bytes, phone feed.
