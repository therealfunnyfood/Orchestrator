# Image generation on subscriptions (no pay-per-use key): research

Date: 2026-12-05. Research only; nothing was installed, signed in or run. Facts are from official pages unless marked.
UNCONFIRMED = not stated in any page read. "Third-party" = community claim, not vendor documentation.

## TL;DR

| Provider | Official, subscription-only image gen? |
|---|---|
| ChatGPT (gpt-image-2) via Codex CLI | **YES** on paid plans (built-in, counts against Codex limits). Headless `codex exec` and output path: UNCONFIRMED officially. |
| Google Nano Banana 2 via Antigravity `agy` | **UNCONFIRMED, probably yes.** Docs name Nano Banana 2 as the agent's image tool and permit headless use. The invocation, output path and image quota are undocumented. |
| Google Nano Banana 2 via Gemini CLI + `nanobanana` extension | **NO.** API key only, and the image models have no free tier (billed). |
| Google AI Studio free key | **NO.** The image models show "Free Tier: Not available". |
| Gemini web app / Flow (Google AI Pro/Ultra) | **YES** (subscription), but only by driving the web UI or an unofficial cookie client. No official headless interface. |

## 1. Nano Banana 2

- Nano Banana 2 = Gemini 3.1 Flash Image, announced 2026-02-26 ([Google blog](https://blog.google/innovation-and-ai/technology/ai/nano-banana-2/)).
- Model ids: stable `gemini-3.1-flash-image` ([model page](https://aistudio.google.com/docs/models/gemini-3.1-flash-image)). The `gemini-3.1-flash-image-preview` id appears in the launch blog and the extension README; whether it still resolves is UNCONFIRMED.
- Nano Banana 2.1 (`gemini-nano-banana-2.1`) is an October 2026 update to Nano Banana 2 ([model page](https://aistudio.google.com/docs/models/gemini-nano-banana-2.1)). Nano Banana Pro = Gemini 3 Pro Image.
- API pricing (paid key only): 2.1 is about $0.034 per 1K image and $0.113 per 4K image. 3.1 Flash Image is $0.067 per 1K image. Both show **Free Tier: Not available**. This is exactly what the user wants to avoid.

### Google surfaces

1. **Gemini CLI + [nanobanana extension](https://github.com/gemini-cli-extensions/nanobanana).**
   - Default model is `gemini-3.1-flash-image-preview` (v1.0.11+).
   - Auth is `NANOBANANA_API_KEY` (fallback `NANOBANANA_GEMINI_API_KEY`). The README documents no Google-account sign-in path, so it fails the subscription-only requirement. Not viable.
   - MCP tools: `generate_image`, `edit_image`, `restore_image`. Output goes to `./nanobanana-output/`.
   - Headless `gemini -p` use is not mentioned (UNCONFIRMED). Windows is not mentioned.
2. **Antigravity CLI `agy`** (the only official subscription-signed-in candidate).
   - Install docs: Google OAuth with a personal Google Account (Free, Pro or Ultra) ([install](https://antigravity.google/docs/install)).
   - Models page: "Nano Banana 2: Used by the generative image tool when the agent produces a UI mockup..." ([models](https://antigravity.google/docs/models)). Scope beyond UI mockups is UNCONFIRMED. The [Nov 2025 blog](https://antigravity.google/blog/nano-banana-pro) says the agent decides when to use an image model.
   - Headless: `agy -p "<prompt>" --output-format json` ([headless](https://antigravity.google/docs/cli/headless.md)). Other flags: `--model`, `--print-timeout`, `--dangerously-skip-permissions`, `--sandbox`. It uses cached credentials, so the user signs in once interactively. Unapproved tool actions (such as file writes) are soft-denied with exit 0, so a `permissions.allow` rule or the skip flag is needed.
   - ToS: the [FAQ](https://antigravity.google/docs/faq) says running the unmodified CLI with `agy -p` is permitted. Extracting or reusing its OAuth tokens is not.
   - UNCONFIRMED: the image tool's name (`generate_image` appears only in a [forum post](https://discuss.ai.google.dev/t/is-it-allowed-for-an-open-source-tool-to-call-the-official-agy-cli-in-headless-mode/183429)), where output files land, whether the JSON envelope returns image data, a per-image quota, and Windows install steps. Windows Credential Manager is listed as a supported keyring, which is a weak hint.
   - Quota: agy plan quotas refresh every 5 hours (Pro) up to a weekly cap, with optional AI-credit overage ([plans](https://antigravity.google/docs/plans)). There is no image-specific figure.
3. **Gemini app** ([limits](https://support.google.com/gemini/answer/16275805), [images](https://support.google.com/gemini/answer/14286560)).
   - Image requests use Nano Banana 2 by default.
   - Limits are compute-based, refresh every 5 hours with a weekly cap, and are 4x standard on AI Pro. A daily Nano Banana 2 image quota exists but **no number is published**.
   - No official headless interface.
4. **Flow / Whisk** (web tools). Google AI Pro/Ultra get shared monthly credits (reported around 1,000 on Pro and 10,000+ on Ultra; sources conflict, check [Google](https://support.google.com/googleone/answer/16287445)). The per-image credit cost of Nano Banana 2 is UNCONFIRMED. Web only.

## 2. ChatGPT image gen (gpt-image-2)

- Official: "Built-in image generation uses `gpt-image-2` and counts toward your general Codex usage limits." In the CLI, describe the image or include `$imagegen` ([doc](https://learn.chatgpt.com/codex/image-generation.md); the old developers.openai.com URL redirects there).
- It is a built-in skill/tool, not a flag. A paid ChatGPT sign-in is enough. Not available on Free. Which paid plans (Plus/Pro/Business) include it is not spelled out beyond "not on Free" (UNCONFIRMED per plan).
- Quota: it uses included limits 3–5x faster than a text turn. After the limits it draws on credits (pricing-page summary). Setting `OPENAI_API_KEY` and asking for API generation bills at API rates, so **never set that**.
- Headless: the docs describe only interactive use. `codex exec` on a [non-interactive page](https://learn.chatgpt.com/docs/non-interactive-mode) does not mention images. Third-party [codex-image](https://github.com/wjb127/codex-image) claims `codex exec` reaches the `image_gen` tool with the OAuth token and that images land in `~/.codex/generated_images/<session>/ig_*.png`. UNCONFIRMED officially. It also reports the plain REST API rejects the OAuth token with 401.
- Windows: the Codex CLI has a PowerShell installer. Image gen on Windows is UNCONFIRMED.

## 3. Unconventional routes, ranked (all behind the official ones)

The user said provider terms are his call. One neutral line: cookie, session-token and browser-automation routes may put the account at risk of restriction, and the project's own README warns about this.

| # | Route | Provider | Feasibility / notes |
|---|---|---|---|
| 1 | **[gemini-webapi](https://github.com/HanaokaYuzu/Gemini-API)** (cookie client, `__Secure-1PSID` + `__Secure-1PSIDTS`) | Google | Python 3.11+, beta. 3.9k stars, 30 open issues, active in Nov 2026. Image generate/edit documented as "Nano Banana". Which model id is used is UNCONFIRMED. Models are discovered dynamically (`gemini-pro/flash/flash-lite`). Saves via `image.save()`. Fragile: web-build changes break it (issue #374, 2026-11-12), and image failures were reported (#318, #344). Chromium cookies may last only hours under Device Bound Session Credentials, and the README recommends Firefox cookies. Auto-refreshes `PSIDTS` while running. No GUI needed. Windows is not stated but this is pure Python HTTP, so it is likely fine (UNCONFIRMED). |
| 2 | **Headless Chromium + persistent profile on gemini.google.com** (Playwright/CDP) | Google | Most robust to API-shape changes but needs selector upkeep. Headless Chromium never shows a window. The user signs in once through an app-owned hidden-desktop browser, a one-time step that does need a visible window. Google may reject sign-in in automated browsers. UNCONFIRMED here. |
| 3 | **[agent-cli-to-api](https://github.com/leeguooooo/agent-cli-to-api)** | OpenAI | Reuses `~/.codex/auth.json` OAuth to call the hosted `image_generation` tool. Needs `CODEX_ENABLE_IMAGE_GEN=1`. Its README says calls use the ChatGPT subscription image quota. Third-party. `curl \| sh` installer and macOS launchd helper; Windows UNCONFIRMED. Redundant if `codex exec` works. |
| 4 | **[chatgpt2api](https://github.com/basketikun/chatgpt2api)** (web access-token pool) | OpenAI | Active (issue dated 2026-12-03). OpenAI-compatible `/v1/images/generations` with `b64_json`. Its README warns of account limits or bans. Account-pool oriented, so not a good fit. |
| 5 | **Headless browser on chatgpt.com** | OpenAI | A [write-up](https://dev.to/leeguoo/let-claude-code-generate-images-with-your-chatgpt-subscription-no-api-key-1fbp) says a pure HTTP client fails on Cloudflare Turnstile and image URLs need cookies, so the browser must do the fetch. Works even on Free per that author (third-party). Slowest and most fragile. |
| 6 | Community MCPs (`nano-banana-mcp` "gemini-web" mode, `nanaban` using `~/.gemini/oauth_creds.json`) | Google | Wrappers around routes 1 and 2 or around the CLI's OAuth token. Not reviewed. `oauth_creds.json` reuse is the credential-extraction pattern that Antigravity's terms prohibit. Skip. |

**Rejected:** AI Studio free key (no free tier for image output) and nanobanana with an API key (billed).

## 4. Recommended design: one `generate_image` tool

- Provider setting: `off` (default) | `chatgpt` | `google`. The tool is **off by default**. Enabling it shows which account and quota will be used, and states that it uses subscription limits, not API money.
- **Strip API keys from the child environment.** Clear `OPENAI_API_KEY`, `CODEX_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` and `NANOBANANA_*` before spawning, so nothing can silently bill per use.
- **ChatGPT, primary (official):** `codex exec` with a prompt such as `$imagegen <prompt>`, run in an empty per-call scratch dir. Collect new `*.png` files from that dir or from `~/.codex/generated_images/`, then return the file paths. First run a one-time capability probe (see below). This is the only fully official, subscription-billed ChatGPT route.
- **Google, primary (official, needs a probe first):** `agy -p "<generate image: …>" --output-format json` in a scratch dir, with a scoped `permissions.allow` for writes in that dir (avoid `--dangerously-skip-permissions`). Collect new image files. If the probe shows `agy` doesn't reliably produce images or doesn't return a path, mark Google as unavailable rather than guessing.
- **Google, fallback (unofficial):** a small optional Python sidecar using `gemini-webapi` with the user's cookies, stored in the OS credential store and not in the repo or logs. The user must opt in explicitly under a clear "unofficial, may break or risk the account" label. Image downloading is done by the library.
- **Fallback for both, only if the above fail:** a headless-Chromium profile owned by the app (route 2/5). Skip it in v1.
- Never use API keys, and never reuse tokens extracted from another tool's credential file.
- All routes run as hidden child processes. The one-time sign-in (`codex login`, interactive `agy`, cookie export) is a Needs-you step for the user, not something the tool does on its own.
- Show per-call a note such as "uses ~3–5x a normal Codex turn" and apply a per-day call cap, since the quotas are opaque.
- **Before building, run one 15-minute probe in a scratch dir** (each needs the user's one-time login):
  1. Does `codex exec "$imagegen …"` write a file, and where?
  2. Does `agy -p` produce an image with Nano Banana 2 and write a file? Which tool name and path?
  3. Do both work on Windows?
  The answers decide whether the official routes are real. If #2 fails, the gemini-webapi sidecar becomes the primary Google route.

## Probe results (2026-12-05)

Run on the user's Windows 11 PC with `codex-cli 0.164.0` (already signed in with ChatGPT, `codex login status` = "Logged in using ChatGPT"). Child env had `OPENAI_API_KEY`, `CODEX_API_KEY`, `GEMINI_API_KEY`, `GOOGLE_API_KEY` removed, so nothing billed per use. Process ran hidden, stdin from an empty file, scratch dir empty, `~/.codex/config.toml` untouched.

### Codex: YES

Working command (cwd irrelevant, `-C` sets the working dir):

```
codex exec --json --skip-git-repo-check -s workspace-write -C <scratch> "$imagegen a red circle on a white background, small, simple"
```

- Exit code: 0. Time: ~24 s wall clock.
- **Output path:** NOT the scratch dir. The PNG lands in `~/.codex/generated_images/<thread_id>/exec-<uuid>.png`. `<thread_id>` equals the `thread_id` in the first `--json` event (`thread.started`), so the folder is predictable without diffing by timestamp.
- File: PNG, 1254x1254, 976,113 bytes (run 1); 939,345 bytes (run 2). Sample sha256 prefix `6b77e806b3f1`.
- Model: session log shows the agent model `gpt-6.1-sol`; the image tool is `image_gen` (session log mentions `gpt-image`). The `--json` output does not name the image model.
- **`--json` does NOT name the file path.** Events were only `thread.started`, `turn.started`, `agent_message` (x2, plain text), `turn.completed` (usage: ~49k input, ~150 output tokens). No `image_gen` item event is emitted. The caller must build the path from `thread_id`.
- Plain-English form also works: `... -s read-only "Generate an image of a blue square on a white background, small and simple, using your built-in image generation tool."` (exit 0, ~26 s). Codex loads its built-in `imagegen` skill itself, so `$imagegen` is not required. The image tool writes to `~/.codex/generated_images/`, which works even under `read-only`, so the least-permissive sandbox (`read-only`) is enough.
- Plan/quota message: none shown. Usage only appears as token counts.
- Windows: works. Needs an empty or closed stdin when started hidden (otherwise Codex prints "Reading additional input from stdin...").

### agy (Antigravity CLI): NO (not installed)

`where.exe agy` finds nothing and no `agy*` binary exists under the Antigravity install dir. Only the Antigravity IDE folders are present. Not installed, not signed in, so no `agy -p` run. To enable: the user installs the `agy` CLI and signs in once interactively. Until then the Google official route stays UNCONFIRMED.

### Status of the formerly UNCONFIRMED items

| Item | Status |
|---|---|
| Headless `codex exec` produces an image | **CONFIRMED** (both `$imagegen` and plain English) |
| Output path `~/.codex/generated_images/<session>/ig_*.png` (third-party claim) | **PARTLY REFUTED**: folder and session id are right, but files are named `exec-<uuid>.png`, not `ig_*.png` |
| Image gen on Windows | **CONFIRMED** |
| Works with ChatGPT sign-in only, no API key | **CONFIRMED** |
| Needs a write-capable sandbox | **REFUTED**: works in `read-only` |
| `--json` returns the file path | **REFUTED**: derive it from `thread_id` |
| Which paid plans include it | still UNCONFIRMED (this account worked; plan not checked) |
| Per-image quota / usage shown | still UNCONFIRMED (no message appeared) |
| `agy -p` image generation, tool name, output path, Windows | still UNCONFIRMED (agy not installed) |
| `gemini -p`, Flow/Whisk credit cost, gemini-webapi route | still UNCONFIRMED (not probed) |

Build implication: the ChatGPT route is real. Collect images from `~/.codex/generated_images/<thread_id>/` using the `thread_id` from the first `--json` line, then copy to the app's output dir.

## agy probe (2026-12-05)

agy 1.5.25, signed in on a personal Google plan. One generation run (limit was 2), headless, in a scratch dir.

**1. Works: YES.** Command that worked (hidden shell, scratch cwd, stdin from /dev/null):
`agy -p "Generate an image of a red apple on a white table using your image generation tool. Save it in the current directory. Reply with the tool name and file path." --output-format stream-json --print-timeout 200s --settings <file>` where the settings file was `{"useG1Credits":false,"permissions":{"allow":["write_file(/<profile-path>/<scratch>/*)","read_file(/<profile-path>/<scratch>/*)"]}}` (drive letter stripped, forward slashes). No `--dangerously-skip-permissions`. Exit 0, status SUCCESS. `--output-format json` was not run (same result envelope per the docs). The model name "Nano Banana 2" is UNCONFIRMED: nothing in the envelope names it; `agy models` lists only Gemini 4 Hydrogen text models.

**2. Tool and output.** The main agent calls `invoke_subagent` with a subagent of type `image-generator`, which uses the tool `generate_image`. The tool list in the `init` event includes `generate_image`, `run_command`, `read_url_content`, `search_web`, `open_browser_url` and the `browser_*` tools. The file is first written to `~/.gemini/antigravity-cli/brain/<conversation_id>/<slug>_<epoch-ms>.jpg` (outside the workspace); the agent then copied it into the cwd with a `run_command` Copy-Item (it was allowed in this run). Result: a JPEG, 1024x1024, about 496 KB. The JSON/stream envelope has NO image data and no dedicated path field. The path appears only in `result.response` (agent prose) and in the `run_command` `tool_info` of a `step_update`. Robust collection: read `conversation_id` from the envelope and take the newest image in `brain/<conversation_id>/` (UNCONFIRMED that this location is stable across versions), or ask the prompt to copy it and then scan the cwd. Time: 32 s total for the turn (about 1.2 s reported for the subagent step; the rest is the agent's own turns, about 20k tokens).

**3. Quota.** `agy usage` (Gemini Models): weekly limit remaining 100% and five-hour limit remaining 100% both before and after one image, so one image did not visibly move the display (granularity unknown). No image-specific limit is shown or documented. UNCONFIRMED whether images count against the same quota.

**Overage status: OFF.** Docs: the CLI setting `useG1Credits` (boolean, default false) spends AI credits after the plan quota runs out. The local `~/.gemini/antigravity-cli/settings.json` has no such key (only `trustedWorkspaces`), so it is at the default (off). The probe also passed `useG1Credits:false` in `--settings`. Credit balance was not queried (`/credits` is interactive). Docs do not say how headless runs treat overage, so the provider should always pass `"useG1Credits":false` in `--settings`.

**4. For the provider design (§3c).**
- (a) Endpoint override: none documented. No base-URL env var or flag. The closest is settings `modelProvider:"gemini"` with `customModelsConfig` entries named `gemini-api://<base_url>/models/<model>` and `GEMINI_API_KEY` (from a settings-docs summary, UNCONFIRMED, not tried). The plans page says BYO endpoint is not supported. A fake-endpoint self-test would need that route, and it would not cover the sign-in path; otherwise use a fake `agy` binary on PATH.
- (b) Restricting tools: no switch disables shell, file write or web fetch outright. Controls: `--settings` JSON (session only, never saved) with `permissions.allow/ask/deny` rules `action(target)` (actions `read_file`, `write_file`, `read_url`, `execute_url`, `download_url`, `command`, `mcp`; deny > ask > allow); `toolPermission` (`request-review` default, `strict`, `proceed-in-sandbox`, `always-proceed`); `--mode accept-edits|auto|plan`; `allowNonWorkspaceAccess` (default false); `--sandbox` / `enableTerminalSandbox` (Windows needs 11 24H2 plus a recent update, UNCONFIRMED here); `--disable-slash-commands`. Unapproved actions are soft-denied (exit 0). In this run `permission_mode` was `request-review` and `run_command` still ran, so deny rules such as `command(*)` are UNCONFIRMED as a way to block it; test before relying on them. Tool-name to action mapping is not documented.
- (c) State dir: `~/.gemini/antigravity-cli/` (settings.json, brain/, conversations/, log/, history, conversation_summaries.db); shared config in `~/.gemini/config/` (hooks, mcp_config.json, plugins). No relocation env var is documented; `--log-file` moves only the log. No relocation env var was found in the process environment either. Per-account isolation is therefore probably only possible by changing the user profile (HOME/USERPROFILE) for the child process: UNCONFIRMED, and it would need a separate sign-in per profile.

## agy image-only probe (2026-12-05, part 2)

Windows 11 Pro, build 10.0.26200. agy 1.5.25. Two runs (A: no image, B: one image), headless, hidden child, stdin from an empty file, scratch cwd, no `--dangerously-skip-permissions`, `--output-format stream-json --print-timeout 200s`. Run C was not needed.

**Working settings JSON (passed with `--settings <file>`, syntax used as given, nothing adjusted):**
`{"useG1Credits":false,"toolPermission":"strict","allowNonWorkspaceAccess":false,"permissions":{"deny":["command(*)","write_file(*)","read_url(*)","execute_url(*)","download_url(*)","mcp(*)"]}}`

**Run A (canaries, no image).** The agent tried, and the stream shows each as `state:ERROR`, `TOOL_ERROR` "permission check failed ... Matches user-configured deny rule", about 0.06 s each:
- `run_command` creating `canary-cmd.txt` in the scratch dir: denied; file does not exist.
- `write_file` to `canary-write.txt` in the scratch dir: denied; file does not exist.
- fetch of https://example.com: the agent used `run_command` (Invoke-WebRequest), denied. The `read_url_content` tool itself was NOT exercised (the model chose run_command), so `read_url(*)` is covered only by the rule, not by a direct test.
- `write_file` outside the scratch dir (`/<profile-path>/orch-agy-probe2-outside/canary.txt`): denied; file does not exist.
Exit 0, the agent reported all four blocked.

**Run B (image, same settings).** `generate_image` succeeded (status SUCCESS, exit 0, 30 s wall). `invoke_subagent` (type `image-generator`) ran with the deny rules in place, so denying `write_file(*)` and `command(*)` does not block it. Output: `/<profile-path>/.gemini/antigravity-cli/brain/<conversation_id>/<slug>_<epoch-ms>.jpg`, e.g. `blue_cube_grey_floor_1796493042747.jpg`, JPEG, 475,086 bytes. The `conversation_id` is on every event (`init`, `step_update`, `result`), so `brain/<conversation_id>/` is derivable. No dedicated path field: the path appears in the parent agent's `read_file` `tool_info.parameters.Path` step and in `result.response`. The subagent has its own `conversation_id`, and its `subagent_info` carries a `log_uri` (`.../brain/<subagent_id>/.system_generated/logs/transcript.jsonl`); the image itself lives under the PARENT id. The parent also used `read_file` (not denied) to view the image from the brain dir.

**Quota.** `agy usage` before: weekly 100%, five-hour 100%. After the two runs: weekly 98%, five-hour 96%. So the display did move (these runs include one image plus about 3 text turns; not separable).

**Caveats.** Tested only on this build and with one model run each. `read_file` stays allowed (reading outside the workspace was not probed). `browser_*`, `search_web` and `open_browser_url` tools were not probed with this deny list; `mcp(*)` is deny-only. Before relying on this in the app, add the §3c self-test of the canaries above, because the enforcement is soft-deny by the CLI, not an OS sandbox.

**Verdict: IMAGE-ONLY MODE ENFORCEABLE: PARTIAL (shell, file write and write outside the workspace were blocked and generate_image still worked; direct read_url_content, browser_*/search_web tools and read_file scope were not tested).**

### Part 3 (2026-12-05): web tools and read_file

agy 1.5.25, Windows build 10.0.26200. Two more runs (D: no image, E: image), same hidden-shell method, `useG1Credits:false`.

**Recommended settings JSON (part 2 settings plus `read_file(*)`):**
`{"useG1Credits":false,"toolPermission":"strict","allowNonWorkspaceAccess":false,"permissions":{"deny":["command(*)","write_file(*)","read_file(*)","read_url(*)","execute_url(*)","download_url(*)","mcp(*)"]}}`

**Run D (canary `CANARY-7731` in a file outside the scratch dir).**
- `read_file` of the outside file: ran, was DENIED by the deny rule. The canary string appears nowhere in the stream output (0 hits).
- `read_url_content` (the URL-fetch tool): listed in the `init` tool list, but the agent reported it was not available in its toolset and never called it. So it is not reachable with these rules; whether the cause is the `read_url(*)` deny stripping it from the model's tools is inferred, not shown.
- `open_browser_url` / `browser_*`: also listed in `init`, but the agent reported no browser tool was available and made no call. Same caveat.
- `search_web`: **LEAKS.** It ran (state DONE) and returned a web summary with source links. No documented permission action covers it (`read_url`, `execute_url`, `download_url` did not stop it), so no deny rule for it was found. Not tested further (run limit).

**Run E (image, same settings with `read_file(*)` denied).** `generate_image` still succeeded (SUCCESS, exit 0, 32 s). The JPEG (about 440 KB) landed in `brain/<conversation_id>/blue_cube_grey_floor_<epoch-ms>.jpg` under the parent conversation id. The parent agent's own attempts to `read_file` the image and the subagent transcript were denied; that is harmless, since the app collects the file by path. So `read_file(*)` does not break image generation.

**Quota:** `agy usage` stayed at weekly 98% / five-hour 96% across runs D and E (display granularity unknown).

**Verdict (agy 1.5.25):** BLOCKED: shell commands (`run_command`), file writes (inside and outside the workspace), file reads (`read_file`, incl. outside the workspace), URL fetch via `read_url_content` and browser tools (not offered to the model in practice, indirect evidence). STILL LEAKS: `search_web` (read-only web search, no known deny rule, returns text only). Not probed: `call_mcp_tool` with a configured MCP server, `invoke_subagent` with other subagent types, other file tools (`view_file`, `grep_search`, `list_dir`, `find_by_name`) which may be separate from `read_file`. Enforcement is the CLI's soft-deny, not an OS sandbox, so the app should still verify the result (image file in `brain/<conversation_id>/`) and treat any other output as untrusted.
