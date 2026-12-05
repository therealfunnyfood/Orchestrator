# Image generation: user guide

**TL;DR.** Agents can make pictures with a `generate_image` tool. It uses your **ChatGPT plan** through the
**Codex CLI**, so each image comes out of your plan's Codex usage limits, **not API money**: the app never uses an
API key for it. It is **off by default**. Turn it on only if you have the Codex CLI installed and signed in with a
ChatGPT account.

Background and the measured probe: [imagegen-research.md](imagegen-research.md).

## Setting it up

1. Install the Codex CLI (the standalone installer or npm; the app needs the native `codex.exe`, which both
   provide).
2. Sign in once in a terminal: `codex login`, and choose your ChatGPT account. `codex login status` should say
   "Logged in using ChatGPT".
3. In the app, open **Settings → Image generation** and tick **Let agents make images**. Under it, the
   page says whether the Codex CLI was found (it only looks for `codex.exe`; the ChatGPT sign-in is checked
   before each image). **Daily limit** is 20 images unless you change it (1 to 200), with today's count beside
   it. These two settings change only in the app's window: not over the API token, not from a phone, and not
   by an agent's `request_setting_change`.

## What happens on a call

- An agent calls `generate_image` with a text description (plain text, up to 4,000 characters).
- The app starts Codex hidden, in a new empty folder, with its read-only sandbox, without your Codex
  `config.toml` (so no MCP servers, plugins or notify commands of yours run), with its shell, exec and file-edit tools and web search off, and with
  `OPENAI_API_KEY`, `CODEX_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` and `NANOBANANA_*` removed from its
  environment. Codex must be signed in with ChatGPT; an API-key sign-in is refused.
- The description goes to Codex on its input, never on a command line.
- One image is made at a time; a call waits for the one before it. A call that runs past 5 minutes is stopped.
- The PNG is copied into the workspace as `.orchestrator/images/<date>-<time>-<n>.png`. The agent gets the path
  and the time taken, and can show it in the chat with `show_media`.

Each image costs noticeably more of your Codex limit than a normal short Codex turn (roughly 3 to 5 times, by
the research). OpenAI doesn't show a per-image quota; the daily limit is the app's own guard.

## When it doesn't work

| The agent sees | What to do |
|---|---|
| image generation is off | Turn it on in Settings → Image generation. |
| the Codex CLI isn't installed | Install it (step 1). |
| only the npm launcher (codex.cmd) was found | Reinstall Codex so `codex.exe` is present. The app never runs the prompt through `cmd.exe`. |
| Codex is not signed in / isn't signed in with ChatGPT | Run `codex login` with your ChatGPT account. |
| the daily image limit is reached | Wait until tomorrow or raise the limit. |
| didn't finish in 300 s | Try again later; Codex (or agy) or the service may be slow. |
| produced no image | Codex answered without making a picture; rephrase the description. |

## The Google route (agy)

Instead of ChatGPT, images can come from your **Google plan** through the **Antigravity CLI** (`agy`).

1. Install agy so `agy.exe` is on PATH, and run `agy` once in a terminal to sign in with your Google account.
2. Set `image_gen` = `google`. To let an agent pick either provider per call, also turn on
   `image_gen_any_provider` (off by default); otherwise a call can only use the provider you picked.

How the app runs it: hidden, in a new empty folder, with a settings file of its own that turns **AI credits off**
(`useG1Credits: false`, so only your plan's quota is used, never money) and denies agy's shell, file read/write,
URL and MCP actions. agy's auto-updater is switched off for the run, and everything agy starts ends with the call.
The image is taken from agy's conversation folder (`~/.gemini/antigravity-cli/brain/<id>/`), copied into
`.orchestrator/images/`, and that conversation folder is deleted. agy itself still keeps a record of each call
(`conversations/<id>.db`) and the image helper's own folder under `brain/`, which holds the prompt.

Before the first image, and again whenever agy is updated, the app runs a **self-check**: one agy run (no image)
that is asked to run a shell command and write a file. The route is used only if both were refused. If it fails,
calls say "not runnable" with the reason. A check that showed agy's limits not holding is retried after a day;
any other failure (not signed in, quota, network, timeout) after 10 minutes. To check again at once, delete
`imagegen-agy-check.json` in the app's data folder. The app also refuses to use agy
if your own agy settings turn `useG1Credits` on. One known limit: agy's web search can't be turned off; it only
returns text and can't read your files.

You are responsible for following the terms of the providers you use (here OpenAI's ChatGPT and Codex terms).
