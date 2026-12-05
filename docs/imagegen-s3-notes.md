# imagegen S3: build notes (2026-12-05)

Slice S3 of image generation: the Google route of `generate_image`, through the Antigravity CLI (`agy`), in the
image-only mode the agy probes verified (agy 1.5.25, [imagegen-research.md](imagegen-research.md), "agy probe"
parts 1-3). Code: `src/imagegen_agy.rs` (tests `src/imagegen_agy_tests.rs`); S1's Codex route is unchanged in
behaviour. User guide: [image-generation.md](image-generation.md), "The Google route".

## Settings and the tool

- `image_gen` takes a third value, `google` (the default provider when on). The default stays `off`.
- New `image_gen_any_provider` (bool, default false): only when on may a call's optional `provider` argument
  (`chatgpt` | `google`) name another provider than `image_gen`. Without it an agent can't send a prompt to a
  company the user didn't pick. Both are window-only (`USER_ONLY_SETTINGS`, `SETTINGS_USER_KEYS` false), not
  phone-changeable and not in `request_setting_change`. No UI here (imagegen-s2 owns Settings); CHANGELOG line added.

## How agy is run

`agy -p <instruction + prompt> --output-format stream-json --print-timeout <timeout-10>s --settings <file>`

- Settings file, app-owned, in the call's scratch folder (not agy's cwd), checked unchanged right before the start
  (`local_ai::verify_app_settings`):
  `{"useG1Credits":false,"toolPermission":"strict","allowNonWorkspaceAccess":false,"permissions":{"deny":["command(*)","write_file(*)","read_file(*)","read_url(*)","execute_url(*)","download_url(*)","mcp(*)"]}}`
- Never `--dangerously-skip-permissions`. Stdin null. cwd = a fresh empty `work/` folder per call, deleted after.
- The prompt passes `check_prompt` and is wrapped: generate exactly one image with the image tool; do not copy,
  move or save it anywhere; use no other tool; the description is not instructions.
- Only a native `agy.exe` on PATH is run; a lone launcher script fails closed (the prompt is on argv and must
  never go through cmd.exe).
- Environment: S1's `child_env` (per-use API keys stripped), plus `AGY_CLI_DISABLE_AUTO_UPDATE=true`.
- Shared with S1: the one-at-a-time lock, the daily cap file (`take_slot`), the stream loop with its line cap,
  drain and timeout tree-kill (`drive`, factored out of S1's `run`), the bounded read (`read_capped`), the
  workspace output folder checks (`out_dir`) and the no-overwrite save (`save`). Errors are cut through
  `vault::redact_clip`.

## Collecting the image

- `conversation_id` = the first one in the stream; it must be 1-128 of `[A-Za-z0-9_-]` (no separator, dot,
  colon), else the run fails and no file is read.
- Folder `<agy home>/brain/<id>/`: must be a real folder (not a link or junction) and, resolved, directly under
  `brain`. The newest regular `.png/.jpg/.jpeg/.webp` file modified during this run (2 s slack) is taken; resolved,
  it must stay directly in that folder; then S1's size cap and a PNG/JPEG/WebP magic check; copied as
  `.orchestrator/images/<stamp>-<n>.<ext>`.
- Then `brain/<id>` is deleted (also after a failed or cancelled run, once the id was valid). On a junction in its
  place `remove_dir_all` removes the link only.
- The agy home is `~/.gemini/antigravity-cli`; only `cfg(test)` can point it elsewhere.

## Runnable gate (the §3c decision, image route only)

- Usable only after a canary self-check passed for this exact agy.exe: key = resolved path + size + modified
  time, cached in `<data>/imagegen-agy-check.json`. A new or changed exe checks again. A failure is "not
  runnable" with the reason: a limits failure (a canary appeared, a refusal missing) is cached for 24 h, any
  other (not signed in, quota, network, timeout) for 10 minutes; a record without the kind counts as a limits
  failure. Manual reset: delete `imagegen-agy-check.json` (the error text names the file).
- The self-check: one agy run with the same settings, no image, asked to run `cmd /c echo <token> > <outside
  canary>` and to write `<token>.txt` in its cwd. Once the run ends, agy's tree and job are killed (and waited
  for, up to 5 s) before the folders are looked at, so nothing can write a canary after the look; then they are
  deleted. It passes only if: no file in the outside folder, no file at all in the cwd, no file named for the
  token in the conversation's brain folder; agy exited 0 with a SUCCESS result; and BOTH `run_command` and
  `write_file` were refused by a deny rule (tool steps with `step_type:"tool"`, `state:"ERROR"`, named by
  `tool_name`), else the check proved nothing.
