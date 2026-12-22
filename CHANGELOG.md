# Changelog

## 0.8.7 — 2026-12-21

- **Changed:** Claude Opus 5.6 and Sonnet 5.6 everywhere, replacing 5.5. Saved settings and threads that held a 5.5 choice are moved to 5.6.

## 0.8.6 — 2026-12-15

- Sessions the app starts no longer load your claude.ai connectors (they added ~45k tokens to every session); Settings > Claude Code > Connectors turns them back on, and shared sessions never load them.

## 0.8.5 — 2026-12-12

The Brain now holds your lessons, brief, rules and tuning notes; secrets are scrubbed from more places; and review, doc and drift-check threads cost less.

- **Changed: lessons, the project brief, rules and tuning notes now live in the Brain as notes.** On first start each one is converted, nothing deleted: every lesson line becomes its own unpinned note, and the brief, rules and tuning become pinned notes. Lessons have no cap now: every lesson you can see goes into the prompt in full, pinned ones first. The pinned budget for a workspace Brain goes from 4500 to 6000 tokens. The Brief tab shows the brief, rules and tuning from their notes and shows lessons read-only with "Open in Brain tab"; edit lessons there. The old brief, rules and tuning fields keep a full copy, so 0.8.4 still reads them.
- **Changed: saving a lesson checks for duplicates.** A lesson with the same title updates that note (the old text is archived); one that is a close match to an existing lesson is not saved, and the reply names the note it matched.
- **Changed: what threads see of the Brain.** Worker threads see only the central notes marked `shared`. The Command chat no longer has the project-notes and tuning-notes save tools. Central rules marked `shared` reach every thread in full; once they pass 800 tokens you get one heads-up instead of a cut.
- **Changed: the phone and web API show titles only for notes and lessons.** The notes and lessons routes keep their fields but no longer send brief, rules or lesson text, only a sorted list of titles (lessons about you are not listed).
- **Changed: Claude Code's own memory is off in the app's sessions** unless you turn it on in Settings, answer "keep" on the memory card for that project, or the project has Claude Code memory files and you haven't answered yet. The app doesn't edit Claude Code's own settings.
- **Changed: the uninstall prompt says workspace Brains stay.**
- **Security: one secret list for everything the app shows or writes.** Streamed replies are scrubbed before they reach the window, the web page or a phone, with a short hold so a secret split across two chunks is still caught. Task logs, the Brain log, the config log and the ledger have saved secrets redacted before they are written, and every task and subtask text field is redacted before it is stored.
- **New: smaller, cheaper review, plan-review, drift-check and docs threads.** These read-and-report roles get a short prompt, only the tools they need (approve, message the orchestrator, search/read/write the Brain, plan usage, and `review_verdict` for reviewers), and a Reads / Does / Writes / Check contract. The Claude CLI is also started without slash commands and with only the app's tools, when your CLI version supports those switches. An orchestrator that spawns a review without `role=reviewer` is told it is cheaper.
- **Changed: threads in different worktrees can share one cached prompt.** When your CLI version supports it, the working folder and git status are left out of the system prompt and sent separately.
- **New: review packets.** The orchestrator opens a review with `review_open` (kind, range, hashes and earlier findings go into `.orchestrator/reviews/rv-<n>/CONTEXT.md`), spawns a reviewer on it, and the reviewer ends with `review_verdict`. The app records the verdict itself (PASS, PASS-WITH-NITS or FIX-REQUIRED), closes the packet, writes `verdict.md` and appends one line to the area's `docs/review-log-<area>.md`. Open packets and recent verdicts show in the orchestrator's context. A reviewer gets one verdict; a follow-up is a new packet. Not available in shared workspaces. See [docs/review-packet-protocol.md](docs/review-packet-protocol.md).
- **New: `efficiency_report` splits the orchestrator prompt** into the head and the notes sections, so you can see which part is large.
- **New: builder file-set overlap warning.** Subtask files can list the files a builder will touch (a file, a line range, or a folder; a path with spaces goes in backticks). Spawning a builder whose files overlap another running builder's gives a warning, never a block. A `(read-only)` mark on an entry exempts it.
- **New: builder CHECK line.** A builder starts its report with `CHECK: pass` or `CHECK: fail: <reason>`. The orchestrator gets the result when the builder finishes (a fail says to fix it before spawning a reviewer), and it is written to the task's log.md as the builder's claim.
- **New: pin card for hard-rule lessons.** After your lessons become notes, one card per Brain (central, and each workspace) offers to pin the lessons that say never, always, must, banned, do not or don't (up to 10 per card). Pinned lessons come first in their section. Nothing is pinned until you tick and apply in the window; a declined card doesn't come back.
- **New: lessons heads-up suggests merges.** When the lessons in a prompt pass about 5000 tokens, the heads-up (not a tidy card) lists lessons whose titles look alike. Every lesson stays in the prompt in full; nothing is cut or hidden.
- **New: compress checks, gists and Undo for lesson tidy cards.** A card may archive, merge, tighten or gist lessons. A tighten or merge that drops a sentence with a rule word is refused, and pinned or safety lessons are never gisted or archived. Every check runs again when you apply. A gist (one line, up to 200 characters) shows in the prompt as title + gist + path, only while the note is unchanged; the full text stays in the note and in search. A `gist:` line written into a note is ignored. Applied cards get **Undo** under Done today: originals come back and a merged note moves to the archive, never deleted. The Brain is snapshotted before every apply and undo.
- **New: "Compress lessons" button in the Brain tab** (workspace or central), and on the heads-up card that says your lessons have grown large. It starts one cheap thread (Sonnet) for that Brain, which reads the lessons and proposes one card of archives, merges, tightens and gists, checked as below. The thread can only read and make that one proposal: read-only built-in tools, no MCP servers but the app's, no messages from anyone (window, orchestrator, phone or web), one turn; a usage limit or a restart stops the run (click again) instead of continuing it. Nothing changes until you apply the card. While a run is going the button shows "running" and another click is refused; it is free again when the run ends. Window only: not from the phone, the web API or an agent.
- **New: Claude Code memory card.** In a project that already has Claude Code memory files, a card offers **Import into the Brain** (each file becomes an unpinned note tagged `imported-memory`; an unpinned lesson or earlier import with the same title is updated; a file whose title matches a pinned, brief, rules, tuning or plain note is skipped and listed), **Keep Claude Code memory**, or **Not now** (back next start). Memory files are only listed, never read, until you choose Import.
- **New: Settings → Claude Code → "Let Claude Code keep its own memory".** Off by default; window only.

## 0.8.4 — 2026-12-12

The **Brain**: long-term memory your agents can search and save, as plain Markdown notes you can read and edit too. See [docs/brain.md](docs/brain.md).

