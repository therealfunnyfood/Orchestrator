# Device preview: user guide

**TL;DR.** The **Device preview** tab shows your app in a phone-sized panel. The free phone frame works with no
setup. For a real iOS or Android device you can add your own Appetize account, your own GitHub repo (to build the
iOS simulator app on GitHub's macOS runners, so no Mac is needed), or your own Mac over SSH. The app never signs
you up for anything and never pays for anything: every paid minute is on an account you own. Start with the
phone frame; add the rest only when you need a real iOS look.

Design and security rationale: [device-preview-design.md](device-preview-design.md).

## What the panel is

One tab per workspace with four sources:

| Source | Shows | Real iOS? | Cost |
|---|---|---|---|
| Phone frame (web) | A web page at phone size | No (Chromium, not Safari) | Free |
| Cloud device (Appetize) | Your uploaded build on a real device stream | Yes (also Android) | Your Appetize plan |
| iOS simulator build (GitHub Actions) | Produces the build that Appetize runs | n/a (a build step) | Your GitHub plan |
| Own Mac over SSH | Your Mac's iOS simulator, view only | Yes | Free (your hardware) |

Agents can open the panel (`preview_open`), take web screenshots (`preview_screenshot`) and start builds
(`preview_build`). They can't read your tokens or change any of the setup below; those are window-only. An agent
opening the panel only puts a badge on the tab: it never switches your view.

## Source (a): phone frame (free)

Works for any web page: a Vite/Next dev server, Expo web (`npx expo start --web`), Flutter web
(`flutter run -d web-server`). Hot reload keeps working.

1. Start your dev server.
2. Pick the **Phone frame** source and enter the URL.
3. Pick a device preset (iPhone SE, 6.1", 6.7", Pixel 8, small Android, iPad mini, or a custom size), rotate, zoom.

Rules:
- `http(s)` only. `localhost`, `127.x.x.x` and `[::1]` load straight away.
- Any other host shows a **Load <host>?** button. Nothing else loads until you click it, so an agent can't point your
  view at an arbitrary site.
- The app's own address is refused.
- A banner stays on: this is Chromium at phone size, **not real iOS Safari or a native app**. Sites that sniff the
  browser still see a desktop browser in the live frame (the agent screenshot does use a mobile user agent).
- Agent screenshots need Microsoft Edge or Google Chrome installed (they run hidden). They load the URL fresh, so
  they don't show your scroll or typed input, and only capture a loopback URL or one you clicked Load on.

## Source (b): your own Appetize account

Appetize streams a real device. You need your own account.

1. Create an account at appetize.io and copy your API token (Organization → API Token).
2. In the panel, under **Cloud device tokens**, paste it as `APPETIZE_API_TOKEN`. It's encrypted in the app's vault,
   never shown again, never given to agents.
3. Upload a build: an Android `.apk` or an iOS simulator `.app.zip`, from inside your workspace folder
   (max 500 MB). Later uploads update the same Appetize app rather than creating new ones.
4. Pick a cloud device and press play on the device.

What it costs: Appetize bills you by streaming minutes under your plan. A session starts only when you press play
(`autoplay=false`). Free plans have short sessions. You can delete the uploaded app from the panel.

Agent limits: agents can show the cloud view and, **only if you turn on "Agents may start cloud sessions (uses
your minutes)"** (off by default), start the session. Agents **can't take cloud screenshots or open deep links**:
Appetize's SDK can't run safely inside the preview's isolated frame (see
[device-preview-s6-spike.md](device-preview-s6-spike.md)). Ask them to use the web source, or look yourself.

## Source (c): iOS simulator build on GitHub Actions (no Mac)

Builds your app for the iOS simulator on a GitHub macOS runner, then uploads it to your Appetize app.

1. Create a fine-grained GitHub token for **that repo only**, with *Actions: read/write* and *Contents: read*.
   Paste it as `GITHUB_PREVIEW_TOKEN` under **Cloud device tokens**.
2. In the panel enter the repo (owner and name). Click **Add workflow**: the app shows a diff, then writes
   `.github/workflows/ios-sim-build.yml` into your workspace. **Commit and push it yourself**; the app never pushes.
3. Set up Appetize (source b), because the finished build is uploaded there.
4. Click **Build now**, or let an agent call `preview_build start`. Supported kinds: Xcode, Flutter, Expo,
   React Native.

Approval: when an agent starts a build you get a **Needs you** card ("Build the iOS preview on GitHub Actions?").
Nothing runs until you approve. If you turn on **"Agents may start preview builds without asking"** (per workspace,
off by default), agents skip the card. That setting is yours alone to change in the window.

What it costs: free on public repos. On private repos macOS runner minutes are metered at a higher rate than Linux:
check your GitHub billing page. Builds time out after 45 minutes. The app also downloads the artifact (often 20 to
200 MB) and uploads it to Appetize through your own connection.

The build is signed off (`CODE_SIGNING_ALLOWED=NO`): simulator builds only, never a device or App Store build.

## Source (d): your own Mac over SSH (optional)

Shows your Mac's iOS simulator, view only (about 2 frames a second). Streaming needs no Appetize or GitHub. **Install latest build** installs the build downloaded by source (c), so it needs that GitHub setup.

Mac side, once: Xcode with a simulator, Remote Login on, your public key in `~/.ssh/authorized_keys`.
Windows side, once: Windows' OpenSSH Client installed, and the Mac's host key accepted. Run
`ssh dev@mac-mini.local` once in your own terminal, check the fingerprint and accept it.