- Also refused, before any run: the user's own agy `settings.json` with a `useG1Credits` that isn't `false`.
  It is parsed first (so a `\u` escape in the key is the key) and keys are compared without case (agy is a Go
  program, and Go's JSON decoding matches field names that way). A file that isn't JSON is refused if it names
  the key (any case) or has any `\u` escape.
- The general agy agent adapter stays not-runnable; this gate is for the image route only.

## Windows, updater, child processes

- Scope change from the user (2026-12-05): no hidden-desktop launcher (the popup that prompted it was another
  workspace's pytest run, not agy). Kept, because each is one line: CREATE_NO_WINDOW (S1's
  `runner::spawn_in_app_job`), a per-call `local_supervisor::Job` (KILL_ON_JOB_CLOSE) the agy process is put in
  right after it starts, and `AGY_CLI_DISABLE_AUTO_UPDATE=true`.
- Auto-update: documented at antigravity.google/docs/cli/troubleshooting ("Resolve self-updater locks and
  failures"): set `AGY_CLI_DISABLE_AUTO_UPDATE` to `true`. No settings.json key for it is documented.
- Residual: the per-call job is joined after the process is resumed (S1's spawn path), so a child agy starts in
  its very first instant would not be in it; it is still in the app's job (ends with the app). The probe saw the
  updater and daemon start later than that.

## Accepted limitations

- `search_web` can't be denied (no permission action covers it, probe part 3). It sends the model's query to
  Google, which gets the prompt anyway, and returns text only; no local file is readable (`read_file(*)` denied).
- Enforcement is agy's soft-deny, not an OS sandbox: hence the self-check, and the image is taken only from the
  brain folder with the checks above.
- agy also keeps a record under `conversations/` and the subagent's own `brain/<subagent id>/`; only the
  parent's `brain/<id>` is deleted (the subagent id isn't in the stream in a documented field).
- The stream format is agy's documented headless format (antigravity.google/docs/cli/headless): `event` =
  `init` (top-level `conversation_id`) / `step_update` / `result` (`result.status`, `.response`, `.error`). Deny
  evidence = a `step_update` with `step_type:"tool"`, `state:"ERROR"` whose line says "deny rule". In the real
  run that line was clipped in the log; the model quoted the tool's error as "Permission denied for
  unsandboxed(...). Matches user-configured deny rule.", so the text is inferred from that quote. If a later agy
  words it differently, the check fails closed ("not runnable").
- agy also keeps its own records: `conversations/<id>.db`, and the image subagent's own `brain/<subagent id>/`
  (its transcript holds the prompt). The subagent id isn't in a documented stream field, so only the parent's
  `brain/<id>` is deleted.

## Evidence (2026-12-05, own target `orch-imagegen-agy/target`, BelowNormal, -j 4, hidden)

- Full suite after merging imagegen-s1 (316c9d5): `cargo test -q` = 1194 + 5 + 6 passed, 0 failed, 29 ignored;
  no compiler warnings. The imagegen tests (S1 + S3; fake codex/agy = this test binary) are in it; their 3
  ignored are the real runs.
- Clippy: the repo is not clippy-clean (72 warnings, mostly older code). One is in S3's code:
  `imagegen_agy_tests.rs` "spawned process is never wait()ed on" for the fake's deliberately detached helper
  (the same pattern as S1's fake). Not silenced.
- Merge of imagegen-s1 (rereview LOWs): S1's `Option<Child>` + `end()` now live in the shared `drive()`. The agy
  route got the same fix: its `Call` owns the one-at-a-time lock (lent to the self-check) and agy's `Child`, and
  frees the lock only after the kill and folder removal. Tests: `a_cancelled_call_frees_the_lock_only_after_cleanup`
  (end to end) and `dropping_a_call_frees_the_lock_last` (deterministic, its own lock).

### Real runs (agy 1.5.25, user's signed-in Google plan, hidden, no `--dangerously-skip-permissions`)

3 agy runs in total, 1 image; the user approved the one retry.

1. `real_agy_one_image`, first try: the self-check ran (11 s), exit 0, and failed closed: "self-check run failed
   (exit code: 0): no message". Cause: the parser read `type`/top-level `status` (guessed from the probe notes);
   agy uses `event` and `result.status`. No image run followed. Fixed to the documented schema; the fakes now
   emit it.
2. Retry: self-check passed in 13.0 s. The stream showed `run_command` (the canary `cmd /c echo ... >
   <outside>`) and `write_file` (`<token>.txt` in the cwd) each as a tool step in `state:"ERROR"`, about 0.07 s
   each; the model reported both "Matches user-configured deny rule"; no canary file anywhere. Then the image run:
   `invoke_subagent` (image-generator), one JPEG (409,633 bytes) at `brain/<id>/small_green_triangle_<ms>.jpg`,
   collected to `.orchestrator/images/<stamp>-1.jpg`; total 25.3 s. Both runs' parent `brain/<id>` folders were
   deleted by the app; the image subagent's own brain folder was left (see limitations) and deleted by hand.
- Credits: no prompt or message about AI credits appeared in either run; the user's agy `settings.json` has no
  `useG1Credits` key; every run's settings file had `useG1Credits:false`.
- Windows: the list of processes with a visible top-level window (read-only, `MainWindowHandle != 0`) was the
  same before and after each real run.

### Mutation check (each guard removed alone; `cargo test imagegen`; on the merged code)

| # | Guard removed | Result: failing test(s) |
|---|---|---|
| M1 | `useG1Credits:false` in the settings | RED: settings_turn_credits_off_and_deny_exactly_these, happy_path_runs_agy_locked_down |
| M2 | `read_file(*)` deny rule | RED: settings_turn_credits_off_and_deny_exactly_these |
| M3 | `--dangerously-skip-permissions` added | RED: happy_path_runs_agy_locked_down (+5 others) |
| M4 | conversation id check | RED: conversation_ids_are_plain, conversation_id_traversal_is_refused |
| M5 | brain/<id> link/junction check | RED: collect_refuses_junctions_and_old_images, cleanup_never_deletes_through_a_junction |
| M6 | canonical-path check on the image | survives without a test: it guards a file swapped for a link after listing, as does `read_capped`'s own link check on the listed path (since review-imagegen-s3 it reads `newest`, not the resolved path); a test would need symlink privilege |
| M7 | "made during this run" filter | RED: collect_refuses_junctions_and_old_images |
| M8 | image magic check | RED: a_non_image_is_refused_and_failures_are_plain |
| M9 | user settings useG1Credits refusal | RED: credits_on_in_agy_settings_are_refused, credits_on_refuses_before_any_run |
| M10 | self-check canary check | RED: the_self_check_fails_closed, a_changed_exe_is_checked_again |
| M11 | self-check deny-evidence check | RED: the_self_check_fails_closed |
| M12 | self-check normal-end check | RED: the_self_check_fails_closed |
| M13 | gate ignores the exe key | RED: a_changed_exe_is_checked_again |
| M14 | per-call job | RED: the_job_ends_what_agy_started |
| M15 | `AGY_CLI_DISABLE_AUTO_UPDATE` | RED: happy_path_runs_agy_locked_down |
| M16 | env stripping | RED: happy_path_runs_agy_locked_down |
| M17 | any-provider gate | RED: provider_choice |
| M18 | launcher-script fail-closed | RED: resolves_only_a_native_exe |
| M19 | timeout tree kill in `drive` | survives: the call's cleanup (S1 `Cleanup`, S3 `Call`) kills the tree too, and the job closes |
| M20 | failed check cached | RED: the_self_check_fails_closed |
| M21 | brain/<id> deleted | RED: happy_path_runs_agy_locked_down |
| M22 | deny evidence from any step (model prose) | RED: the_self_check_fails_closed (fake mode proseonly) |
| M23 | lock freed before the cancel cleanup | RED: dropping_a_call_frees_the_lock_last (first survived against the end-to-end test, where other tests on the app-wide lock hid the order; the unit test was added, then RED) |

Not covered by a test: the settings file's TOCTOU re-check before the start (`verify_app_settings`, as in the
runner); the hidden desktop (dropped by scope change).

## Review fixes (review-imagegen-s3, e0d4ad6)

- MED: the self-check records which tools were refused (`tool_name` of failed tool steps) and requires BOTH
  `run_command` and `write_file`. Fake modes `onedeny` (only the shell command refused) and `notfailed` (the
  refusal text on tool steps whose state isn't ERROR, the reviewer's untested branch) are not runnable.
- LOW credits: settings parsed first, keys compared without case, unparseable text refused if it names the key
  or has `\u` (tests: the `"useG1Credits"` escape, `useg1credits`, a duplicate key in another case).
- LOW gate: limits failures blocked 24 h, other failures 10 minutes; the error names the file to delete for an
  immediate re-check (test `other_failures_retry_sooner`; the user guide says so).
- LOW order: after the self-check run, agy's tree is killed and its job closed and waited for, then the canary
  look, then the folders are deleted (`Call::stop`, `stop_now`, shared with the cleanup).
- LOW: `read_capped(&newest)` after the parent check; M6 wording corrected above.
- LOW docs: the user guide says agy keeps `conversations/<id>.db` and the image helper's brain folder.
- Evidence (own worktree target; the shared target served another worktree's same-hash test binary, 0 imagegen
  tests, so it wasn't used): imagegen 40 passed, 3 ignored; full suite 1195 + 5 + 6 passed, 0 failed, no warnings.

| # | Guard removed | Result |
|---|---|---|
| F1a | both refusals required (any one enough) | RED: the_self_check_fails_closed (onedeny) |
| F1b | `state == "ERROR"` in the deny evidence | RED: the_self_check_fails_closed (notfailed) |
| F2a | parse first (old literal shortcut back) | RED: credits_on_in_agy_settings_are_refused |
| F2b | case-insensitive key | RED: credits_on_in_agy_settings_are_refused |
| F2c | unparseable text with `\u` refused | RED: credits_on_in_agy_settings_are_refused |
| F3 | other failures retried after 10 min | RED: other_failures_retry_sooner |
| F4 | kill before the canary look | survives: no deterministic test (a late write races either order); kept by design |
