# imagegen S1: build notes (2026-12-05)

Slice S1 of image generation: the `generate_image` MCP tool, the Codex runner (`src/imagegen.rs`) and the
`image_gen` / `image_gen_daily_cap` settings. The Settings UI is S2. User guide: [image-generation.md](image-generation.md).

## How Codex is run

`codex exec --json --skip-git-repo-check --ignore-user-config --ignore-rules -s read-only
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