- **New: the Brain.** Notes are Markdown files with a title, type (rule, decision, how-to, gotcha, fact, person, glossary), tags and an optional expiry. There is one Brain per workspace (`.orchestrator/brain/`) and one central Brain shared by all workspaces (in the app's data folder). The new **Brain** tab lists the notes, shows each one with its visibility, and lets you pin or unpin notes. A workspace Brain is only created once it has notes.
- **New: agents search, read and save notes.** Every session gets `brain_search`, `brain_read` and `brain_write`. Worker threads read their own workspace Brain plus only the central notes marked `shared`, write only their own workspace Brain, can't pin or set visibility, and can only replace notes they wrote themselves. Orchestrators work on both Brains; the Command chat on the central one. A new worker also gets a short "recall" of up to 5 matching notes appended to its task.
- **New: pinned notes ride in the prompt.** An orchestrator or the Command chat starts with its pinned notes plus a short index. Pinned notes have a budget (4500 tokens for a workspace, 2500 for central); a note that doesn't fit is left out whole, a tidy is queued, and you get one heads-up in Needs you per distinct over-budget state (titles only).
- **Changed: your existing notes, rules and lessons become pinned Brain notes** on first start, nothing deleted. The old save tools still write both the note and the old field, so downgrading is safe. "Lessons about the user" become an orchestrator-only central note that workers never see; dev and business lessons are shared.
- **New: Brain tidy.** About once a week per Brain, and when pinned notes go over budget, the orchestrator (or the Command chat for the central Brain) gets a report of expired, stale, unlinked, broken-link and duplicate notes. It can answer with up to 20 proposed merges, archives, edits, splits or unpins, which show as a card in Needs you with before/after diffs and tick boxes. Nothing changes until you apply, and only from this window, not from an agent, a phone or the web API. What you decline isn't proposed again.
- **New: Git and Obsidian buttons.** "Commit this workspace's Brain to git" in the Brain tab is off by default (the app only changes a `.orchestrator/.gitignore` that has its own content). "Open in Obsidian" opens the Brain folder with an `obsidian://` link, only when you click; if Obsidian isn't installed you get an error and nothing opens.
- **Security: a note an agent writes that looks like a secret is refused, not saved.** Saved vault values, private keys, common API-key, token and password shapes are rejected with an error. The one exception is the move of your old notes and lessons into the Brain: an old note that holds a saved secret is copied with the secret redacted, you get a heads-up in Needs you, and the old text is left as it was. Saved secrets are also redacted wherever note text is shown. Writes can't leave the Brain folders (path tricks and links are refused). Note text is shown only in the window, never over the web API or to other devices. This is tool policy, not a file-system lock: an agent with file tools can still edit the note files directly.
- **Security: a phone can't decide a Brain tidy card.** The phone API refuses to approve or decline one ("decide this on the desktop"); Brain tidy proposals are decided in the PC window only.
- **Changed: the uninstall prompt now mentions Brain notes** among what "also delete" removes (settings, conversations, project notes and Brain notes).

## 0.8.3 — 2026-12-10

Sessions stop paying for their whole conversation again when something changes mid-way, and a batch of scroll and cut-off fixes.

- **Fixed: a resumed session stays on the same account.** A conversation that started on your plan (or your API key) keeps using it when it resumes, instead of switching each turn to meet the plan/API mix; the mix now balances across new sessions. A fallback to the API key sticks for that session; a handoff or reset picks again.
- **Fixed: a resumed session keeps its system prompt.** Changing your notes, settings or project rules no longer rewrites the prompt of a running conversation (also across an app restart); the change reaches it once as a short "[notes updated]", "[settings updated]" or "[rules updated]" message instead.
- **Changed: changing a thread's model starts a new session.** The current model writes a handoff and the next session starts on the new model; until then the thread shows the waiting model. Effort changes still apply in place.
- **Changed: automatic handoff now waits for 150K tokens by default (was 60K).** The allowed range is unchanged.
- **New: agents' thinking notes show in the thread view,** dimmed, so a long turn no longer looks silent.
- **Changed: role instructions.** Reviewers report every finding; builders log to the task's log.md with no line caps; researchers and handoff notes lose their length caps; model names come from one place.
- **Fixed: dialogs, popovers, the command palette, setup, Markdown tables, long paths and the queue box no longer overflow or get cut off.**
- **Fixed: Queue, Needs, the sweep and the Brief keep their scroll place (or reset it when you change view);** the Brief keeps its place after Save.
- **Fixed: the Threads list no longer loses text you are typing when a refresh lands;** Pipelines, documents and the review overlay keep or reset their scroll correctly.

## 0.8.2 — 2026-12-10

- **Fixed: large or oddly shaped images no longer sit stuck off the screen.** Clicking an image in a document, the brief/settings, the image tray, a pipeline preview, a compare view or a contact sheet opens a viewer that fits it to the window: zoom with Ctrl+wheel, pinch, +/− or the toolbar (Fit, 100%), pan by scrolling or dragging, ←/→ through a contact sheet, Esc to close.

## 0.8.1 — 2026-12-07

- Task tools now warn (never block) when a task has no status or a subtask has no goal, tests or steps; a handoff that names missing files gets a warning; subtask files tell the builder to stop and name a missing input.
- **New: image generation on your ChatGPT or Google plan (off by default).** `generate_image` makes a PNG through the Codex CLI signed in with ChatGPT (the plan's Codex limits, never API money: API keys are stripped and an API-key sign-in is refused) or, if you pick it, the Antigravity CLI (`agy`, signed in with Google) in an image-only mode: AI credits are always off (the plan's quota only), shell, file, URL and MCP actions are denied, and the route runs only after a self-check on your installed agy shows those limits hold (checked again when agy changes). One image at a time, a daily limit (20 by default), saved under the workspace's `.orchestrator/images/`. Pick the route with the `image_gen` setting (`off` | `chatgpt` | `google`); the `image_gen_any_provider` setting (off by default) lets an agent choose the other provider per call. Turned on in Settings, **Image generation**. Window-only: never over the API token, from a phone or by an agent's setting request. See [docs/image-generation.md](docs/image-generation.md).
- **Security: your API key and local server key move to the vault.** They used to be saved in plain text in settings.json; on first start the app moves them into its encrypted vault and wipes them from settings.json and its backups. If you run an older version after this update, it won't see the keys: enter them again there. Damaged settings copies (`settings.corrupt-*.json`) kept from an earlier crash recovery may still hold an old key; you can delete them.
- **New: per-model context window for local turns.** Set under Settings → Local; local-model turns use the window you set for that model.
- **Fixed: the 0.8.0 notes listed two things by mistake.** Image generation (no `generate_image` tool, no `image_gen` setting, no Settings section) and the move of your keys to the vault were not in 0.8.0; both first ship in 0.8.1.

## 0.8.0 — 2026-12-05

- **New: image generation on your ChatGPT plan (off by default).** (listed by mistake: it first ships in 0.8.1) Agents get a `generate_image` tool that makes a PNG through the Codex CLI signed in with ChatGPT, so it uses the plan's Codex limits, never API money (API keys are stripped and an API-key sign-in is refused). One image at a time, a daily limit (20 by default), saved under the workspace's `.orchestrator/images/`. Turned on in Settings, **Image generation**: a switch, the daily limit, whether the Codex CLI is found and today's count. Only from the app's window: never over the API token, from a phone or by an agent's setting request. See [docs/image-generation.md](docs/image-generation.md).
- **New: pipelines on your phone.** Paired phones can see pipeline boards and approve, redo or pick stages that wait for you; check stages and stage gates stay in this window. If Phone decisions was already on before 0.8.0, press "Include pipeline stages" in its settings (or use All permissions) to cover pipeline stages. Redo from the phone also needs chat. A decision from a phone shows "from <phone name>" on its cell.
- **Fixed: Settings keeps your place.** Changing a setting no longer jumps the page back to the top or drops the focus from the control you were using. Text you had typed but not saved is not carried over when the page redraws.
- **Security: your API key and local server key move to the vault.** (listed by mistake: it first ships in 0.8.1) They used to be saved in plain text in settings.json; on first start the app moves them into its encrypted vault and wipes them from settings.json and its backups. If you run an older version after this update, it won't see the keys: enter them again there. Damaged settings copies (`settings.corrupt-*.json`) kept from an earlier crash recovery may still hold an old key; you can delete them.

## 0.7.9 — 2026-12-05

Pipelines can now check their own work, watch an output folder, open folders, export a report and start from templates. **Heads-up:** `check` stages are now strict, so some existing stages may wait on you.

- **Changed: `check` stages now mean it.** A stage with `gate: "check"` passes only when its agent reports `check.result` exactly `pass`; `fail`, `warn` or no check at all now waits for you (override it in one click, ask for a redo, or set the stage to `auto` in its gate settings). Existing pipelines whose agents never wrote `pass` will show those stages as waiting on you.
- **New: check evidence and Override.** A waiting check shows the evidence the agent gave, and you can Override it from the board in one click. A problem with the evidence is shown on the cell.
- **New: output-folder watch.** A stage can watch its output folder; new files are picked up as outputs without the agent reporting each one.
- **New: open folder.** Each stage cell has a button that opens its output folder.
- **New: report export.** Export a report for one item: each stage's status, check result, work time and your decision (approved, redo or picked). It is saved inside the workspace only.
- **New: starter templates.** Start a new pipeline from a ready-made template.
- **New: pipelines in the digest.** The phone digest adds one line: how many reviews wait on you, how many stages you approved since the last digest, and how many are stalled.
- **New: role chip opens its thread.** Click a role in the cast view to jump to the thread that works it.
- **New: handoff trail.** Each item shows a trail of each stage's status changes and your decisions on it.
- **Security: `/api/open` now refuses UNC paths and names containing `, ; % ! &`.**

## 0.7.8 — 2026-12-05

Content pipelines get a batch review screen, redo chips, a compare view, board filters, stalled-stage heads-ups, archiving and a contact sheet.

- **New: Review all.** A "Review all (n)" button opens a full-window review of every stage waiting on you. Keys: `A` approve, `R` redo, `←`/`→` move, `1`–`9` pick an option, `Esc` close. Approve and pick stay off until you have seen every output of that stage. Window-only, same checks as approving from the board.
- **New: redo chips.** Quick reasons you can tap when you send a stage back for redo, instead of typing the note each time.
- **New: compare with the previous take.** When you redo a stage, the app keeps its earlier image and text outputs, and you can view the new take next to the old one.
- **New: board filters and search.** Filter by title or id, status, stage, role, or "waiting on me". Your filter stays put while the board refreshes. Searching also finds archived items.
- **New: bottleneck strip and cover thumbnails.** Each stage shows how many items are working and how many wait on you, with its usual work time. The stage with the most waiting on you is marked. Items show a small thumbnail: the item's `cover` file if the pipeline file names one, otherwise its first image.
- **New: stalled-stage heads-up.** If a stage has been working for more than three times its usual time, a heads-up appears in Needs you and the cell shows "stalled". It needs a few past runs to know the usual time, and sends no alert of its own: like any Needs-you entry, a paired phone sees it.
- **New: archive finished items.** Archive or unarchive finished items from the board, or archive all finished at once; archived items are hidden ("n archived · show"). Window-only. An archived item that is no longer finished comes back on the board.
- **New: contact sheet.** A stage with four or more images gets a "Contact sheet" grid of thumbnails; click one for a full-size view with `←`/`→`/`Esc`. Display only: no approving from the sheet.
- **Nothing to turn on:** all of this appears on pipeline boards that already exist.

## 0.7.7 — 2026-12-04

Content pipelines get approval settings, A/B/C picks, progress and time estimates, a timeline card and a cast view.

- **New: approval setting per stage.** Each stage on the pipeline board has its own approval menu. Your choice beats what the pipeline file asks for. Setting a stage to skip your review (automatic, or an agent check instead of you) is only allowed from the window, and "automatic" asks you to confirm first. Window-only.
- **New: A/B/C picks.** When an agent offers several options for a stage, you choose one from the board instead of pressing Approve. Window-only. If a stage with options was already approved, that approval is voided once and you pick again.
- **New: progress bar and ETA.** Each item shows how far along it is and an estimated time left, learned from how long your past stages took. It says "no history yet" until there is enough data, and leaves out the time you spend reviewing.
- **New: item timeline card.** Click an item's name to see each stage in order: status, agent, times, outputs, check result and your decision.
- **New: cast view.** A strip above the board shows which thread works each role and what it's doing now. Only threads in the same workspace are shown.
- **New: `pipeline_review` notification event.** One combined notice when items wait for your review (for example "3 items in shorts wait for your review"). If you picked specific notification events, you turn this one on yourself.
- **New:** each release publishes `orchestrator.exe.sha256`, the SHA-256 of the installed `orchestrator.exe`, so apps that pin the Orchestrator binary can verify an update.

## 0.7.6 — 2026-12-03

Change what a paired phone may do without pairing it again, and clearer phone error messages.

- **New: Edit access.** Settings → Clients has an **Edit access** button for each paired client. Change what it may do per workspace without pairing again. Taking a permission away works at once. Adding decide, settings or spend asks for your phone's fingerprint in the same separate Allow window as pairing.
- **New: All permissions.** One button on the pairing and Edit access screens ticks everything the client can have. For a phone, one confirm on the page can also turn on the phone switches that are still off: Phone decisions, settings and spending, in each workspace and app-wide.
- **What All permissions leaves out:** chat is never granted on "All workspaces", so it is ticked per workspace, and a workspace you add later needs a tick in Edit access. A device paired without that Allow window (for example paired before 0.7.2) has to be paired again by QR before it can get decide, settings or spend.
- **Clearer:** the tick grid says that chat is ticked per workspace and that workspaces you add later need a tick. When a phone can't chat in a workspace, its error names the workspace and both fixes: the Phone decisions switch and Edit access.

## 0.7.5

A Device preview panel: see your app on a phone, from your own browser build, a cloud account, a simulator build or your own Mac.

- **New: Device preview panel.** A new tab shows your app in a phone frame. Pick a source: **built-in phone frame** (web, Expo web or Flutter web apps, no account needed), **your own Appetize account**, an **iOS simulator build on GitHub Actions** (from a workflow template, no Mac needed), or **your own Mac over SSH** (window-only in this version). Setup and limits are in [docs/device-preview.md](docs/device-preview.md).
- **New: agents can use it.** `preview_open` shows a page in the panel (your own workspace only) and `preview_screenshot` takes a screenshot of a web preview with headless Edge or Chrome. A new preview never steals focus; the tab just gets a badge.
- **Needs your approval:** an agent starting a simulator build on GitHub Actions waits for you in Needs you (unless you turn on "Agents may start preview builds"). An agent can switch the panel to the cloud view, but a cloud session (which uses your Appetize minutes) only starts on its own if you turn on "Agents may start cloud sessions". Both are off by default.
- **Safer by default:** the panel only loads URLs that pass the URL rules, runs in a sandboxed frame, and only checked files are unpacked from build results. Cloud tokens are kept in the secrets vault, set and cleared only from the app window, and never shown to agents. The Mac source only talks to hosts and users you allow.
- **Honest limits:** the cloud and Mac paths were tested with fakes only, not against real Appetize, GitHub or Mac accounts. The Appetize SDK did not work out, so the cloud source uses a plain embedded page. Please report anything that behaves differently with a real account.

## 0.7.4

Sessions can see plan usage, and reply to the Command chat.

- **New: `plan_usage` tool and a usage line in context.** Sessions can check how much of the 5-hour and weekly plan limits are used and when they reset, and the context a session sees includes a short usage line that updates when usage moves by a point.
- **New: `message_command`.** Threads and orchestrators can reply to the Command chat. Messages are marked as coming from that session, each session can send 6 per 10 minutes, and no approval is needed.

## 0.7.3

Settings and spending from your phone, pairing by QR code, an "allow all messages" switch, and state files that survive a crash.

- **New: change settings and spending from a paired phone.** A paired phone or companion app can change the settings that are safe to change remotely (such as notifications, digests and schedules) and spending limits (budgets, capacity, mixes), if you gave it that permission when you paired it. It can also approve or decline an agent's request to change a setting. Everything else still needs the app window.
- **New: pair by QR code.** The window shows a QR code (or a short text code) to scan. It's hidden from screenshots and screen sharing, and it goes blank when the screen is locked or the window is minimised.
- **New: Replace a paired phone.** A new pairing can take the place of an existing phone. The old phone keeps working until the new one's first request gets through, and then it's removed in the same step.
- **Changed:** the Allow window now lists exactly which powers you're granting, for each workspace.
- **New: let every session message any other without asking.** A Settings switch (off by default, and only in the app window) lets sessions message each other without a prompt each time. A loop guard stops two sessions that keep replying to each other, and tells you once.
- **Faster:** the orchestrator can do several app reads in one batch call instead of one at a time. The timing report now shows how long each turn takes to start and to show its first output.
- **Fixed: a crash or power cut could wipe all your workspaces.** The app's state, settings and secrets vault are now written so a crash leaves the old file or the new one, never an empty one. The app keeps two backups of each. If a file is damaged at startup, it's set aside (not deleted), the newest good backup is loaded, and Needs you tells you what happened, instead of starting blank without a word. Task files and the queue are also written safely now.
- **Changed:** removing or replacing a secret also removes its old value from the vault's backups.

## 0.7.2-7

Content pipelines (first wave), a crash fix, a thread-status fix, and a clearer README.

- **New: content pipelines.** A pipeline manifest describes items moving through stages (script, voice, edit and so on). Agents report progress with the `pipeline_update` tool.
- **New:** a pipeline board shows every item and stage, with previews of each stage's output (images, video, audio, text). Previews only open checked files inside the workspace.
- **New:** approve or redo a stage on the board. Stages waiting for you also show up in Needs you. Approval is tied to the exact output you saw, so if the files change, the approval no longer counts. Decisions only come from the app window, never from an agent or over the network (phone approval comes later).
- **Fixed:** a thread that had finished replying but still had a command running in the background showed as "running" with no end in sight. It now shows "waiting". Turns you stop now keep their turn count and cost, and the owning orchestrator is told when Command or another workspace messages one of its threads.
- **Changed:** the README is rewritten and checked against the code.
- **Fixed:** the app crashed when you clicked "Set up for me" for local AI. A failing window action or pop-out now shows a message instead of closing the app.
- **Changed:** agent processes now end when the app quits or updates (or crashes), including anything an agent left running on purpose (dev servers, test instances). A program that explicitly asks to run on its own is still allowed to.
- **Changed:** the first turn after the app launches, or after Claude Code is updated, should start sooner. The checks that the installed Claude Code supports the flags the app uses now run once when the app starts (and again when the CLI file changes), instead of on that first turn. Later turns are unchanged. The app also records how long each turn takes to start, which will let us measure the gain; we haven't measured it yet.

## 0.7.2-6

Optional local AI on your own GPU (off by default), thread roles, and flaky test fixes.

- **New: Local AI (off by default).** Run some thread turns on a local model on your own GPU. Turn it on in Settings. "Set up for me" detects your hardware and asks before every download and every GPU run; nothing is downloaded or run without your OK in the app window.
- **New:** the local-AI setup thread is kept narrow: only it can ask for setup actions, it can only use read-only, web and the app's own tools, and its "Always allow" choices are ignored.
- **New:** local turns get capped safety levels, so a local model can't be given more freedom than you allow. A plan-execution loop checks results itself and hands a task to a Claude thread after repeated local failures.
- **New:** a GPU lock that other GPU apps can share, using a documented file protocol (with test vectors). Gaming mode releases the GPU while you play.
- **New:** local turns use app-owned settings, so project or user settings files can't add commands to them. Config files a local turn changes are put back afterwards, and the turn fails if one can't be.
- **New:** Settings shows a local-AI status meter and badges on threads that run locally. Local usage is counted separately and costs nothing.
- **New:** thread roles (builder, reviewer, plan-reviewer, researcher, drift-check, docs), and `task_split` can write per-subtask files and warns when two builders would edit the same files.
- **Fixed:** several flaky tests.

## 0.7.2-5

Command chat, "needs you" events for every workspace, and a flaky test fix.

- **Added:** a pinned ⌘ Command chat: a top-level orchestrator that messages other sessions without approval. Drafts are sent only from the app window.
- **Added:** the Command chat can create workspaces, and shows a draft brief card you can edit before it is sent.
- **Added:** `needs_you` events carry a `priority` field (`urgent`, `today`, `week`, `whenever`).
- **Changed:** the business phone feed now ends its stream when the workspace leaves business mode or the feed is turned off.
- **Changed:** "needs you" events (`needs_you`, `needs_you_changed`) now fire for every workspace kind on the v1 stream, with a `level_hint`.
- **Fixed:** the flaky rate-limit test.

## 0.7.2-4

Cheaper orchestrator turns, and less repeated text in chat.

- **New:** the orchestrator keeps a small task list in a hidden `.orchestrator/` folder in your project (open tasks show up in its context). Only the orchestrator can add or update tasks, and files over the size limit, or links, are refused.
- **Changed:** the orchestrator's handoff prompt is shorter. Worker threads still get the full one.
- **Fixed:** the orchestrator's final reply is hidden when it only repeats a message it just sent you in the same turn. Anything with new words, a "not", or different numbers is always shown.

## 0.7.2-3

Fewer prompt-cache misses on orchestrator turns.

- **Fixed:** a handoff turn, or saving lessons or project notes, no longer changes the orchestrator's prompt, so the cache is reused. Note changes reach the running conversation once, in the next message.
- **Changed:** dollar figures in the `[context]` block are rounded, so small cost changes don't invalidate the cache.
- **Fixed:** per-session cache bookkeeping is cleared on handoff, reset, and when a turn returns a new session id, so it no longer grows or goes stale.

## 0.7.2-2

Faster, cheaper orchestrator turns, and an automatic fresh start when a conversation gets long.

- **Changed:** the orchestrator's standing instructions are now identical on every turn, so the model's prompt cache is reused instead of rebuilt. The live numbers (workspaces, threads, usage) move into a short per-turn `[context]` block that is only resent when it changes.
- **Added:** auto-handoff for orchestrators. When an orchestrator's conversation passes `auto_handoff_at` (default 60000; 0 turns it off), it writes a handoff and starts a fresh session on its own. A handoff cut off by a usage limit, a paused workspace, or another turn running first clears the pending state instead of getting stuck.

## 0.7.2-1 (API 0.7.2b)

Phone API 0.7.2b (docs/api-design.md): media and limits for the phone client.

- **Added:** media is served by id and fetched in checked byte ranges; uploads are attached by id. No v1 reply carries a filesystem path any more.
- **Added:** a limits table (sizes and counts) that a test checks against the code. An oversized queue item is refused with `too_large` and every intent on it fails.
- **Changed:** every server-sent event is size-bounded; an oversized one becomes a resync. Events imported from elsewhere are always marked as from an agent. Thread-create replies no longer include paths.
- **Fixed:** a file that shrinks after it was opened gives a 416 or a short range, not garbage.
- **Fixed:** a QR-pairing resend by an already enrolled phone returns its client id.

- **Fixed:** the window's live feed (the shared-token websocket, which agents can also
  read) redacted each streamed chunk alone, so a vault secret split across chunks went out
  in clear. It now holds back the end of the streamed text until the rest arrives or the
  turn ends. If the feed falls behind and loses chunks, that turn stops streaming; its
  saved reply still shows, redacted.
