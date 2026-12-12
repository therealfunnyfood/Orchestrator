# Orchestrator

**A Windows desktop app that runs a team of [Claude Code](https://claude.com/claude-code)
agents on your project, with a lead agent that plans, delegates and checks the work.**

You give the work to the **orchestrator**, a lead agent. It breaks the work into
tasks and hands each one to a **thread**: a full Claude Code session working in your
project folder. Several threads run at once. The orchestrator answers their questions,
redirects them, passes results between them and checks what they did before it
reports back to you. Everything runs on your own PC, with your own Claude Code login.

<!-- SCREENSHOTS: no images are in the repo yet. Add a main-window screenshot here
     (orchestrator chat + thread sidebar), e.g. docs/images/main.png. -->

## Why it's different

- **A lead agent, not just more tabs.** One orchestrator runs many parallel Claude Code
  threads, keeps the plan, answers their questions and reviews results. Threads have
  roles (builder, reviewer, researcher, docs and more), and task splitting warns when
  two builders would edit the same files.
- **A Needs-you list instead of babysitting.** Questions, approvals and blockers from
  every workspace land in one prioritized list (urgent, today, this week, whenever).
  You can pin, snooze or dismiss entries, get a digest, and set busy mode.
- **It watches your usage and cost.** The status bar shows your plan's 5-hour and
  weekly limits and today's spend. Agents can see it too: the `plan_usage` tool gives
  the 5-hour and weekly use and when they reset, and a short usage line in each
  session's context updates as usage moves. A 0-10 slider per project splits work between your
  Claude plan and API credits, and daily and weekly budget caps stop runaway spending.
- **The right model for each task.** The orchestrator picks Haiku, Sonnet or Opus and
  an effort level per thread, then records each turn's time and cost so it can tune
  those choices and make its time estimates more realistic.
- **Work survives usage limits.** When a plan limit stops a thread or the orchestrator,
  it picks up where it left off after the limit resets, including after an app update.
  Long orchestrator conversations hand off to a fresh session on their own.
- **Command: one chat above all workspaces.** A pinned chat sees every open workspace,
  messages other sessions, creates new workspaces and drafts a detailed starting brief
  that you edit and approve before it is sent. Orchestrators and threads can reply to it
  with `message_command`: each message is marked as coming from that session, no approval
  is needed, and each session can send 6 per 10 minutes.
- **Optional local AI that gets out of the way of games.** Run some turns on a local
  model on your own GPU (off by default, nothing downloads without your OK). A shared
  GPU-lock file protocol lets other GPU apps take the GPU, and Gaming mode releases it
  while you play. Local turns cost nothing and get capped safety levels.
- **A signed API for a phone companion.** Pair a phone, and it can read your
  workspaces and approve or reject items. Each decision is signed on the phone (with
  its biometric check), tied to exactly what you saw, valid once and for two minutes. The local API
  token alone can never approve anything.
- **Guard rails you can verify.** Per-project permission levels, a kill switch,
  secrets encrypted with Windows DPAPI and redacted from every transcript, and a
  hash-chained audit log. Development of the app itself follows the same rule:
  every change is reviewed before it ships, and the review logs are in `docs/`.

## More features

- **Live everything.** Watch every thread stream in real time and jump into any of
  them. Messages you send while an agent works go straight into its current turn.
- **Your real Claude Code.** Threads use your own login, settings, `CLAUDE.md` files,
  MCP servers and permission rules. `/import` brings in an existing project with its
  history.
- **Several workspaces at once**, each with its own orchestrator, threads, brief and
  rules, all working in the background while you look at one.
- **A Brain of plain Markdown notes** per workspace plus a central one, which agents save and search, with a weekly tidy you approve in the window and an Open in Obsidian button. See [docs/brain.md](docs/brain.md).
- **Permission levels** from full access to plan-only, with approval cards in the chat.
- **Handoff** to a fresh session when a conversation gets long, with pop-out windows,
  a command palette, tray mode and start at sign-in.
- **Business workspaces** for work that reaches the outside world: an approval queue
  only you can decide, an inbox, a Money tab, budget caps, scheduled routines and
  capacity checks against your plan's usage. See below.
- **Image generation (optional, off by default)** through your ChatGPT plan's Codex CLI:
  plan limits, never API money. See [docs/image-generation.md](docs/image-generation.md).
- **Local and private.** No telemetry and no account with this app. Your work goes
  only to Anthropic, through Claude Code (and image descriptions to OpenAI, only if you
  turn image generation on).

*Content pipelines* are in as a first wave: a board with previews, and Approve / Redo
in the app window (not yet from the phone).

At *Full access*, threads can run commands and edit files in the workspace without
asking. Only use that level on folders you're comfortable with.

## Requirements

- Windows 10 or 11 (64-bit) with the Microsoft Edge WebView2 Runtime (built into
  Windows 11).
- [Claude Code](https://claude.com/claude-code). The first-run setup installs it if
  it's missing.
- A Claude Pro or Max plan, an Anthropic API key, or both.

## Install

1. Download `Orchestrator-Setup-<version>.exe` from [Releases](../../releases).
2. Run it. It installs for your Windows account (no admin rights) and adds Start
   menu and desktop shortcuts.
3. On first launch, a short setup asks how you want to pay for Claude:
   - **Your Claude plan** (Pro or Max): it checks for Claude Code, installs it if
     needed, and signs you in through your browser.
   - **An API key** from [console.anthropic.com](https://console.anthropic.com/settings/keys).
   - **Both**, with a slider for how much runs on each.

The installer is unsigned, so Windows SmartScreen may warn you. Choose
*More info → Run anyway*. It needs the Microsoft Edge WebView2 Runtime, which is
built into Windows 11; the installer links to it if it's missing.

To update, click **⬆ update** in the status bar when a new version is out. It
downloads the installer, checks it against the release's checksum, and restarts into
the new version. You can also run a newer installer by hand.

Each release publishes `orchestrator.exe.sha256` so apps that pin the Orchestrator
binary can verify an update. It is one line in `sha256sum` format,
`<64 lowercase hex>  orchestrator.exe`, giving the hash of the `orchestrator.exe` the
installer puts in `%LOCALAPPDATA%\Programs\Orchestrator`. URL:
`https://github.com/therealfunnyfood/Orchestrator/releases/download/v<version>/orchestrator.exe.sha256`.

To uninstall, use Settings → Apps → Installed apps → Orchestrator.

## Using it

- **Orchestrator** (Ctrl+1): describe the work. It plans, starts threads, waits for
  them, checks their results and reports back with links to each thread.
- **Threads**: every thread shows live status in the sidebar. Click a thread to
  open it, click a link to open it beside the chat, or pop it out into its own
  window (⧉). Each thread has a task list, and threads can ask you multiple-choice
  questions and show you images, video, audio or PDFs.
- **Files**: click a file path in any message to show it in Explorer (Ctrl+click
  opens it in your editor). Markdown files open rendered in a tab inside the app.
- **Composer**: messages stream in as they're written. A message you send while a
  turn runs goes straight into it (Claude reads it at its next step, like in Claude
  desktop); Alt+Enter queues it for after the turn instead. You can edit or retry
  earlier messages (the conversation branches from that point), and paste or drop
  images and files.
- **Resolve**: mark a thread you're done with as resolved (✓ resolve in its header,
  or right-click it). The orchestrator resolves threads when their work is finished.
  Resolved threads sit in a collapsed group at the bottom of the sidebar and reopen
  when they get new work.
- **Handoff**: when a conversation gets long, click **⇄ handoff** in any chat's header
  (or type `/handoff`). The agent writes a handoff and the chat continues in a fresh
  session that starts from it.
- **Workspace**: the project folder it works in. Each workspace has its own
  orchestrator conversation, threads, brief and rules. You can have several open at
  once: they're listed at the top of the sidebar, each one keeps working while you
  look at another, and **+ open another workspace…** adds one. `/import` brings in a
  Claude Code project, including its history, your rules and its unfinished work.
- **Tray**: closing the window keeps everything running in the system tray.
  Right-click the tray icon → Quit to stop.

Type `/` for commands, or press Ctrl+Shift+P for the command palette.

### Business workspaces

A workspace can also run work that reaches the outside world, like publishing listings,
answering buyers or spending money. Set **Settings → Workspace type → Business**. Development
workspaces are unaffected. In a business workspace, the orchestrator's instructions swap
the development-specific parts (model choice, kinds of work) for business ones: follow the
playbooks in `pipelines/`, judge work by expected profit, put paid orders first, run the
weekly review, and learn from rejected items. The rest is the same text in both modes.

- **Approval queue.** Agents can't send, publish or spend anything themselves. They propose
  each action with `queue_item`: its type, business line, expected value, risk, the exact
  payload, and attachments such as images or PDFs. You review it in the **✓ Queue** tab and
  choose **Approve**, **Edit, then approve** or **Reject** (with a one-line reason). The
  orchestrator gets every decision, including your reasons, and learns from rejections.
  Agents execute only what `list_approved` returns, then record the result with
  `complete_item`.
- **Only you can approve.** Decisions go from the app window straight to the app over a
  private channel. That channel can't be reached over the local API, which agents can use.
  Approving stores a hash of the payload and of every attachment's contents. If anything
  changes after that, the approval is void and the item is never executed.
- **Inbox.** Paste text or drop files into the Inbox box at the top of the Queue tab, or
  press **Ctrl+Alt+I** anywhere to save what's on the clipboard (text or an image). Each
  capture is saved as `<workspace>/inbox/YYYYMMDD-HHMM-<slug>.md`, with images and files
  next to it, and the orchestrator is told so it can triage it.
- **Notifications.** Windows notifications for urgent queue items, finished scheduled runs,
  budget alerts, orders at risk and usage gates. Choose which in **Settings →
  Notifications**. Optionally push them to your phone through ntfy.sh or your own Telegram
  bot (its topic or token goes in the vault). Only a one-line summary is sent, never an
  item's payload.
- **Manual tasks.** Some items you do by hand in another app (`manual_image`, or anything
  with `who_executes: user`). Their card shows each prompt with a **Copy** button and has a
  drop zone that saves your files to `inbox/images/<item-id>/`. **Done** tells the
  orchestrator the files are in.
- **Phone feed (read-only).** With **Settings → Phone access** on, a companion app on this
  PC (such as the companion app relay) can read a workspace's business feed over the local API.
  The feed covers pending items with their exact payloads, today's deadlines and usage,
  money totals, schedules, attachment thumbnails, and a live event stream with push hints.
  Nothing can be approved or changed through it. It's off by default.
- **Phone approvals (signed).** Pair a phone in **Settings → Phone → Paired phones**: scan the
  QR code the window shows (or type its short code), or paste the phone's bundle. A
  separate Allow window lists the permissions you're granting for each workspace, and you
  type the fingerprint the phone shows to confirm. The QR code is hidden from screenshots
  and screen sharing. A new pairing can **Replace** an existing phone: the old one keeps
  working until the new one's first request gets through, then it's removed. If you grant
  it, a paired phone can also change safe settings (notifications, digests, schedules) and
  spending limits; everything else needs the app window. Phone decisions are allowed per
  workspace. The
  phone can approve or reject only with a Face ID signature that Orchestrator verifies
  against the paired key. The signature has to match the item's current content, be under 2
  minutes old and use a fresh nonce. The local API token alone can never decide.
- **Business lines and the Money tab.** Lines (ventures) are data: an id, status (testing,
  active, paused or killed), playbook, weekly budget, kill criteria and dates.
  - **Adding lines.** You add and change lines in the **$ Money** tab. The orchestrator
    proposes new ones with `propose_line` (a `new_venture` queue item) and asks to pause or
    kill one with `update_line_status`. Both take effect only when you approve them.
  - **Tagging threads.** Threads tagged with a line count against its weekly budget. A line
    over its budget is paused automatically, and only paid-order threads start for it. A
    tagged thread's usage is written to `ledger/ledger.csv` when it's resolved.
  - **The Money tab** shows revenue, fees, costs, agent usage and net for this week, last week
    and all time. Per line, it adds profit per hour of your time (from `hours` rows) and per
    dollar of usage, an 8-week chart, and days left against the kill criteria for lines in
    testing.
- **Readable copies.** Each item is also written as a read-only Markdown file in
  `<workspace>/queue/pending|approved|rejected|done|void/`. Editing or moving those files
  changes nothing. Every queue event is appended to `<workspace>/queue/audit.log`.
- The sidebar and the tray icon show how many items are waiting for you.
- **Kill switch.** **⏸ Pause outbound** (status bar or Queue tab) stops agents from getting
  any approved item until you resume. The tray menu has the same switch for every business
  workspace at once. **Pause workspace** stops every running turn in it and holds thread
  news and automatic turns until you resume. Your own messages still go through. Only you
  can flip these, from the app window.
- **Secrets.** Add API keys and tokens in **Settings → Secrets**. They're encrypted with
  your Windows account (DPAPI) in their own file, never in the app's state, and redacted
  as `[secret:NAME]` from every transcript, live view, queue item and log the app writes.
  A secret is scoped to **approved actions only** (the default) or **all sessions**:
  - **Approved actions only:** an agent writes a queue item with a PowerShell `command`
    that reads `$env:NAME` and lists `NAME` in `secrets`. After you approve it,
    `run_approved` runs exactly that command, once, with the secret set, and the access is
    logged.
  - **All sessions:** the secret is an environment variable in every thread. Use this only
    for harmless keys.

  Claude Code's own session files (`~/.claude/projects`) are outside the app, so they
  aren't redacted.
- **Budget caps.** Set daily and weekly dollar caps in **Settings → Budget**. They count the
  work's cost at API rates, on the plan or the API. The status bar shows today's spend
  against the cap. At 80% you're notified. At 100%, new threads only start for paid orders
  (`spawn_thread` with `priority: "paid-order"`), and the orchestrator is told why.
- **Scheduled routines.** In **Settings → Schedules**, have the app send the orchestrator a
  message at set times, for example "08:00 every day: morning run". The orchestrator can
  propose schedules with `propose_schedule`, but they only run once you confirm them. A run
  is skipped (and the skip logged) when the workspace is paused, its budget is spent, or the
  previous run is still going. A schedule can also wake a **standing thread** directly,
  for example `market-watch` every day at 06:00. Its report then goes to the orchestrator.
  Standing threads show 🔁, their next run and their usage this week in the sidebar, and
  the orchestrator doesn't resolve them. Schedules run while the app is in the tray. To keep them
  going after a restart, tick **Settings → About → Start at sign-in**, which starts the app
  minimized when you sign in to Windows.
- **Usage-aware admission control.** For a workspace that runs on your Claude plan, the app
  makes sure paid work can be finished. All amounts are in **weekly points**, meaning
  percentage points of the plan's weekly limit.
  - `usage_status` reports the 5-hour and weekly usage, reset times, the last hour's burn,
    and what's projected to be left before a time. It also shows the usage per kind of work,
    learned from your own history. If usage is unknown, it says so.
  - `send_offer`, `accept_order` and `publish_gig` items must give an estimate and a
    deadline. The app checks that the reserved orders plus the new one fit in 50% of the
    usage projected to be left before the deadline. If they don't, the card is red, and
    approving it takes a second click.
  - Accepted orders are held with `reserve_capacity` and `release_capacity`.
  - At 70% of the 5-hour window or 60% of the week, only `paid-order` threads start. At 80%
    of the week, running non-paid threads are asked to checkpoint and stop.
  - Every 30 minutes, a watchdog warns you and the orchestrator about orders that may miss
    their deadline.
  - Optionally, paid-order threads (and only those) can finish on the API when the plan
    runs out, up to a dollar cap per order.
  - Set the thresholds in **Settings → Usage**.
- **Audit log.** `<workspace>/queue/audit.log` records every item queued, approved,
  rejected, executed or voided, and every pause and resume. Each line ends with a hash
  that chains it to the line before. The file is read-only, and if anything edits it
  outside the app, the next entry records a `TAMPER:` line.

### Permission levels

Set per project (🛡 in the status bar, `/permissions`, or Settings). Each thread can
override it from the Threads tab.

| Level | What threads can do without asking |
|---|---|
| Full access | everything |
| Auto | routine actions; Claude Code's safety check asks you about risky ones |
| Edits OK, ask for the rest | edit files; commands and other actions need your OK |
| Ask for everything | read; anything that changes something asks first |
| Plan only | read and plan; nothing can be changed |

An approval shows up as a card in the thread's chat with the tool and its input, and
the sidebar marks the thread with **?**. You can choose **Allow**, **Always allow**
(that tool, in that thread) or **Deny**, and add a note telling the agent what to do
instead. Your own Claude Code permission rules (`allow` and `deny` in
`~/.claude/settings.json` and project settings) still apply on top of the level. For
example, if you've allowed `Bash`, shell commands won't ask.

### Usage and cost

- **Plan/API mix**: a 0–10 slider per project (⚖ in the status bar). 0 runs
  everything on your Claude plan and 10 runs everything on API credits. It applies
  to every thread and the orchestrator.
- **Plan usage**: the status bar shows how much of your plan's 5-hour window is
  used. Click it to see the 5-hour and weekly limits and when they reset.
- **Models and effort**: the orchestrator uses Haiku for simple work, Sonnet for
  routine coding and Opus for hard problems. It uses medium effort by default and
  high only when needed, and it asks you before using xhigh or max.
- **Timelines**: the orchestrator tells you how long work should take and gives each
  thread task an estimate. The app times the real work and shows the orchestrator how
  its estimates compare by kind of work, so its timelines get more realistic over time.
  Running work shows how long is left; see Threads → Timelines for the history.
- **Self-tuning**: each thread turn records its model, effort, time and cost. The
  orchestrator rates the fit and keeps tuning notes, which you can see under
  Threads → Efficiency and on the 📋 brief page.

## Build from source

Requires Rust (MSVC toolchain) and Windows 10/11.

```powershell
.\install.ps1     # build and install for yourself (Start menu + desktop shortcut)
.\release.ps1     # build dist\Orchestrator-Setup-<version>.exe
```

`orchestrator.exe --serve --port 8000` runs only the local server, for use in a browser.

### Layout

- `src/runner.rs`: runs a turn by driving `claude -p --output-format stream-json`,
  with plan or API auth per turn.
- `src/app.rs`: threads, message queues, the per-workspace orchestrator, and the
  plan/API mix.
- `src/mcp.rs`: the tools each session gets over MCP: task list, questions, media,
  plus thread management, past sessions and efficiency for the orchestrator, and `batch`
  (up to 10 read-only app calls in one round trip).
- `src/claude_projects.rs`: reads Claude Code's saved conversations for `/import`.
- `src/web.rs`: a local server on 127.0.0.1 with a random per-launch token.
- `src/main.rs`: windows, tray icon, single instance.
- `src/setup.rs`, `ui/`: the first-run setup and the interface, compiled into the exe.
- `installer/`: the installer, which embeds the release build.

Settings are stored in `%APPDATA%\Orchestrator`, and threads and transcripts in
`%LOCALAPPDATA%\Orchestrator`.

## Privacy

Orchestrator has no telemetry. Everything stays on your computer except:

- the work itself, which Claude Code sends to Anthropic under your plan or API key;
- if you turn on image generation, each image description, which the Codex CLI sends
  to OpenAI under your ChatGPT plan;
- an update check that asks GitHub for the latest release, and the installer
  download when you choose to update. You can turn the check off in Settings → About.

The local server listens only on 127.0.0.1 and requires a random token that changes
every launch. Your API key is stored in `%APPDATA%\Orchestrator\settings.json`.

## Troubleshooting

- **SmartScreen warning when installing**: the installer isn't code-signed. Choose
  *More info → Run anyway*.
- **The plan shows an API key instead of your subscription**: Claude Code is signed in
  with a Console key. Use Settings → Run setup again → *My Claude plan* → Sign in, and
  choose the account that has your plan.
- **"must include the anthropic-workspace-id header"**: your API key isn't scoped to a
  workspace. Add the workspace ID (from the same organization as the key) in Settings.
- **Your threads are missing after reinstalling**: if you first started Orchestrator
  from inside another app, such as a Claude Code session in the Claude desktop app,
  Windows saved its data to that app's private copy of AppData. Version 0.3.1 and
  later move that data back automatically on startup. To avoid it, start Orchestrator
  from the Start menu.
- **The window disappeared**: it's in the system tray. Click the icon, or launch
  Orchestrator again.
- **A turn was cut off** (closed or crashed): the conversation shows "interrupted".
  Click ↻ continue.

## Notes

- The `$` figures are estimates of what the work would cost at API rates, covering
  both plan and API turns. Only API turns use credits; check your real balance in
  the [Anthropic Console](https://console.anthropic.com).
- Anthropic's terms limit how a subscription login may be used by automated
  tools. This app drives your own Claude Code login on your own machine; check the
  current terms if you run it heavily.
- Orchestrator is an independent project. It isn't made or endorsed by Anthropic.

## License

[MIT](LICENSE) © 2026 Orchestrator contributors