1. In the panel set **host** (e.g. `mac-mini.local`) and **user** (e.g. `dev`), and optionally a simulator UUID.
2. **Check connection**, then **Install latest build** (copies the last build downloaded from GitHub over and launches it; without one it says "No downloaded GitHub build in this workspace yet: build one first"), then **Start stream**. Streaming an app that's already running on the simulator doesn't need the install step.

How it behaves:
- Key auth only (`BatchMode=yes`): no passwords are asked for or stored.
- The host key must already be known (`StrictHostKeyChecking=yes`); the app never auto-accepts one.
- It uses your normal `~/.ssh/config` (aliases, keys, jump hosts).
- Only a fixed set of commands runs on the Mac (`xcrun simctl` list/boot/install/launch/screenshot). Host and user
  are strictly checked and can't be turned into ssh options. Only you set them, in the window.
- The ssh process dies with the app.

## Costs at a glance

| What | Who charges | When it costs | Control |
|---|---|---|---|
| Phone frame, screenshots | Nobody | Never | none needed |
| Appetize device sessions | Appetize (your plan) | When a session runs | You press play; agents only if you opt in |
| GitHub macOS runner minutes | GitHub (your plan) | Private repos only | Needs-you approval, or your opt-in |
| Mac over SSH | Nobody | Never | your hardware |

## Honest limits (v1)

- **The Mac source is window-only.** Agents have no tool for it: `preview_open` refuses `source: mac`, there's no
  Mac screenshot and no open-URL. It's view only: no taps or typing.
- A **popped-out preview window can't show the Mac stream** ("The Mac stream shows in the main window only").
- **Cloud and Mac paths were tested with fakes only** (a fake HTTP client, a fake ssh). They have never run against
  a real Appetize account, GitHub runner or Mac. Expect rough edges and report them.
- **"Build now" and the approval card have no phone path yet.** Approve in the desktop window.
- The cloud view is a plain iframe: agents can't screenshot it or deep-link into it.
- Windows only for now: cloud sources need the app's secret store, which only exists on Windows.

## When something fails

| You see | What to do |
|---|---|
| The phone frame stays blank or shows a browser error page | Start your dev server and check the URL. |
| "no headless browser: install Microsoft Edge or Google Chrome" | Install one; there's no fallback to a visible browser. |
| "Token rejected by Appetize / GitHub" | Paste a new token. |
| "Your Appetize minutes look used up" | Check your plan. Agents are told not to retry. |
| "Offline: can't reach <provider>" | Check your network, then Retry. |
| "GitHub can't find `ios-sim-build.yml` on <ref>" | Commit and push the workflow first. |
| "GitHub rate limit; try again later" | Wait; polling backs off on its own. |
| "No `ios-simulator-app` artifact in that run" / "The build <result>: see the run log on GitHub" | Open the run on GitHub; the log shows the failing step. |
| "This Mac's host key isn't trusted yet" | Run `ssh user@host` in your terminal once and accept the key. |
| "SSH key auth failed" | Add your public key to the Mac's `~/.ssh/authorized_keys`. |
| "Can't reach <host> over SSH" | Check the Mac is on, Remote Login is on, and the name resolves. |
| "curl.exe is too old (needs 7.76+)" | Update Windows (curl.exe ships with it). |
| Token fields stay unavailable on a non-Windows OS | Cloud sources are Windows-only for now; the phone frame still works. |

Every error is also in the workspace's event log. Quota and auth errors are never retried automatically.

## Adding another cloud source (BrowserStack, Corellium, ...)

Short version for contributors. The design's sketched `PreviewSource` trait was not built; adapters are plain
modules, and `Appetize` (`src/preview/appetize.rs`) is the pattern to copy.

1. **New file `src/preview/<provider>.rs`**, wired in `src/preview/mod.rs` next to `appetize`. Give it:
   - a token name constant (like `appetize::TOKEN`), stored in the app-level vault namespace and read only
     at request time through `vault.get_app(name)`; never in argv, env, logs or state;
   - a struct holding `&dyn Http` and a closure returning the token (as `Appetize { http, key }`), with
     `health()` (cheap, spends no minutes), `upload(file, platform, existing)` returning a `BuildRef`, and `delete()`;
   - `map_status(status, body, key) -> PreviewError` and a `clean()` that redacts the token from any provider text;
   - `embed_url(...)` built only from strictly checked ids (`public_key_ok`-style charset) and enum devices,
     with every value URL-encoded and sessions never autostarting unless the user opted in.
2. **HTTP** goes through the `Http` trait (`src/preview/http.rs`: `send` and `download`), whose curl client puts
   the key in curl's stdin config and sends it as `X-API-KEY`. Providers using a different auth scheme (BrowserStack
   uses HTTP basic auth, Corellium a bearer token) need the client extended first: a small, security-reviewed change.
   Tests use a fake `Http`; do the same.
3. **State and UI:** add the provider's per-workspace, non-secret fields (build ref, device) to `PreviewState` in
   `src/preview/mod.rs`, a setup card in `ui/app.js` (names only: never show or echo a token), and extend the
   window-only `preview_cloud` op. Tokens are set only by the window-only `preview_secret_set`/`clear` ops.
4. **Embedding:** check first whether the provider allows an `<iframe>` (BrowserStack App Live may not). If not,
   the adapter returns `PreviewError::Unsupported` for the live view and offers a link only. Keep the sandboxed
   frame rules: no loosening, no popups, no top navigation, and the frame must never reach the app's IPC.
5. **Agent tools:** keep them least-privilege. Anything that spends minutes needs an explicit per-workspace opt-in
   enforced in the backend, set only by a window-only op.
6. **Tests and review:** a test per guard (bad id, bad path, token never in output, errors redacted) and mutation
   check each one. Secrets, exec and isolation changes get the HIGH review path in `docs/dev-playbook.md`.
