# B1 step 0: CLI probe (2026-12-12)

Docs and `claude --help` only; no turns, no session. Installed CLI: **2.1.335 (Claude Code)**.
Sources: code.claude.com/docs/en/{memory, env-vars, cli-reference, hooks, settings, settings-reference}.
"verbatim" = quoted from the page; "summary" = the fetch tool's paraphrase.

## §2.7 "context the CLI loads" sources

| Source | Documented mechanism | Verdict |
|---|---|---|
| Resumed pre-share sessions | App-side: no `--resume` across the share epoch (no CLI mechanism needed) | OK |
| CLI transcripts + memory files on disk | `CLAUDE_CONFIG_DIR` (verbatim: "All settings, session history, and plugins are stored under this path", default `~/.claude`); transcripts + auto memory under `<config dir>/projects/`. Hook read-deny on that dir | OK |
| Auto-memory | env-vars, verbatim: "`CLAUDE_CODE_DISABLE_AUTO_MEMORY` Set to `1` to disable auto memory. Set to `0` to force auto memory on even when `autoMemoryEnabled: false`… When disabled, Claude does not create or load auto memory files". The app must set `1` last (a business-secret `0` must not win) | OK |
| **User `~/.claude/CLAUDE.md` (+ `~/.claude/rules/`)** | No documented per-session switch that drops it **and keeps the project's own CLAUDE.md**. `--setting-sources` docs only say `CLAUDE.local.md` is skipped without `local` and project rules without `project`. `claudeMdExcludes` (memory, verbatim: "lets you skip specific files by path or glob pattern. You can't exclude a managed CLAUDE.md file") never names the user file, and the `--settings` layer isn't in its listed layers ("user, project, local, or managed policy"). | **NO clean mechanism → asked** |
| **Ancestor-folder CLAUDE.md** | `claudeMdExcludes` is documented for exactly this ("ancestor CLAUDE.md files may contain instructions that aren't relevant… skip specific files by path or glob pattern"; "matched against absolute file paths using glob syntax"), but only at the user/project/local/managed layers; a shared session loads none of those (`--setting-sources=`), and `--settings` isn't named. | **Unclear → asked** |
| All CLAUDE.md at once | env-vars, verbatim: "`CLAUDE_CODE_DISABLE_CLAUDE_MDS` Set to `1` to prevent loading any CLAUDE.md memory files into context, including user, project, and auto memory files". Documented, but also drops the shared folder's own CLAUDE.md. | Candidate (see below) |

Options put to the orchestrator:
- **A (recommended):** `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1` on every shared session (one documented switch for
  user + ancestor + project + auto memory), and the app itself puts the shared folder's own root `CLAUDE.md` and
  its in-root import closure (what `policy::imports` already reads) into the appended system prompt. Stricter: no
  lazy nested CLAUDE.md, no `.claude/rules`. Fully documented; no glob semantics to trust.
- B: `claudeMdExcludes` in the app's `--settings` file listing the user file and every ancestor's CLAUDE.md /
  CLAUDE.local.md / `.claude/CLAUDE.md` / `.claude/rules/**`. Relies on two undocumented points (the `--settings`
  layer honours it; the user file is excludable); only D2b's real-CLI canary would show it.

## Other probe items

- **`"onFailure": "block"`** is a real hook key (hooks, verbatim table row: "`onFailure` | no | Whether the action
  that triggered the hook goes ahead when the hook fails: "continue" or "block"… Requires Claude Code v2.1.295 or
  later"). Without it a failing/timed-out PreToolUse hook does NOT block (summary). Exit 2 blocks (summary).
  Installed 2.1.335 ≥ 2.1.295. The app should refuse a shared session on a CLI older than 2.1.295 (fail closed).
- **`--strict-mcp-config`** (cli-reference, verbatim): "Skip the MCP servers configured in places such as
  `.mcp.json`, `~/.claude.json`, or a plugin, and load the ones you pass with `--mcp-config`." Passed on every shared
  session.
- **Import syntax** (memory, verbatim): "Both relative and absolute paths are allowed"; `@~/…` home form in the
  example; "Relative paths resolve relative to the file containing the import, not the working directory";
  "maximum depth of four hops"; "Import parsing skips Markdown code spans and fenced code blocks"; quoted paths are
  not imported (summary); spaces escaped with a backslash (summary). The external-import approval dialog is
  interactive-only (`-p` skips trust dialogs per `--help`).
- **Files loaded from a folder** (memory, verbatim): "loads CLAUDE.md and CLAUDE.local.md from your current working
  directory and the directories above it"; project `./CLAUDE.md` or `./.claude/CLAUDE.md`; `.claude/rules` without
  `paths` frontmatter at launch; subfolder CLAUDE.md "once Claude reads, writes, or edits another file in that
  subdirectory".
- **Mid-session re-resolution:** yes. Hooks `InstructionsLoaded` "Fires at session start and when files are lazily
  loaded during a session" (reasons include `compact`, `nested_traversal`); after `/compact` the project-root
  CLAUDE.md is re-read from disk (summary). With option A none of this applies (the CLI loads no CLAUDE.md).
- **Tool names** `BashOutput`, `KillShell`, `ExitPlanMode`, `Skill`: stay off the hook allowlist (blocked, A2's
  choice kept): a shared session needs none of them; background shells are host-approved Bash.

## Decision (orchestrator, as relayed from the user, 2026-12-12)

**Option A.** Every shared session runs with `CLAUDE_CODE_DISABLE_CLAUDE_MDS=1` (no user, ancestor, project or
auto-memory CLAUDE.md loaded by the CLI), and the app appends the shared folder's root `CLAUDE.md` plus its in-root
import closure to the system prompt itself. The closure fails closed: any import that leaves the root, is a UNC or
device path, or is a link (symlink/junction) pointing outside refuses the session. B (`claudeMdExcludes`) is not
used: it isn't documented for this. Private turns stay byte-identical (golden test `private_args_unchanged`,
captured on 28e745d in `src/runner_golden.json`).
