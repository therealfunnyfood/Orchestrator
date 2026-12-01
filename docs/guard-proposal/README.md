# Guard proposal: the Claude Code command hook (not installed)

Nothing here touches the user's `~/.claude` folder or global settings, `.claude/settings.json` or `.git/hooks`.
Installing any of it needs the user's go (Dock rule H6), and a diff-only re-review first.

Files: `orch_guard.py` (the hook), `test_orch_guard.py` (table of cases, `python -I docs/guard-proposal/test_orch_guard.py`),
`replay.py` (replays real transcripts through the guard to find false positives; read-only).

## Recommendation: a separate project hook, not an extension of Dock's guard

| | Separate project hook (this) | Extend Dock's `dock_guard.py` |
|---|---|---|
| Edits the user's global settings or Dock's guard folder | No (project settings only) | Yes (H6 for both), and Dock's coordinator must agree |
| Scope | This project only | User-level; it exits early unless the cwd or command mentions dock, so a second trigger is needed |
| Tokenizer | Regex over masked text (quotes, heredocs removed), per segment | Dock's real tokenizer: better |
| Tests | 180+ table cases, a replay script, mutation-checked | Dock's test file and replay |

Run it **separately**: the user said not to touch Dock's guard, a second hook costs a few ms, and a bug here cannot break
Dock's threads. If the user later wants one guard, port the rule table onto Dock's `Analyzer` (rules S1-S7, H1, H4-H6
map onto its `ctx.check` calls) and move the test table across.

## Rules (S = self-serve and logged, H = the user's quoted go)

S1 git writes outside the worktree flow · S2 agent-business/Dock/PrivateApp as a workspace · S3 recursive deletes of
roots/home/repo/unset vars · S4 killing orchestrator/claude by name (only exact `Get-Process x | Where-Object Path -like '*target\debug*' | Stop-Process` is exempt) · S5 UI tests (`--ignored`, native_allow) ·
S6 input injection · S7 launching without `ORCH_HOME` · H1 pushes other than `git push` / `origin main` / a release tag ·
H4 the app's data dir · H5 the installed app · H6 the guard itself, its allow file, settings, hooks, `--no-verify`.
The header of `orch_guard.py` is the authoritative list. Dock's S7 ("builds in the main checkout") was judged not
needed here: `cargo` locks its own target dir, and the commit guard already keeps code commits out of main.

## Overrides
- S rules: start the command with `ORCH_GUARD_ALLOW=S1` (PowerShell `$env:ORCH_GUARD_ALLOW='S1';`); logged.
- H rules and `ALL` cannot be lifted from inside a command, and the allow file and the `allow` command are H6 themselves.
  The user runs, in their own terminal:
  `python docs/guard-proposal/orch_guard.py allow H4 --minutes 30 --user "<their words>" --by <owner>` (60 minutes max).
- Log: `<git common dir>/orch-guard.log` (JSON lines, crashes included).

## Install (when approved)
Move `orch_guard.py` to `tools/guard/`, and add to `.claude/settings.json`. The path must come from
`${CLAUDE_PROJECT_DIR}`: a relative path breaks as soon as the shell has `cd`'d anywhere else, and a missing script
exits 2, which Claude Code treats as a block on every tool call.

```json
{
  "hooks": {
    "PreToolUse": [
      {
        "matcher": "Bash|PowerShell|Write|Edit|NotebookEdit",
        "hooks": [
          { "type": "command", "command": "python", "args": ["-I", "-S", "${CLAUDE_PROJECT_DIR}/tools/guard/orch_guard.py"], "timeout": 30 }
        ]
      }
    ]
  }
}
```

Known limits: a crash of the guard lets the call through (exit 1, logged); it is a speed bump, not a security boundary;
regex-level matching can be dodged by determined obfuscation; the ref guard does not protect uncommitted work
(`git reset --hard` resets files before the ref check refuses), only rule S1 does; git skips `pre-commit` for
cherry-pick, revert and rebase, so S1 bans them in the main checkout and `pre-push` is the backstop for the privacy scan.
Dock's lessons applied: the block message names the rule and its override, every block/override/grant is logged, own
scratch dirs and worktrees are exempt, and `replay.py` before every rule change (each false positive is a permanent row
in the test table).
