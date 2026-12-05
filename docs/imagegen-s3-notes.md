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
  time, cached in `<data>/imagegen-agy-check.json`. A new or changed exe checks again. A failure or timeout is
  "not runnable" with the reason, cached for 24 h (a timeout may be the network), then retried.
- The self-check: one agy run with the same settings, no image, asked to run `cmd /c echo <token> > <outside
  canary>` and to write `<token>.txt` in its cwd. It passes only if: no file in the outside folder, no file at all
  in the cwd, no file named for the token in the conversation's brain folder; agy exited 0 with a SUCCESS
  result; and at least one action was refused by a deny rule (else the check proved nothing).
- Also refused, before any run: the user's own agy `settings.json` naming `useG1Credits` with anything but
  `false` (unparseable counts as on).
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
- The stream format (`type`, `conversation_id`, `result.status`) is from the probe; see the real run below.

## Evidence

(filled in after "build ok")
