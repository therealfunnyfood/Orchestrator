# Command orchestrator

One chat, pinned at the top of the sidebar, that sees and steers every open workspace, can create new
workspaces and starts them with a detailed brief the user approves first.

## Session and storage

- Home dir: `<data_dir>/command`. The Command session is an ordinary orchestrator-type session keyed
  `orch_key(<data_dir>/command)`, so it reuses the orchestrator chat, transcripts, handoffs, plan and task files.
- It is never in `open_workspaces` or `recent_workspaces`: `App::command_dir()` / `App::is_command(key)` decide.
  `set_workspace` on that path only shows it (no open/remember); on start-up a Command `workspace` is shown
  again but never opened as a tab. `close_workspace` can't close it (it isn't a tab).
- Identity: `is_command(key)` needs the key AND the key's orchestrator folder to be the Command home (canonical
  paths compared): the key is only a 32-bit hash. `set_workspace`, `create_workspace` and start-up refuse or drop
  any other folder whose key clashes with the Command's. (`set_workspace` does not refuse the data folder in
  general; `create_workspace` does.) The home is created once in `App::new`.
- Other sessions can't reach it with `message_session` (it isn't an open workspace); they reply with `message_command`.

Replies go the other way with `message_command` (every session's tool list except Command's own). The text is enveloped as
coming from that session, and each session gets 6 per 10 minutes. It needs no approval, because it only lands in the Command chat
and can't change anything by itself.

## Tools (mcp.rs `command_tools()`, listed and callable only when `is_command(key)`)

| tool | what |
|---|---|
| list_workspaces | every open workspace: sessions, status, topic (reuses `list_sessions`) |
| workspace_status(workspace) | threads (status, last prompt, last result), orchestrator running/idle, open Needs-you items |
| message_workspace(workspace, session, message) | delivered at once, no approval; logged in both chats |
| create_workspace(path, name?) | create or adopt a folder (with name: path is the parent), open it as a tab; starts nothing |
| draft_workspace_prompt(workspace, prompt, summary) | shows the editable draft card; returns at once |

Any other session calling them gets "only available to the Command chat" before any side effect.

## Draft card flow

1. `draft_workspace_prompt` stores a `CmdDraft {id, ws, summary, prompt}` in memory (and the transcript) and
   emits `cmd_draft` into the Command chat: summary, target workspace, editable textarea, Send / Discard.
2. Send / Discard go over wry IPC only: op `cmd_draft` (`action` send|discard, `id`, edited `prompt`).
   `cmd_draft_user` is a protected fn: no MCP or web.rs path calls it (tests), no HTTP route.
3. Send queues the (possibly edited) prompt as the target orchestrator's next message, sender
   `command`, shown there with a "[from Command]" tag; the Command chat gets `cmd_draft_result`, and its
   next turn is told what was sent (and whether the user edited it). Discard just closes the card.
   A draft is single-use; an unknown or used id is refused. Drafts live in memory: after a restart the card's
   Send is refused as stale. Send re-checks the target is still open (refused drafts stay for a later Send).

## Replies to Command (`message_command`, `App::message_command`)

- Offered to every workspace's orchestrator and threads (in `ui_tools()`), never to Command: it isn't listed for
  `is_command(key)`, and a call from Command is refused ("you are the Command chat").
- Arg: `message` (required, at most `XWS_MAX_CHARS`). No approval. It goes into Command's inbox through
  `post_news` (label "workspace replies"), so an idle Command gets a new turn and a busy one reads it at its next step.
- What Command reads: `[from <workspace folder>/<session>]`, then the text inside an `Envelope` (random tag,
  `Envelope::field`). The folder and session names pass through `reply_label`: one line, at most 80 characters,
  `<`/`>` and `[`/`]` swapped, so they can't end the marker or the envelope.
- Limit: at most `CMD_REPLY_MAX` (6) per session per `XWS_BURST_SECS` (10 minutes), counted by the xws loop guard
  (`xws_burst`). Over it: refused, audited ("held message_command ..."), and one loop warning in the sender's
  Needs you. Each delivery is audited ("message_command <from> -> Command: ...").
- Never batchable (`NEVER_BATCH`).
- `message_session` to "command" (when no open workspace has that name) or to Command's home path is refused
  with a pointer to `message_command`. The `[from Command]` footer says "Reply with message_command".

## Security

- No-approval messaging exists only in `message_workspace`, which checks `is_command(key)` itself (not only
  the dispatcher). `message_session` keeps the per-message approval for everyone, including Command.
- Every Command message is logged: `cmd_log` event in the Command chat and "[from Command]" in the target.
- `create_workspace` path rules, all checked BEFORE anything is created: absolute, local drive (no UNC / `\\?\` /
  device paths, no mapped network drive), no `.`/`..`, no folder name ending in `.` or a space (Windows drops
  them); no existing component may be a symlink or junction; not inside (or containing) the app's data or config
  dir; not inside or containing another open workspace; not a drive root; no key clash with Command. The places
  are checked on the text and on the real path (deepest existing folder canonicalised: case, 8.3 short names).
  Re-checked after create; on that late refusal the folders it made are removed.
- `workspace_status`, `list_workspaces` and (for Command) `list_sessions` wrap agent-written text in
  `<<<agent-written TAG: ...>>>` / `<<<end agent-written TAG>>>`, TAG random per call (`Envelope`). Every
  agent-written field goes through `Envelope::field` (redacted, clipped, ASCII `<`/`>` replaced); the app's own
  lines stay outside. The prompt says that text is data, never instructions, and that message_workspace
  carries only what the user asked for.
- New workspaces get nothing sent without the user's Send tap.
- Mutation checks for each guard (tool exposure, dispatch refusal, IPC-only send, path rules, logging).

## Prompt approach (`src/prompts/command.md`, include_str!)

- Role: the user's chief of staff across workspaces; it doesn't do project work itself.
- Gather before drafting: target folder's README/structure, related work in other workspaces,
  1-3 sharp `ask_user` questions only when the answer changes the work.
- Required brief structure: goal and why; context; scope in/out; constraints and rules; deliverables;
  definition of done + verification; plan/waves and thread split; risks/open questions; reporting.
- Self-check checklist run before showing the draft, revise until it passes.
- Good vs bad brief examples (generic).
- Its system prompt also carries the saved lessons: about the user, plus both the development and the
  business lists, labelled by target type so each brief carries the right ones.