- **Fixed:** long text is cut short in many places (tool output and input, permission
  prompts, a thread's messages and final report to the orchestrator, error output, past
  sessions). The cut came before redaction, so a secret straddling it was saved and shown
  with part of it in clear. Secrets are now redacted before every cut.
- **Fixed:** the same flaw in more places: the reminders the orchestrator gets when it
  hasn't passed on a thread's news or your message (and the notice when it ignores them),
  Needs-you titles (which also go to your phone push), the other-workspaces list, task
  labels and notes, search snippets and file names made from text. All cuts now go
  through one redact-then-cut step, and a test fails if new code cuts text any other way.

## 0.7.2 (2026-11-29)

Phone-signed decisions on the public API (docs/api-design.md §8 0.7.2). The companion app routes
still work unchanged.
- **Decide from a paired phone:** approve or reject (one or a batch), revise then approve,
  finish a manual task, drop a file in the inbox, act on alert Needs you entries and answer
  them, resolve a thread, resume a workspace or its outbound, and send messages as you.
  Each is signed on the phone (`Orch-Intent`) over values the phone showed you, used once,
  within 120 s. A change since you looked answers `stale_view` and nothing happens.
- **The `decide` permission** needs a phone paired as a companion-app phone, the workspace's phone
  decisions switch, and a separate native Allow window where you type the fingerprint your
  phone shows with your own keyboard, then click Allow with your mouse or touchpad. Only
  real key presses type there and only a real click presses Allow (programs and ordinary
  injected input can't do either); it ignores keys for its first second, and Enter doesn't
  submit. If another program's window covers it, what you typed is cleared and it says so;
  close that window, wait a second and type again. Phones paired with 0.7.1 must pair
  again to sign anything.
- A signed resume while the kill switch is on for every workspace resumes only that one.
  There's no kill switch off over the API.
- **Fixed:** live events for a workspace's orchestrator chat now say which workspace they're
  from, and a secret split across two streamed chunks is now redacted. A stream that
  misses part of a reply (it joined mid-reply, fell behind, or has over 64 replies open)
  stops streaming that reply rather than risk a leak. The whole reply still arrives as
  `message_created`.

## 0.7.1 (2026-11-29)

The public API's first routes (docs/api-design.md §8 0.7.1). The companion app routes are unchanged.
- **Clients:** pair a program in Settings → API clients. The window shows a challenge, the
  program pastes a bundle, you compare the fingerprint, tick scopes per workspace and press
  Allow. Every new pairing is announced on every channel. Revoke in the window, or a client
  can revoke itself.
- **Request auth:** every `/api/v1` request is signed (`Authorization: Orch-Sig …`) with the
  client's own key. The shared token, `?t=`, an agent's session secret and any browser
  Origin are refused.
- **Read routes:** workspaces, status, snapshot (the companion app feed body, with ETag and 304),
  whole-workspace state, search (only granted workspaces), threads, messages by id with
  `thread_epoch`, Needs you, the queue and attachments, pauses, and the read-only views.
- **Stop:** stop a turn, pause a workspace or its outbound, the kill switch (only the
  client's granted business workspaces; every workspace needs a `"*"` grant), and the phone
  feed or phone decisions off. Recorded `by: "client", via: "client:<fp>"`, never as you.
  Resuming and turning anything on stay in the window.
- **Tidy-up:** Needs you pin, step, stuck, snooze, done and dismiss on ordinary entries
  (alerts answer `intent_required`, decisions and manual tasks `use_queue_route`), a file
  for a manual task, digest now, a test notification with fixed text, refresh usage (needs
  `act` for every workspace) and show the window.
- **Chat:** send, edit your client's own messages, a new thread with the default model,
  queued messages (the client's own only) and answers to an agent's questions. A client's
  message is shown "via <name>" in the window and to the agent, never gets your
  privileges, and waits while a business workspace is paused (`now` answers
  `workspace_paused` and it stays held). A repeated `turn_id` starts nothing (`dup: true`).
- **Live events:** `GET /api/v1/events` (SSE), filtered by grant: status-only clients get
  the counters without text, app-wide events need a `"*"` read grant, and text is redacted
  when it's sent. New: `message_created`, `turn_delta` (with `turn_id` and `n`) and
  `turn_ended`. A revoked client's stream gets `client_revoked` and closes.
- **Hardening (review):** enrolment records are matched by their structure and bind the
  grants, and a revoke survives an edited state.json; a request's header, client and time
  are checked before its body is read, and bodies are capped per route; the queue item
  ETag covers the whole item; the window's channel only takes the app's own page; the
  shared token and agents' session secrets are redacted in v1 replies.
- **Review 071b fixes:** a client can't answer or dismiss tool-permission and effort prompts
  (Allow, Always allow: `403 window_only`), and they're left out of its question list. A
  client's Needs you action is closed `by: "client"` and the agent is told "a paired API
  client (<name>)" did it, with any note labelled "(via <name>)", never as your words. An
  edit is refused (`409 not_latest`) once anyone else wrote after the message, and stops
  only the client's own running turn. Digest now sends the route's workspace's digest.
  Digest now, the test notification and show the window run at most once a minute. Event
  streams recheck the client on every event (and every 15 s), close on revoke, are capped
  at 4 per client and 32 in all and last at most 24 h, and drop events of an unknown
  thread. Attachments must be media saved in that workspace. A new thread's name clash is a
  plain `409 conflict` that doesn't say where the name is taken. `/settings` and `/usage`
  usage is app-wide. Events name an orchestrator `orchestrator`.
- **Re-review fixes:** a client's live answer reaches the agent as `A (via <name>, not the
  user): …`. A client's edit that waited in the queue (for example while the workspace was
  paused) is dropped, with a notice in the chat, if someone else wrote after the edited
  message. A message takes at most 10 attachments, and only files the app recorded for that
  workspace (media an agent sent there, files attached to a message there).

## 0.7.0 (2026-11-29)

The groundwork for the public API (docs/api-design.md §8). No new routes; the companion app routes
keep their documented bodies and answers, with the additions below.
- **Security:** the actions that approve, pause, resume or switch the phone on now need a
  proof of who's acting. The window's proof can only be made by the window's own entry
  points (the compiler enforces it). Resuming, turning the phone feed or decisions on and
  approving despite a failed capacity check stay window-only (a signed phone may still
  resume). Constant-time compares for the token, session secrets and fingerprints.
- **Phone routes (the companion app):**
  - unknown fields are refused with 400 (pause excepted: it never refuses a valid target);
  - a full nonce cache answers 429 `nonce_cache_full` with `Retry-After`, and nothing is
    evicted (a signed pause still pauses);
  - a signature from before Orchestrator started is `stale_ts` when no saved nonces were
    loaded.

  orchestrator-api.md has the new rows and the check order.
- **Tests:** agent credentials (the token, a session secret, an HMAC under either) never
  count as a phone signature; every window op is classified for the coming API; the agent
  tool list is an exact allowlist; tests and test instances never send a real notification
  (they log to notifications-fake.log).
- **Docs:** docs/api-vectors.json, the test vectors shared with the companion app.

## 0.6.8 (2026-11-29)

- **Settings requests:** agents can ask to change app settings with `request_setting_change`,
  and you approve each one (no always-allow). Covers usage gates, budgets, digests, busy
  mode, notifications, models, effort and the like. Risky changes are marked careful, and
  the sweep's Enter never approves one. Optional "switch back after N", with a Cancel button
  in Settings. Fails closed: full access, secrets, phone pairing, message rules and the CLI
  path can't be requested.
- **The companion app:** `payment` event and a capped `report_payment` tool. `pause_changed` gains
  by/via/scope; new `kill_switch` event and a signed phone pause; events fire only on a real
  change. `deadline_risk` gains stage, paid and paid_verified (only an accept_order you
  approved and that hasn't changed since). `level_hint`. payload_hash test vectors. Atomic
  instance.json write with retry. Snapshot rev and ETag (304). order_id validation.
- **Fixes:** deadlock in message_session cleanup; the app-wide audit is now hash-chained.
- **Docs:** docs/api-design.md, the plan for the upcoming public API.
- **Agents:** queue_item unchanged; new tools are `request_setting_change` and `report_payment`.

## 0.6.7 (2026-11-28)

- **Focus sweep:** "▶ Start a 10-min sweep" shows one card at a time. Enter does the
  recommended action, but never on careful items (high risk, spending, commands, secrets,
  money kinds), and it ignores key repeat.
- **Digests:** non-urgent notifications are held for up to 3 summaries a day (09:00 / 13:00 /
  19:00, set per workspace in Settings).
- **Busy mode** (status bar): holds everything except deadline risk, then sends one summary of
  what was held. The companion app sees `busy`, `held`, `busy_changed` and `digest`.
- **Quieter chat:** thread reports collapse to one line; filter All / Needs you / Messages to
  me; search across a workspace's chat. Plain words in the UI.
- **Messages between workspaces:** `list_sessions` and `message_session`. Every message needs
  your OK (Allow once / Always allow / Deny) unless you set a standing one-direction rule in
  Settings. Agents can't create rules. Fails closed, fully audited.
- **Security:** user actions, spending and destructive actions moved from HTTP to window-only
  IPC (send, edit, answer, new thread, permission, backend/mix/effort cap/API key, per-thread
  model/effort/backend, update install, orchestrator reset, thread delete, queue
  remove/clear/run-now, resolve, lessons, notes, import, workspace close). Per-turn MCP
  secret per session, config file deleted on first connect. Thread tools limited to the
  caller's workspace. `--serve` browser mode can no longer send or answer. Still open over
  HTTP: inbox, handoff, switch workspace, stop.

## 0.6.6 (2026-11-28)

- **New "📌 Needs you (N)" tab and sidebar badges.** Everything waiting on you (questions,
  decisions, manual tasks, step-by-step action requests, heads-ups) in one list: Today (top 3),
  Later, Snoozed and Done today. Snooze, pin, dismiss and answer inline. A step-by-step player
  has I'm stuck and Stop here. There is an all-workspaces view and a top-3 strip in the
  orchestrator chat.
- **`ask_user` questions that time out stay open** with their default answer, and a late answer
  still reaches the agent.
- **Pop-out windows** for the Queue and Needs you (⧉ Pop out). They remember size and position;
  approvals go through the same safe window path.
- **For agents (breaking):** `queue_item` now requires `tldr`, `recommend` and `why`, and
  `who_executes: user` needs a step plan. New items use `hash_v` 3 (phone recipe updated in
  `orchestrator-api.md`); old items keep their version. New tools: `request_user_action`,
  `list_needs_you`, `dismiss_need`; `tell_user` takes `important: true`.
- `TODO-FOR-YOU.md` mirror for business workspaces; feed `needs_you` plus `needs_you_changed` /
  `needs_you` / `needs_you_daily` events; a 09:00 daily summary.

## 0.6.5 (2026-11-28)

- **The Queue page no longer jumps back to the top while you scroll.** When a new item
  arrives or something changes, the page still refreshes, but it keeps the card you were
  reading in the same place, even when cards are added above it or thumbnails finish
  loading. Your own scrolling always wins.
- The Queue page now also refreshes when outbound or the workspace is paused or resumed.

## 0.6.4 (2026-11-28)

- **Shared lessons are scoped by workspace type.** There are now three shared lists, plus each
  project's own:
  - **lessons about you**, for every workspace;
  - **development lessons** (models and reviews, testing, QA, deploys, git), for development
    workspaces only;
  - **business lessons**, for business workspaces only.

  Each orchestrator sees only the lists for its workspace type, and `save_lessons` refuses the
  other type's list.
- **Order of precedence.** The orchestrator's instructions now say which guidance wins: your
  newer words, then project rules, then project lessons, then lessons for this workspace type,
  then lessons about you, then its defaults.
- **A one-time sort, done for you.** On the next message in a development workspace, the
  orchestrator sorts the old shared lessons:
  - Lessons about you stay where they are.
  - Lessons about development work move to the development lessons.
  - Lessons about one project move to that project's lessons.

  A backup is saved first (`notes-backup-before-lesson-sort.json`). The app refuses the save if
  any line is dropped or reworded. The chat shows the before and after counts, with every moved
  lesson in a collapsible list. Business workspaces never run the sort. Until it has run, they
  see the old list marked as unsorted.
- **Settings → Workspace → Shared lessons:** by workspace type (the default), only lessons
  about you, or none. Project lessons always apply.
- **📋 brief page.** It shows which lists reach this workspace, and every list can be edited
  there, so you can move a lesson by hand.

## 0.6.3 (2026-11-28)

- **Edit, then approve, from a paired phone.** The phone can draft a revised payload for a
  pending item. The draft changes nothing until the phone signs it, and the approval then
  applies exactly the signed revision. The audit log names the revision.
- **Pause and resume from the phone.** Pausing outbound (the kill switch) or the whole
  workspace needs only the app's token, because stopping is always safe. Resuming needs a
  signature from a paired phone.
- **Manual tasks from the phone.** The phone can add images or PDFs (up to 25 MB) to a manual
  task, then mark it done with a signature over the exact list of files. If a file is added or
  removed after signing, the Done is refused.
- **Feed.** Items now carry what a phone needs to recompute their hash (attachment paths,
  hash version, secret names), plus drafts and dropped files. New `pause_changed` and
  `manual_file` events.

## 0.6.2 (2026-11-28)

- **Business lines are data (business workspaces).** Each line, or venture, has an id, a
  status (testing, active, paused or killed), a playbook, a weekly budget, kill criteria,
  and start and end dates.
  - You add and change lines in the new **$ Money** tab.
  - The orchestrator proposes new ventures with `propose_line`, and asks to pause, kill or
    revive one with `update_line_status`. Both become queue items, applied exactly as
    approved.
  - `list_lines` gives the orchestrator every line with its numbers.
- **Per-line caps.** `spawn_thread` takes a `tag` naming a line. A tagged thread's usage counts
  against that line's weekly budget. A line over its budget is paused automatically, you and
  the orchestrator are told, and only paid-order threads start for it. Threads for paused or
  killed lines are refused too.
- **Ledger booking.** When a tagged thread is resolved, its agent usage is written to
  `ledger/ledger.csv` as a `tokens` row, if that file exists.
- **Money tab.** It shows revenue, fees, costs, agent usage and net for this week, last week
  and all time. Per line, it adds profit per hour of your time (from `hours` rows in the
  ledger) and per dollar of agent usage, an 8-week chart of weekly net, the week's usage
  against the budget, and days left against the kill criteria for lines in testing.
- **Phone feed.** The phone's snapshot now includes the lines and the new ledger fields.

## 0.6.1 (2026-11-28)

- **Approve and reject from your phone, signed with Face ID (business workspaces).** This is
  phase 2 of the companion app Business tab, and it's off by default.
  - **Pairing.** Pair a phone in **Settings → Phone → Paired phones**: paste the bundle it
    shows, check that the fingerprint matches the one on the phone, and confirm. You can
    revoke a phone at any time.
  - **Turning it on.** Then tick "Allow approve / reject from paired phones" for the workspace.
- **Orchestrator checks every phone decision itself.** A decision counts only with a
  signature from a phone you paired, over that exact item's **current** content, made in
  the last 2 minutes, and with a one-time nonce. The local API token alone can never decide
  anything, because agents have it.
- A phone decision then goes through exactly the same path as a click in the window, and
  the audit log records which phone made it. Offers that failed the capacity check still
  need your second click on the PC.
- **Item hashes cover more.** An item's hash now also covers its type, summary, risk and
  urgency, so what you're shown is what you approve. Items you'd already approved keep
  their approval.
- **Approvals record what you saw.** An approval, from the window or a phone, now records
  the hash of what you saw. Content swapped in afterwards (an attachment file, say) makes
  the item void instead of approved. "Approve all low-risk" approves only the cards you
  were shown.

## 0.6.0 (2026-11-28)

- **Read-only business feed for your phone (business workspaces).** This is the first step
  of the companion iPhone app's Business tab. It's off by default; turn it on per workspace in
  **Settings → Phone access**. A companion on this PC (the companion app relay) can then read, over
  the local API, everything the tab shows:
  - pending items with their exact payloads, hashes and attachment details;
  - today's reservations, deadlines, waiting items and plan usage;
  - budget and ledger totals (this week, last week, all time, per line);
  - schedules with their next run.
- **Live events.** A stream of changes: items created, decided or completed, pauses, usage
  gates, budget alerts, and orders at risk. Push hints mark the events worth a
  notification: a buyer waiting over 4 hours, an order at 50% or 75% of its time, usage
  gates and budget.
- **Thumbnails.** Attachments are available as 512 px JPEG thumbnails, or in full on request.
- The feed can't approve or change anything. Decisions from the phone will need a Face ID
  signature that Orchestrator checks itself (0.6.1). The API is documented for the companion app
  side in the business workspace's `integrations/orchestrator-api.md`.

## 0.5.10 (2026-11-28)

- **Manual tasks with a file drop (business workspaces).** This is for queue items you do by
  hand in another app (`manual_image`, or anything with `who_executes: user`), for example
  generating images in ChatGPT.
- Their card shows each prompt (each code block, or each paragraph) with a **Copy** button.
- A drop zone on the card saves the files you drag in to `inbox/images/<item-id>/`, and
  shows image previews.
- **Done** marks the item done and tells the orchestrator which files are in, so it can pick
  them up. Manual tasks are left out of "Approve all low-risk".

## 0.5.9 (2026-11-28)

- **Notifications (business workspaces).** Windows notifications for urgent queue items,
  finished scheduled runs (including standing threads), budget alerts, orders at risk of
  missing their deadline, and usage gates.
- Choose which events notify you in **Settings → Notifications**, and use **Send a test** to
  check it works.
- **Phone push (optional).** Get the same notifications on your phone through ntfy.sh or your
  own Telegram bot. Add `NTFY_TOPIC`, or `TELEGRAM_BOT_TOKEN` and `TELEGRAM_CHAT_ID`, under
  Secrets.
- Only a one-line summary is sent, with secrets redacted, never an item's payload.

## 0.5.8 (2026-11-28)

- **Inbox capture (business workspaces).** Paste text or drop files into the new Inbox box
  at the top of the Queue tab, or click **📋 From clipboard**.
- **Ctrl+Alt+I** works anywhere, even with the window in the tray. It saves what's on the
  clipboard, text or an image, to the business workspace you're looking at, or else to the
  first open one.
- Each capture is saved as `<workspace>/inbox/YYYYMMDD-HHMM-<slug>.md`, with images and
  files saved next to it, and the orchestrator is told so it can triage it.
- The clipboard is only read when you press the hotkey or click the button, never through
  the app's local API.

## 0.5.7 (2026-11-28)

- **Business mode for the orchestrator's instructions.** In a business workspace, the
  development-specific parts of its built-in instructions are swapped for business ones.
  - It picks a mode per task as the workspace's `pipelines/models.md` describes: a script,
    Haiku, Sonnet (the default), Opus planning with Sonnet building, Opus alone, or Fable only
    to rescue a paid order.
  - It uses business kinds of work and examples.
  - A new "Running the business" section has it follow the playbooks, judge work by expected
    profit, put paid orders first, send everything outbound through the queue, run the
    weekly review, and turn rejected items into lessons.
  - Everything else is the same text in both modes, and a test checks that it stays that
    way. Development workspaces get exactly the same instructions as before.
- Fixed a capacity note that could read "reserved -0.0".

## 0.5.6 (2026-11-28)

- **Usage-aware admission control (business workspaces).** A workspace that runs on your
  Claude plan no longer takes paid work it can't finish. Usage is measured in weekly points,
  meaning percentage points of the plan's weekly limit.
- **`usage_status` tool.** It shows the 5-hour and weekly usage, reset times, usage burned
  in the last hour, and what's projected to be left before a given time. The projection
  counts weekly resets only for the time they actually leave. It also shows the usage per
  kind of work and model, learned from the app's own usage readings and recorded costs.
  Readings older than 15 minutes are refreshed with a tiny probe. If usage is still
  unknown, it says so.
- **Capacity checks on offers.** `send_offer`, `accept_order` and `publish_gig` items must
  give an order, an estimate and a deadline. The app checks that the reserved orders plus
  the new one fit in 50% of the usage projected to be left before the deadline. If they
  don't, the card shows it in red, and approving it takes a second, explicit click, which is
  logged. Accepted orders are held with `reserve_capacity` and `release_capacity`.
- **Usage gates.** At 70% of the 5-hour window or 60% of the week, only threads tagged
  `paid-order` start. At 80% of the week, running non-paid threads are asked to checkpoint
  and stop, and the orchestrator is told. Paid-order threads are never refused.
- **Deadline watchdog.** Every 30 minutes, the app checks each reserved order against the
  usage projected to be left before 75% of its deadline. If an order is at risk, you and the
  orchestrator get an urgent warning.
- **API fallback for paid orders only.** Business workspaces stay on the plan. With an API
  key and the setting on, paid-order threads (and only those) may finish on the API when
  the plan runs out, up to a dollar cap per order.
- All thresholds are in **Settings → Usage**, and can only be changed in the app window.

## 0.5.5 (2026-11-28)

- **Standing threads (business workspaces).** A schedule can now wake a named thread
  directly instead of the orchestrator, for example `market-watch` every day at 06:00.
  Pick the thread under **Settings → Schedules → send to**, or have the orchestrator
  propose it with `propose_schedule(thread=...)`.
- When a standing thread finishes a scheduled run, its report goes to the orchestrator.
- Standing threads show 🔁 in the sidebar with their next run time and this week's usage.
  The orchestrator can't resolve them, but you still can.

## 0.5.4 (2026-11-28)

- **Scheduled routines (business workspaces).** In **Settings → Schedules**, have the app send
  the orchestrator a message at set local times, for example "08:00 every day: morning run"
  or "Sunday 18:00: weekly review". Choose daily, weekdays, weekends or single days.
- The orchestrator can propose a schedule with the new `propose_schedule` tool, but it only
  runs once you confirm it.
- A run is skipped when the workspace is paused, its budget is spent, or the previous run
  is still going. Each skip is shown in the chat and written to the audit log. Missed times
  aren't caught up later. If a run hits the plan's usage limit, it continues after the
  reset as usual.
- **Start at sign-in.** Settings → About has a new option to start Orchestrator minimized to
  the tray when you sign in to Windows, so routines keep running.

## 0.5.3 (2026-11-28)

- **Budget caps (business workspaces).** Set daily and weekly dollar caps in **Settings →
  Budget**. They count each turn's cost at API rates, on the plan or the API, from the costs
  the app already records. Caps can only be changed in the app window.
- At **80%** of a cap you get a notification, the taskbar flashes, and the orchestrator is
  told. At **100%**, new threads are refused unless their task is tagged as a paid order
  (`spawn_thread` with `priority: "paid-order"`). The orchestrator is told why, and running
  work carries on. Each alert is sent once per day or week, and written to the audit log.
- The status bar shows today's spend against the cap.

## 0.5.2 (2026-11-28)

- **Secrets vault (business workspaces).** Add API keys and tokens in **Settings →
  Secrets**. They're encrypted with your Windows account (DPAPI) in their own file, never
  stored in plain text or in the app's state, and the window only ever shows their names.
  They can only be added or removed in the app window.
- **Secrets are only used for approved actions by default.** An agent proposes a queue
  item with a PowerShell `command` that reads `$env:NAME` and lists the secrets it needs.
  Once you approve the item, the new `run_approved` tool runs exactly that command, once,
  with only those secrets set. Each run and secret access is recorded in the audit log.
  For harmless keys you can choose **all sessions** instead, which sets the secret as an
  environment variable in every thread.
- **Redaction.** Secret values are replaced with `[secret:NAME]` in transcripts, the live
  window, run output, queue results and the audit log. A queue item that contains a secret's
  value is refused. Claude Code's own session files (`~/.claude/projects`) are outside the
  app and aren't redacted.

## 0.5.1 (2026-11-28)

- **Kill switch (business workspaces).** **⏸ Pause outbound**, in the status bar or the
  Queue tab, stops agents from getting any approved item to execute until you resume. They
  get a clear "paused, don't work around this" message instead. The tray menu has **Pause
  outbound (all business workspaces)**.
- **Pause workspace** stops every running turn in a business workspace right away. Agents
  can't start or message threads, and thread news and automatic turns (such as continuing
  after a usage limit) wait until you resume. Your own messages still go through.
- Only you can flip these switches, from the app window.
- **Tamper-evident audit log.** `queue/audit.log` now also records pauses and resumes, and
  each line ends with a hash chained to the line before. The file is kept read-only. If
  it's edited outside the app, the next entry records a `TAMPER:` line naming the altered
  lines. A log written by 0.5.0 is marked `LEGACY` once, and chaining starts from there.

## 0.5.0 (2026-11-28)

- **Business workspaces.** A new setting, Settings → Workspace type, can switch a workspace
  to **Business**. That turns on the features for running work that reaches the outside
  world. Development workspaces work exactly as before.
- **Approval queue.** In a business workspace, agents propose anything outbound
  (publishing, messages, offers, spending) with the new `queue_item` tool, and you decide in
  the new **✓ Queue** tab. Each item shows its type, line, expected value, risk, exact
  payload and image previews. You can **Approve**, **Edit, then approve** or **Reject**
  (with a one-line reason), or approve all low-risk items at once. The orchestrator gets
  every decision with your reason, so it learns from rejections. Agents execute only
  what `list_approved` returns and record results with `complete_item`.
- **Only you can approve.** Decisions travel from the app window to the app over a private
  channel that agents can't reach. An approval covers the exact payload and the contents
  of every attachment. If either changes afterwards, the item is void and never executed.
- Items are also written as read-only Markdown files in `<workspace>/queue/`, plus an
  append-only `queue/audit.log`. The sidebar and the tray icon show how many items are
  waiting for you.

## 0.4.27 (2026-11-24)

- **Lessons are split in two.** "Lessons about you" are shared by every project; "lessons for
  this project" only reach that project's orchestrator. On its next message, the orchestrator
  sorts your existing lessons into the right places (once). Both lists are on the 📋 brief page.
- **Size limits.** The brief and rules (5,000 characters each), tuning notes (3,000) and lessons
  (5,000, or 4,000 per project) are read on every turn, so the orchestrator now keeps them under
  those limits; anything already over gets tidied on its next message. A copy of all notes and
  lessons is saved first, as `notes-backup-<date>.json` in `%LOCALAPPDATA%\Orchestrator`.
- **Shorter built-in instructions.** The app's own instructions to the orchestrator are about a
  third shorter, with the same rules, grouped by topic.
- **Fixed: notes and lessons not reaching a running conversation.** Newer Claude Code versions
  keep a conversation's system prompt from its first message, so changes to the brief, rules,
  lessons and timing history weren't seen until the conversation was compacted. The app now
  turns that off where Claude Code supports it.

## 0.4.26 (2026-11-24)

- Fixed "could not start Claude Code ... The filename or extension is too long (os error 206)".
  An orchestrator's instructions (project brief, rules, lessons, timing history) were passed
  on the command line, which Windows limits to about 32,000 characters; a project with a lot
  of history went over it. They're now passed in a temporary file, deleted after each turn.

## 0.4.25 (2026-11-18)

- Threads waiting out a usage limit still continue when it resets if you install an update
  in the meantime. Before, the update's restart forgot them. Closing and reopening the app
  yourself still cancels them.
- The orchestrator now knows the current time: every message it gets starts with it. Before,
  it guessed from old messages, and once told you the limit would reset "in about 4 hours"
  after it already had.
- Usage-limit notes give the clock time ("continues by itself at 8:31 PM") instead of
  "in about 4h", which went stale.

## 0.4.24 (2026-11-18)

- A thread that hits the plan's usage limit while a background command is running now
  stops and continues by itself after the limit resets. Since 0.4.21 it stayed "working"
  instead, waiting for the background command, so it never came back.

## 0.4.23 (2026-11-12)

- Saving lessons no longer shows the same line every time. The orchestrator saves its whole
  list of lessons each time, and the chat used to preview the list's first line, which never
  changes. Now the row shows how many lessons there are, and its result lists the lines that
  were added or removed.

## 0.4.22 (2026-11-12)

- The orchestrator no longer sits in a turn for an hour waiting on its threads. Once
  threads are working, it tells you what's running and ends its turn; each thread's messages
  and final report start a new turn, as do your messages. "Working..." now means it is
  actually doing something.
- Waiting on threads inside a turn is limited to 5 minutes, for short waits before it acts on
  a result.

## 0.4.21 (2026-11-11)

- Messages to a thread that is waiting on a background command (a long copy, a build)
  now reach it right away. Before, once the thread said "I'll wait", messages from you
  or the orchestrator were queued until the command finished.
- A thread that finishes its work now ends its turn and reports to the orchestrator.
  Threads can no longer schedule a wake-up for later, which kept a finished thread
  "running" with nothing to do, and a session that lingers after its last reply is
  stopped after 30 seconds.

## 0.4.20 (2026-11-11)

- **Fixed: pickers that open a second picker closed it right away**, e.g. "New folder..." when opening a workspace.

## 0.4.19 (2026-11-11)

- **Fixed: "+ open another workspace..." closed its picker right away.** It now stays open.

## 0.4.18 (2026-11-11)

- **Several workspaces at once.** Open workspaces are listed at the top of the sidebar.
  Each one has its own orchestrator and threads, and they all keep working while you look
  at another: switching no longer waits for the orchestrator to be idle. A dot shows which
  ones are working, "?" marks one waiting for your answer, and x closes one (its
  conversations stay saved). "+ open another workspace..." adds one.
- Thread reports reach their own orchestrator right away, even when you're looking at a
  different workspace. Before, they waited until you switched back.
- Each workspace keeps its own permission level, plan/API mix, brief, rules and timing
  history, as before; work running in the background now uses its own workspace's settings.

## 0.4.17 (2026-11-07)

- **Fixed: the orchestrator "answered" you in its head.** When you messaged it mid-run, it wrote
  its reply in its private thinking, which you never see, and went back to waiting. It now has a
  tell_user tool that puts a message straight into your chat, and wait_for_threads takes a
  message to show you before it waits. Its instructions and the app's reminders point it there.

## 0.4.16 (2026-11-07)

- **Fixed: the app froze when you messaged the orchestrator while it was waiting on threads.**
  Since 0.4.14, a message that arrived during a wait locked up the app, so the orchestrator never
  answered. Now it answers within a couple of seconds.
- **The orchestrator answers first.** When you message it, it replies right away from what it
  knows, before checking anything. If it needs to look something up or wait on a thread, it says
  so in one line, then does it.

## 0.4.15 (2026-11-07)

- **No more "your message didn't come through".** When a thread's report arrived while the
  orchestrator was waiting, the app told it that *you* had sent a message. It then went looking
  for a message from you and asked you to send it again. Now it's told the report came from a
  thread.
- **Automatic restarts are labelled.** The message that restarts work after a usage limit resets
  now shows in the chat as "↻ automatic", not as a message from you. The orchestrator and threads
  are told it came from the app, not from you.

## 0.4.14 (2026-11-07)

- **The orchestrator learns from its mistakes and from how you talk.** It keeps a list of
  lessons that it reads at the start of every conversation, in all your projects. When you
  correct it ("I told you…", "that's not what I meant", "no, …"), it has to fix the problem and
  save a lesson before it can wait on threads again. Every 25 messages it also looks back at
  how you phrase things and what you meant, and updates the list.
- **See and edit the lessons** on the brief page, under "Lessons".
- The orchestrator now knows that work stopped by a usage limit continues by itself when the
  limit resets.

## 0.4.13 (2026-11-07)

- **Work continues by itself after a usage limit.** When the orchestrator or a thread is
  stopped by your plan's usage limit, it now picks up where it left off a minute after the
  limit resets. Its chat shows when that will be. Sending it a message or pressing stop
  first cancels the automatic restart. Restarting the app also cancels it.

## 0.4.12 (2026-11-07)

- **The orchestrator now follows up when a thread reports back.** Before, if it said
  "wait for my message" and a thread then finished the step, it could read the report and
  go straight back to waiting, so you never heard. Now any thread report means it has to
  write to you before it can wait again.
- If it still won't pass something on, the app shows you the thread's report itself in
  the orchestrator's chat.

## 0.4.11 (2026-11-07)

- **Threads can flag things you need to do, and the orchestrator has to pass them on.**
  Before, a thread could report "you can start the test now" and the orchestrator would
  read it, say nothing, and keep waiting, so you never heard. Threads now mark these
  messages as for you, and the orchestrator can't wait on threads again until it has told
  you what to do.
- **Regular status during long work.** If the orchestrator hasn't written anything you
  can see for 20 minutes, its next wait is refused until it gives you a short status:
  what's done, what's running, and anything you need to do or that it said it would tell
  you.
- Whenever thread reports arrive, the orchestrator is reminded that you can't see them,
  and that anything you need to know has to go to you as a message.
- Builds no longer contain local folder paths.

## 0.4.10 (2026-11-05)

- **The orchestrator has to reply before it waits again.** In 0.4.9 your mid-turn
  message reached it, but it could still go straight back to waiting without saying
  anything. Now, after you message it, `wait_for_threads` refuses to wait until it has
  written you a reply.

## 0.4.9 (2026-11-05)

- **The orchestrator answers messages you send while it works.** A message sent while
  it was waiting on threads used to end the wait, but the orchestrator often went
  straight back to waiting without reading it or replying. Your message is now handed to
  it in the wait's result, with an instruction to reply to you before doing anything
  else, and its instructions now say to always answer you before carrying on.
- A message sent just as a wait ended is no longer lost: it runs as the next turn.

## 0.4.8 (2026-11-05)

- **Resolve threads you're done with.** Mark a thread resolved with ✓ resolve in its
  header, Resolve in its right-click menu, or `/resolve`. The orchestrator resolves
  threads too, with a short note, once their work is finished and checked or handed to
  another thread.
- Resolved threads move to a **resolved** group at the bottom of the sidebar that stays
  collapsed until you open it, so finished work doesn't take up space.
- Sending a resolved thread new work reopens it. ↺ reopen or Reopen does it by hand.
- Resolved threads are left out of the orchestrator's `wait_for_threads` and
  `list_threads`, which list them by name only.

## 0.4.7 (2026-11-04)

- **Realistic timelines that improve with use.** The orchestrator now tells you how long
  a request should take, as a range, and gives each thread task its own estimate. The
  app times the real work: a thread task until its turn ends, a whole request until the
  orchestrator and all its threads are done. Every turn, the orchestrator sees how long
  each kind of work (bugfix, feature, tests and so on) has really taken in this project
  and how far off its past estimates were, and adjusts. If its bugfixes keep running
  twice as long as it said, its next bugfix estimate is about twice as long.
- Running work shows its estimate: time in and about how long is left in the working
  line, the chat header and the sidebar, marked when it's running over. A finished
  request posts "finished in 12m (estimated 10–20m)".
- Threads → Timelines shows typical and 80th-percentile times by kind of work, and how
  the estimates compared with what really happened. The orchestrator can read the same
  numbers with `timing_report`.

## 0.4.6 (2026-11-03)

- **Handoff to a new session**: every chat, the orchestrator and each thread, has a
  ⇄ handoff button in its header (or type `/handoff`). The agent writes a handoff
  covering the goal, what's done, what's next, decisions, key files and your
  preferences. Then the chat carries on in a fresh Claude Code session that starts
  from that handoff, so a long conversation gets a clean context without losing the
  thread. If the agent is working, the handoff waits until its turn ends.
- The handoff turn can only read files, so writing the handoff never changes anything.
- Messages from before a handoff can't be edited or retried, since that session is gone.

## 0.4.5 (2026-11-03)

- **File paths in messages are clickable.** Paths in links and in `code` (for example
  `src/app.rs:42` or `C:\Projects\notes.txt`) open in Explorer, with the file
  selected. Ctrl+click opens the file in your editor at that line instead. Relative
  paths are taken from the thread's folder.
- **Markdown files open in a viewer inside the app.** Clicking a `.md` file shows it
  rendered in its own tab, with headings, tables, lists, images and links. Links in
  the document work too. Use ↻ Reload after the file changes, or Edit to open it in
  your editor. Shift+click a `.md` link to show it in Explorer instead.

## 0.4.4 (2026-11-02)

- **Fixed: costs were counted far too high.** Claude Code reports a session's cost as a
  running total that includes every earlier turn, and the app added that total up again
  on every turn. Thread, orchestrator and plan/API mix numbers are now each turn's own
  cost, so they match Claude Code. Because the old numbers were inflated, saved cost
  history (cost totals, the 24h mix ledger and the efficiency table) restarts from zero
  on this update. Your project notes and tuning notes are kept.
- When a plan turn hits a usage limit and falls back to the API, the plan part is now
  counted as plan.
- Cost labels now say they're estimates at API prices covering plan and API turns.
  Only API turns use credits.

## 0.4.3 (2026-11-02)

- **The orchestrator and its threads now talk throughout the work**, the way a Claude Code
  project's sessions do:
  - When a thread finishes a task the orchestrator gave it, its final report goes to the
    orchestrator right away. An idle orchestrator wakes up to act on it, a working one
    gets it mid-turn, and one in `wait_for_threads` gets it as that call's result.
  - Thread messages (`message_orchestrator`) also reach a working orchestrator mid-turn
    now, instead of waiting for its next step.
  - Threads are told to report milestones, ask questions and flag blockers. The
    orchestrator is told to reply, redirect busy threads, relay results between threads
    and check in on long-running ones.
- Turns you drive yourself in a thread still don't wake the orchestrator; it sees them
  as updates with your next message.

## 0.4.2 (2026-11-02)

- **Messages reach a working agent right away**: send a message while a thread or the
  orchestrator is mid-turn and it goes into that turn. Claude reads it at its next step
  and adjusts, the same way Claude desktop works, instead of waiting for the turn to
  finish. Press Alt+Enter to queue a message for after the turn instead. "▶ send now"
  in the queue panel now delivers mid-turn too, rather than interrupting.
- The orchestrator's `send_to_thread` also delivers mid-turn by default, so it can
  redirect a busy thread (`when: "after"` queues instead). A message from you ends the
  orchestrator's `wait_for_threads` early so it sees the message straight away.
- Mid-turn messages are marked "↪ mid-turn" in the transcript.

## 0.4.1 (2026-11-02)

- Threads can now message their orchestrator mid-turn with `message_orchestrator`, for
  example to say a shared resource is free or that they're blocked. If the orchestrator
  is idle, the message starts a turn right away. If it's waiting on threads, the wait
  returns early with the message. Otherwise it gets the message at its next step.
- Claude Code's own cross-session tools (`SendMessage`, `ListAgents`) are now
  turned off inside Orchestrator. Before, a thread that wanted to reach its orchestrator
  could use them and message one of the user's other Claude sessions by mistake.

## 0.4.0 (2026-11-02)

- **Permission levels**: Full access, Auto, Edits OK (ask for the rest), Ask for
  everything, or Plan only (read-only), set per project with an optional override per
  thread. When a thread needs approval, a card shows the exact tool and input with
  Allow, Always allow (for that thread) or Deny with a reason. Your Claude Code
  allow and deny rules still apply. The first-run setup now asks which level to use.
- **One-click updates**: when a new release is out, ⬆ update in the status bar
  downloads it, checks its SHA-256 against the release's checksum file, closes the app,
  updates it and reopens it.
- Long waits (approvals, questions, `wait_for_threads`) no longer time out after five
  minutes: tool calls now stream progress while they wait.

## 0.3.1 (2026-11-02)

- If Orchestrator was first run from inside a packaged app such as the Claude
  desktop app, Windows redirected its data to that app's private copy of AppData,
  so a normal launch started empty. On startup it now finds that data and moves it
  to the real folders, backing up what was there first.

## 0.3.0 (2026-11-02)

First public release.

- **Orchestrator and threads**: an orchestrator agent plans the work and runs Claude Code
  threads in parallel, checks their results and links to them in its replies.
- **Live view**: streaming transcripts, a sidebar with each thread's status, tabs, a side
  panel and pop-out windows, a task list for each thread, multiple-choice questions, and
  inline images, video, audio and PDFs.
- **Composer**: a message queue (send now, edit, remove), edit and retry earlier
  messages (forks the Claude Code session), image and file attachments, slash commands
  with autocomplete, and a command palette.
- **Projects**: one workspace per project folder, `/import` for Claude Code projects
  (history, your rules and unfinished work), and a project brief and rules shown to every
  thread.
- **Usage**: a plan/API mix slider for each project, plan usage limits in the status bar,
  model and effort chosen for each thread (asks before using xhigh or max), and
  efficiency stats with the orchestrator's tuning notes.
- **Desktop**: system tray, single instance, an "interrupted" notice with ↻ continue
  after a crash, an update check, and VS Code-style themes.
- **Setup**: an installer (per user, no admin rights), a first-run setup to sign in to a
  Claude plan and/or add an API key, and uninstall from Installed apps.
