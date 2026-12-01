# Guard proposal: the Claude Code command hook (not installed)

Nothing here touches the user's `~/.claude` folder or global settings, `.claude/settings.json` or `.git/hooks`.
Installing any of it needs the user's go (rule H6), and a diff-only re-review first.

Files: `orch_guard.py` (the hook), `test_orch_guard.py` (table of cases, `python -I docs/guard-proposal/test_orch_guard.py`),
`replay.py` (replays real transcripts through the guard to find false positives; read-only).

## Why a separate project hook

It is modelled on a guard from another project but runs on its own, from this project's `.claude/settings.json`: it
needs no change to the user's global settings, a second hook costs a few ms, and a bug here cannot break other projects'
threads. Rules S1-S7, H1, H4-H6 could later be ported onto a shared guard, with this test table moved across.

## Rules (S = self-serve and logged, H = the user's quoted go)

S1 git writes outside the worktree flow · S2 a protected folder (local list, see below) as a workspace · S3 recursive deletes of
roots/home/repo/unset vars · S4 killing orchestrator/claude by name (only exact `Get-Process x | Where-Object Path -like '*target\debug*' | Stop-Process` is exempt) · S5 UI tests (`--ignored`, native_allow) ·
S6 input injection · S7 launching without `ORCH_HOME` · H1 pushes other than `git push` / `origin main` / a release tag ·
H4 the app's data dir · H5 the installed app · H6 the guard itself, its allow file, settings, hooks, `--no-verify`.
The header of `orch_guard.py` is the authoritative list. The source guard's "builds in the main checkout" rule was judged not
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

Known limits: a crash of the guard blocks the call (exit 2, logged), so a guard bug stops agent work until it is fixed
(except a syntax error in `orch_guard.py`: Python can't run it at all and exits 1, which lets the call through);
it is a speed bump, not a security boundary;
regex-level matching can be dodged by determined obfuscation; the ref guard does not protect uncommitted work
(`git reset --hard` resets files before the ref check refuses), only rule S1 does; git skips `pre-commit` for
cherry-pick, revert and rebase, so S1 bans them in the main checkout and `pre-push` is the backstop for the privacy scan.
Path aliases (wildcards, `\\?\` and `\\localhost\c$` forms, trailing dots, `::$DATA`, 8.3 short names, a moved
`~/.claude`) can slip past the settings.json, protected-list-file and S2 path checks alike.
Lessons applied: the block message names the rule and its override, every block/override/grant is logged, own
scratch dirs and worktrees are exempt, and `replay.py` before every rule change (each false positive is a permanent row
in the test table).

## Protected folders (S2): a local list, never in the repo

The repo ships no folder names (`DEFAULT_PROTECTED` is empty). Each user lists the folders agents may read but never
work in, on their own PC:

- `~/.claude/orch-guard-protected.txt`: one absolute path per line (`C:\work\other-project`, `~/notes`,
  `D:/shared/x`); blank lines and `# comments` are ignored. Save it as UTF-8 (or UTF-16 with BOM, e.g. Notepad
  "Unicode" or PowerShell 5.1 `>`).
- `ORCH_GUARD_PROTECTED` in the environment the hook runs in: the same, separated by `;`.

Both only add to the list. A missing file means no extra folders; a file that exists but can't be read (a folder,
no permission, locked, a dangling link, or bytes that aren't valid UTF-8 with no BOM) blocks every call, with no override, until the user fixes it. A malformed line (relative path, bare
drive root, junk) is skipped on its own, and every line that does parse still protects. Writing the file is H6, so an
agent can't shrink its own list.
