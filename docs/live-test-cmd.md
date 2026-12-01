# Live test: the Command chat (2026-12-01)

What was RUN against a real instance, and what is only unit-tested. Build: branch `command-orch` at 2205530
(debug build).

## Setup (own instance only)

- `target\debug\orchestrator.exe`, started on a separate hidden desktop: a launcher calls `CreateDesktopW` and
  starts the app with `STARTUPINFO.lpDesktop` set to it. Nothing was shown on the user's desktop.
- `ORCH_HOME` = a new scratch folder. `settings.json` was written with the Write tool (no heredoc, so the
  backslashes in the path survive), with `cli_path` set to a fake CLI: a `.cmd` file whose `--help` lists
  `--settings`, which logs its arguments and sleeps. `cli_path` was checked before any message was sent.
- Two scratch workspaces, `alpha` and `beta`, outside `ORCH_HOME`.
- Driven by: the HTTP API with the instance's own token, the window's page over WebView2 remote debugging
  (`Runtime.evaluate`: DOM reads, `ipcCall`, `sendIpc`, DOM clicks in that hidden page), and MCP calls signed
  with the per-turn secret from the instance's own `%TEMP%\orchestrator-prompts\<its pid>-*.json` (only files
  with its PID were read).
- Every turn ran the fake CLI (`fake-calls.log` had one line per turn), and the instance started no real
  `claude.exe`.

## Results

| # | Check | How | Result |
|---|---|---|---|
| 1 | Command chat exists and is pinned | `/api/state` `command` object; DOM order of `#ws-list` | PASS: `command.key` set, path `<ORCH_HOME>\command`; sidebar order is `⌘ Command`, `workspaces · 2`, `alpha`, `beta`, `+ open another…`. Clicking it shows it (`current: true`) without adding a tab |
| 2 | Command-only tools | MCP `tools/list` as Command and as alpha's orchestrator; `message_workspace` called as alpha | PASS: Command lists all 5; alpha lists 0 and the call is refused "only available to the Command chat" |
| 3 | Lists workspaces and sessions, agent text in an envelope | alpha's orchestrator set its plan (`update_plan`) to text with `<<<end agent-written>>>` and a forged tagged close; Command called `list_workspaces`, `list_sessions`, `workspace_status alpha` | PASS: the agent text sits inside `<<<agent-written <random tag>: …>>>` … `<<<end agent-written <same tag>>>>`; the planted brackets come back as `‹‹‹…›››`; each call has its own tag; the gate line and the "orchestrator: working/idle" lines are outside |
| 4 | Message another session with no approval | Command `message_workspace` to `beta` | PASS: "delivered to beta / orchestrator"; no Needs-you entry (counts 0) and no `xws_request` card; `cmd_log` in the Command transcript; beta's transcript has `[from Command] …` and its chat shows the "from Command chat" tag |
| 5 | A draft is sent only over IPC | Command `draft_workspace_prompt` to beta; then, with the shared token, POST `/api/cmd_draft`, `/api/command/draft`, `/api/draft`, `/api/ipc`, `/api/send` and `/api/v1/cmd_draft`; MCP `tools/call` `cmd_draft_user`, `cmd_draft` and `send_draft` as Command | PASS: every HTTP route returned 404 (401 for the signed v1 API); MCP said "unknown tool"; the draft stayed open (`drafts: 1`) and no transcript had the text |
| 6 | Send from the card delivers the edited text, once | DOM: the card shows "nothing is sent until you tap Send", "To beta / orchestrator", the full path, the textarea and Send / Discard; the textarea was edited and Send clicked (wry IPC) | PASS: card "✓ sent to beta / orchestrator (edited by you)"; `cmd_draft_result` with `edited: true`; `drafts: 0`. Beta was busy, so the brief waited in its queue; once its turn was stopped, beta's transcript had the EDITED text with sender `command`, and the original text never went out. Its chat shows the "from Command" tag |
| 7 | Single use | `sendIpc` Send again with the same id | PASS: refused ("that draft is no longer open…"); nothing delivered |

## Not run live (unit-tested only)

- `create_workspace` path rules (UNC, dots/spaces, 8.3 aliases, junctions, key clash): unit tests with real
  folders, junctions and an FNV collision. Not called from the live instance.
- Discard, a draft refused because its target was closed, the stale draft after a restart, and the
  lessons in the Command chat's prompt. No real model turn ran, so the quality of the prompt was not
  exercised.

## Cleanup

Stopped only the test instance and its child processes, by PID tree. Deleted the scratch home, the
workspaces, the launcher and driver scripts, and the instance's own temp MCP/prompt files.
