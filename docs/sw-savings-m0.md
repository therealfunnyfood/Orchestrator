# M0 evidence: slim flags vs hooks (plan-agent-savings rev 3, task-29)

2026-12-12, Claude Code 2.1.335. 4 real turns, model haiku, run hidden from a shell (no windows), each ended on its own
(`timeout 240` as a backstop; none hit it). Scratch folder and its transcripts deleted afterwards.

## Setup

- Scratch project with `.claude/settings.json`: a `PreToolUse` hook (matcher `Bash`) that runs a tiny Python script,
  which appends a line to `marker-project.txt`.
- Scratch plugin (`--plugin-dir`): `.claude-plugin/plugin.json` + `hooks/hooks.json` with the same kind of hook writing
  `marker-plugin.txt`.
- Every turn: `claude -p "Use the Bash tool once to run exactly: echo hi. Then reply with the single word OK."
  --model haiku --permission-mode bypassPermissions --setting-sources user,project,local --tools Read,Glob,Grep,Bash
  --max-turns 3 --output-format stream-json --verbose`, with inherited `CLAUDE*` env vars removed (as the app does).
  `--setting-sources` matches the app's cloud turns (`src/runner.rs:393`).
- Flags under test: `--disable-slash-commands`, `--strict-mcp-config`, `--exclude-dynamic-system-prompt-sections`.

## Results

| Turn | Flags | Project marker | Plugin marker | Bash calls | First-call prefix (read / write) | Init: skills, slash commands, plugins |
|---|---|---|---|---|---|---|
| T1 | none | written | n/a | 1 | 8,571 (4,974 / 3,595) | 33 skills, 69 commands, 5 plugins |
| T2 | all 3 | **written** | n/a | 1 | 8,373 (4,974 / 3,397) | 0, 0, 5 plugins |
| T3 | `--plugin-dir` only | written | written | 1 | 8,571 (8,569 / 0) | 33, 69, 6 plugins |
| T4 | `--plugin-dir` + all 3 | **written** | **written** | 1 | 8,373 (8,371 / 0) | 0, 0, 6 plugins |

Each marker file had exactly one line per turn. All 4 turns ended `success` with `OK`.

## Conclusions

- **No flag stops hooks.** With all 3 flags, both the project `PreToolUse` hook and a plugin's hook ran. No isolation runs
  were needed (4 of the approved 4-7 turns used). All 3 flags stay in the plan.
- `--disable-slash-commands` removes skills and commands (33 → 0, 69 → 0) but **leaves plugins loaded**, plugin hooks
  included.
- **Smaller saving than estimated** once `--tools` is narrowed: the flags cut only ~200 tokens here (8,571 → 8,373),
  because with `--tools Read,Glob,Grep,Bash` the CLI no longer lists skills in the prompt the way it does with all tools
  (no `Skill` tool). The role's tool list is the main saving, so slice B's estimate for the flags should drop to "≤1k".
  S1 (the app tool subset) and the role itself carry the saving.
- `mcp_servers` was empty in all 4 runs: the account connector seen in app threads didn't load in plain `-p` runs. So
  `--strict-mcp-config`'s saving couldn't be measured here; it's still worth keeping, as a guard against user/project MCP
  servers.
- Haiku's base prompt (~8.5k) is far smaller than the ~20k seen for Opus role threads, so absolute numbers here don't
  carry over to Opus. Only the deltas and the hook results do.
- Cross-session cache: T3/T4 read almost the whole prefix from cache (8,569 / 8,371 of 8,571 / 8,373) a few minutes after
  T1/T2. That's the reuse D relies on (same cwd here; the cross-cwd effect of `--exclude-dynamic-system-prompt-sections` is
  checked in D's E2E).
