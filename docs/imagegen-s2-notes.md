# imagegen S2: build notes (2026-12-05)

Slice S2 of image generation: the Settings UI for the `image_gen` / `image_gen_daily_cap` settings S1 added.
S1 notes: [imagegen-s1-notes.md](imagegen-s1-notes.md). User guide: [image-generation.md](image-generation.md).

## What changed

- **Settings → Image generation** (`ui/app.js`, `renderImageGenSettings`): a "Let agents make images" switch
  (`image_gen` = `chatgpt` / `off`, default off), a daily-limit number field (1 to `image_gen_cap_max`, checked
  in the page and again by `update_settings`), a Codex status line and today's count. Saves go through
  `localSave` (wry IPC `settings_user`) and re-render through `renderSettings`, so the page keeps its place
  (cards are `Images/Image generation` and `Images/Daily limit`).
- **`GET /api/image-gen`** (read-only, needs the token): `{on, cap, used_today, codex, codex_problem,
  counter_problem}`. It only looks for `codex.exe` (`imagegen::find_codex`, file checks) and reads the counter
  file: no process, no network. The ChatGPT sign-in is still checked on each image, not here.
- `imagegen.rs`: `used_today(file, day)` split out of `take_slot` (same behaviour: a garbled counter still
  counts as the cap), plus `usage_file`, `today` and `find_codex` so the status and the job read the same file,
  date and exe. Agreed with the orchestrator before editing.
- `request_setting_change` now refuses any `image_gen*` setting by name (before, it was only "unknown setting").
- The HTTP refusal already existed (`USER_ONLY_SETTINGS` in `save_settings`); S2 adds the test for it. The phone
  has no `user.image_gen*` op (`SETTINGS_USER_KEYS` lists both as not phone-safe; the classification test
  checks it).

## Tests

- `web::tests::image_gen_is_refused_over_the_shared_token`: POST `/api/settings` with `image_gen`, the cap, or
  mixed with `theme` is refused and changes nothing; POST to the status route changes nothing; control: the
  window path turns it on.
- `web::tests::image_gen_status_reads_the_count`: 403 without the token, today's count read twice without
  taking a slot, a path or a problem for Codex, garbled counter reported.
- `imagegen::tests::used_today_reads_without_counting`.
- `setreq_app::tests::secrets_and_user_only_things_are_refused`: now includes `image_gen`, `image_gen_daily_cap`
  and `Image gen`.

## Mutation checks (each guard removed alone, its test run; all killed)

| # | Guard removed | Test that failed |
|---|---|---|
| M1 | `image_gen*` keys dropped from USER_ONLY_SETTINGS | image_gen_is_refused_over_the_shared_token |
| M2 | status route removed | image_gen_status_reads_the_count |
| M3 | request_setting_change refusal of `image_gen*` | secrets_and_user_only_things_are_refused |
| M4 | enable gate in generate_image (mcp.rs) | generate_image_is_off_by_default |
| M5 | garbled counter read as 0 (fail-closed lost) | daily_cap_counts_and_resets, used_today_reads_without_counting |
| R1 | setreq refusal removed (reviewer) | killed |
| R2 | keys dropped from USER_ONLY_SETTINGS (reviewer) | killed |
| R3 | status route outside the token guard (reviewer) | killed |
| R4 | garbled counter read as 0 (reviewer) | killed |
| R5 | status counting through take_slot (reviewer) | killed |
| R6 | phone `user.image_gen` op added (reviewer) | killed |

Evidence for the commands run is in the review log (`review-log-providers.md`).
