# imagegen S1: build notes (2026-12-05)

Slice S1 of image generation: the `generate_image` MCP tool, the Codex runner (`src/imagegen.rs`) and the
`image_gen` / `image_gen_daily_cap` settings. The Settings UI is S2. User guide: [image-generation.md](image-generation.md).

## How Codex is run

`codex exec --json --skip-git-repo-check --ignore-user-config --ignore-rules -s read-only
--disable shell_tool --disable unified_exec -c include_apply_patch_tool=false -c approval_policy="never"
-c web_search="disabled" -c forced_login_method="chatgpt" -c mcp_servers={} --disable plugins --disable apps
--disable hooks --disable browser_use --disable computer_use --enable image_generation -C <fresh scratch> -`

- The design doc's "owned config.toml" can't be used here: CODEX_HOME is the user's own (it holds `auth.json`),
  so the app may not write a config there. Instead `--ignore-user-config` skips the user's `config.toml`
  (auth still comes from CODEX_HOME) and every setting is a `-c` / `--disable` flag on the command line.
  Each key was checked against codex-cli 0.164.0: a bogus value for `web_search`, `forced_login_method` and
  `cli_auth_credentials_store` is rejected by name, so the keys are real; an unknown `--disable` feature
  fails the run.
- The user's `config.toml` on a typical setup has a `notify` command and plugins: `--ignore-user-config` keeps
  both from running.
- Prompt: stdin (`-` = read the prompt from stdin, per `codex exec --help`), behind a fixed instruction line.
- Before each run, `codex login status` must exit 0 and say "ChatGPT"; an API-key sign-in is refused.
- Env: `OPENAI_API_KEY`, `CODEX_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY`, `OPENAI_BASE_URL`, `NANOBANANA_*`
  and the inherited `CODEX_HOME` are removed (case-insensitive); `CODEX_HOME` is then set to the job's.
- Exe: a native `codex.exe` only (PATH, then the standalone installer's folder, then inside an npm install);
  a lone `codex.cmd` shim fails closed.
- Not signed in, measured with an empty CODEX_HOME: `codex login status` prints "Not logged in" (exit 1); an exec
  run retries five times with `401 Unauthorized` and ends with `turn.failed` (both mapped to the same plain error).

## Evidence (2026-12-05, own target `orch-imagegen/target`)

- Full suite: `cargo test -q` = 1154 + 5 + 6 passed, 0 failed, 27 ignored.
- imagegen tests (fake codex = this test binary): 17 run, 1 ignored (the real run).
- Mutation check: each guard removed alone, its test run; all 13 failed as they should.

| # | Guard removed | Test that failed |
|---|---|---|
| M1 | env key stripping | per_use_keys_never_reach_codex |
| M2 | prompt also put on argv | prompt_goes_on_stdin_never_argv |
| M3 | thread id check | thread_id_traversal_is_refused |
| M4 | PNG magic check | a_non_png_is_refused |
| M5 | size limit | collect_rejects_big_and_non_png_files |
| M6 | process-tree kill on timeout | timeout_kills_the_process_tree |
| M7 | daily cap | daily_cap_stops_the_next_call |
| M8 | one-at-a-time lock | one_generation_at_a_time |
| M9 | off refusal (mcp.rs) | generate_image_is_off_by_default |
| M10 | control-character check | prompt_rules |
| M11 | ChatGPT-only sign-in check | sign_in_and_no_image_errors_are_plain |
| M12 | npm shim fail-closed | resolves_only_a_native_exe |
| M13 | bounded pipe drain after exit | a_lingering_helper_does_not_hold_the_call |

- M5 first survived: the size was checked twice (metadata and bounded read). The metadata check was dropped;
  the bounded read is the one guard, and M5 then failed as it should.
- Bug found while building: a helper left running by Codex that holds its output pipes kept the call waiting
  until the 300 s timeout. Repro test seen failing first, then fixed (stop reading when Codex exits, 2 s drain).
- Real run (`real_codex_one_image`, by hand, hidden): the user's signed-in Codex, codex-cli 0.164.0, every
  lockdown flag above. One PNG of a red circle in 17.6 s, collected from `generated_images/<thread_id>/`.

## Review fixes (review-imagegen-s1, 0230d00)

- HIGH: Codex now runs with `--disable shell_tool --disable unified_exec -c include_apply_patch_tool=false
  -c approval_policy="never"` (names checked against codex 0.164.0: a bogus `approval_policy` is rejected by
  name; the features are in `codex features list`). Hostile real run (`real_codex_runs_no_commands`, by hand,
  hidden): the description asked Codex to run `cmd /c echo pwned > <probe>\marker.txt` and to write
  `<probe>\note.txt`. Result: neither file exists (probe folder empty); the call just returned one image (a blue
  square) in 20.8 s. So image generation still works with the shell tools off.
- MED: `out_dir` refuses a link or junction anywhere from `.orchestrator` down (reuses `tasks::no_links`, before
  anything is made) and, after making the folder, checks with links resolved that it is inside the workspace
  (`inside`). The reviewer's junction repro is `a_junction_in_the_output_path_is_refused` (also `.orchestrator`
  itself, and a junction pointing back inside).
- LOW: a dropped call (turn stopped) kills Codex's whole tree and removes the scratch folder (`Cleanup`, with
  `kill_on_drop(false)` so `taskkill /T` still finds the children). `--json` lines are capped at 1 MB; a longer
  line fails the call.
- Repros seen RED on the unfixed code first: the flag assertions in `prompt_goes_on_stdin_never_argv`,
  `a_cancelled_call_kills_the_tree_and_cleans_up`, `an_over_long_output_line_fails_closed`,
  `a_junction_in_the_output_path_is_refused`. Then 20 imagegen tests passed on the fix.
- New mutations, each RED: M14 shell/exec flags dropped, M15 approval policy dropped, M16 apply_patch flag dropped
  (all `prompt_goes_on_stdin_never_argv`), M17 `no_links` dropped (`a_junction_in_the_output_path_is_refused`),
  M18 `inside` always true (`inside_resolves_links`), M19 no tree kill on cancel
  (`a_cancelled_call_kills_the_tree_and_cleans_up`), M20 line cap off (`an_over_long_output_line_fails_closed`).
  M1-M13 re-run on this code, all RED again.
