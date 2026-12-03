# Device preview: design (sources, panel, agent tools, secrets)

Status: DESIGN ONLY, nothing built. 2026-12-02. Task: `.orchestrator/tasks/task-6.md`.

**Fix status (review of 71a6d4d was FIX-REQUIRED; all findings closed; design approved (rereview f497163 PASS-WITH-NITS); nits folded in):**
- Closed: HIGH §3/§7 (opt-ins, mac host/user, gh repo are the `WindowAlways` IPC op `preview_prefs_user`, with an
  HTTP-refusal test); MED §4 (shim as `srcdoc`, IPC check hardened to path `/`); MED §1c (inputs via `env:`,
  app-side validation); MED §3 (upload limited to the workspace, `.apk`/`.app.zip`, 500 MB; headless loads loopback
  or a user-loaded URL only); MED §1d (host/user validation, `--`, no ControlMaster); MED §0/§8 (reuse
  curl/`run_hidden`/`Job`); MED §9 (slice files: `src/main.rs` in S1/S4/S7/S8, `ui/app.js` in S2, approval handler
  and `preview_add_workflow` in S7, `VALUES` in S4, S6 rewritten for `srcdoc` with no `USER_ONLY_SETTINGS`); all LOWs
  (`--form-string`, curl ≥7.76, exact artifact entry, no tab switching, the extra §6 rows).
- §10 is now decisions D1–D8; stale Q3/Q4 refs now point at D3/D4; code line refs re-checked on 2026-12-03.

**TL;DR.** A **Device preview** tab per workspace shows the mobile app an agent is building, with pluggable
sources behind one adapter trait:
(a) **Phone frame** (built-in, free, local): a phone-sized frame around a local dev server URL (web, Expo web,
Flutter web). Not real iOS, and the UI says so.
(b) **Cloud device** using the user's **own** account: real iOS/Android streamed into the tab. Appetize first.
(c) **Build step**: a generic GitHub Actions workflow template (macOS runner, simulator build) that the user adds to
their repo. The app triggers and polls it with the user's GitHub token, then uploads the result to the cloud device.
(d) **Own Mac over SSH** (optional): one more adapter, never required.
Agents get three MCP tools: `preview_open`, `preview_screenshot` and `preview_build`. Tokens live in the vault. They
are set only over wry IPC and never reach agents, HTTP or the shared token. Anything that spends the user's metered
minutes (a cloud session, a private-repo macOS build) needs the user's click or a user-only opt-in.
**Recommendation:** build slices S1–S3 first (phone frame and agent screenshot, all free and local), then S4–S7
(secrets, Appetize, GitHub build). S8 (Mac over SSH) comes last and only if someone asks for it.

Nobody needs a Mac. The app never pays, never signs anyone up and never creates provider accounts. The user brings
their own token.

## 0. What the app already has (to build on)

- **Tabs/panes**: `ui/index.html` has one `<section id="pane-…">` per tab type (`pane-pipelines` is the latest),
  switched in `ui/app.js` by `t.type`. Pop-out windows exist (`pop_out_pane`, `src/main.rs`).
- **Vault** (`src/vault.rs`): DPAPI-encrypted values in `vault.json`. The UI only sees names. Every value is redacted
  from transcripts (`redact`). It is set via the window-only ops `vault_set`/`vault_remove` (`src/main.rs`; `routes.rs`
  marks them `WindowForNow`). Today it is **per workspace**, with scopes `approved` and `all`. `all` exports the value
  as an env var to every session, so it is **wrong** for preview tokens (see §5).
- **wry IPC origin check** (`src/main.rs`, `with_ipc_handler`): only the app's own origin reaches `ipc_entry`.
- **HTTP guard** (`src/web.rs::guard`): Host must be `127.0.0.1:<port>`/`localhost:<port>`. A token is required except
  under `/static/`.
- **Media CSP precedent** (`src/web.rs`, media route): `sandbox; default-src 'none'; …`.
- **MCP allowlist** (`src/mcp.rs::MCP_TOOL_ALLOWLIST` plus the test `mcp_tool_set_is_exactly_the_allowlist`) and
  per-tool access checks (`pipeline_update` is the workspace-scoped precedent).
- **show_media** (`src/mcp.rs`): an agent shows an image in its thread. Screenshots reuse it.
- **Needs you / approvals** (`src/needs.rs`): where "start a build that uses minutes?" lands.
- **User-only settings** (`src/app.rs::USER_ONLY_SETTINGS`): settings agents can't change, even through
  `request_setting_change`.
- **No HTTP client crate, but a hidden curl.exe path exists.** `src/local_setup.rs` already runs `curl.exe`
  (`download`, :447) through `system_tool` (:531, absolute `System32` path) and `run_hidden` (:536, `CREATE_NO_WINDOW`,
  stdin closed, killed after a timeout). `src/local_supervisor.rs:167` has a `Job` (KILL_ON_JOB_CLOSE) for child
  processes. S3 and S5 **reuse these** (moved or made `pub(crate)`; no second copy). `src/updates.rs` uses PowerShell
  for the update check; preview code doesn't follow that.
- **IPC origin check** (`src/main.rs:1069`) is a **prefix match** on `req.uri()` (`u == origin || u.starts_with(origin/)`),
  so any page under the app's origin, including `/static/*`, passes. S1 hardens it (§4).
- **Pop-out panes** are an allowlist: `PANES` in `src/main.rs:779`.

## 1. Sources and the adapter trait

```rust
// src/preview/mod.rs (sketch, not final)
pub enum SourceKind { Web, Cloud(&'static str /* "appetize" */), MacSsh }

pub struct Caps { pub real_ios: bool, pub android: bool, pub interactive: bool,
                  pub screenshot: bool, pub open_url: bool, pub needs_build: bool, pub metered: bool }

pub enum Health { Ready, NeedsSetup(String), Offline, AuthFailed, QuotaExhausted(String), Unavailable(String) }

pub enum Embed {
    /// Panel draws the phone frame around this URL (source a).
    Framed { url: String, device: DevicePreset, orientation: Orientation, zoom: f32 },
    /// Panel embeds a provider page (source b). `sdk` = load the provider's JS SDK in the isolated shim (§4).
    Provider { url: String, sdk: Option<SdkConfig> },
    /// Panel shows frames the app relays from /api/v1/preview/<ws>/frame (source d).
    Relayed { fps: u8 },
}

pub enum PreviewError { Offline, Auth, Quota(String), NotFound(String), Provider { status: u16, msg: String },
                        Unsupported(&'static str), Busy, Timeout }

// Native async fn in trait (no async-trait dep); dispatched via an enum, see below.
pub trait PreviewSource {
    fn kind(&self) -> SourceKind;
    fn caps(&self) -> Caps;
    async fn health(&self, ctx: &Ctx) -> Health;                                   // cheap; no minutes spent
    async fn upload(&self, ctx: &Ctx, artifact: &Path, platform: Platform) -> Result<BuildRef, PreviewError>;
    fn embed(&self, ctx: &Ctx, build: Option<&BuildRef>, view: &ViewOpts) -> Result<Embed, PreviewError>;
    async fn screenshot(&self, ctx: &Ctx) -> Result<Vec<u8> /* PNG */, PreviewError>;
    async fn open_url(&self, ctx: &Ctx, url: &str) -> Result<(), PreviewError>;
}
```

- In practice it's an `enum Source { Web(..), Appetize(..), MacSsh(..) }` with `match` dispatch. That avoids a new
  dependency and dyn-async boilerplate. Adding BrowserStack or Corellium means adding a variant and a file.
  `Unsupported` covers anything a provider can't do (BrowserStack App Live may not allow iframe embedding: D4).
- `Ctx` holds the workspace, a closure that reads the token from the vault (never stored in the struct), the HTTP
  client (§8) and a cancel token.
- `BuildRef { provider, id /* Appetize publicKey */, platform, version, uploaded_at }` is stored per workspace, so
  later uploads **update** the same Appetize app (`POST /v1/apps/{publicKey}`) and don't create a new one each time.

### 1a. Web (phone frame)
- URL rules: `http(s)` only. Loopback (`localhost`, `127.0.0.0/8`, `[::1]`) loads automatically. Any other host shows a
  "Load <host>?" button the user must click, so an agent can't steer the user's view to an arbitrary site. The app's
  own origin (`127.0.0.1:<app port>`/`localhost:<app port>`) is **rejected** (see §4).
- Presets (CSS px): iPhone SE 375×667, iPhone 6.1" 393×852, iPhone 6.7" 430×932, Pixel 8 412×915,
  small Android 360×780, iPad mini 744×1133, plus custom W×H. Rotate swaps W/H. Zoom 50–200% via CSS `transform`.
- Banner, always visible: **"Web preview at phone size in this app's browser engine. Not real iOS Safari or a
  native app."** The iframe can't change its user agent, so sites that sniff the UA see a desktop browser. The
  headless screenshot (§3) does set a mobile UA.
- Expo web (`npx expo start --web`), Flutter web (`flutter run -d web-server`) and any Vite/Next dev server work
  because the frame just loads their URL, and hot reload keeps working.

### 1b. Cloud device: Appetize (verified against docs.appetize.io on 2026-12-02, read only)
- REST base `https://api.appetize.io/v1`, header `X-API-KEY: <token>` (from the user's Organization → API Token).
  - Create: `POST /apps` with `platform` = `ios`|`android`. Either a multipart `file` (a `.zip`/`.tar.gz` of the
    `.app`, or an `.apk`) or JSON `url` (a public https link) with `fileType`. In curl, text fields go via
    `--form-string` (never `-F name=value`, where a leading `@`/`<` would read a file); only the file part uses
    `-F file=@<validated path>`.
  - Update: `POST /apps/{publicKey}` (same body; `versionCode` increments).
  - Delete: `DELETE /apps/{publicKey}`.
  - Response: `publicKey`, `created`, `updated`, `platform`, `versionCode`.
  - Errors: 400 (often a missing parameter), 401 (bad token), 404 (unknown key), 5xx.
  - The index also lists List apps, Usage summary, Sessions and Builds. These were **not read**; check them at build
    time before relying on a remaining-minutes figure.
- Embed: `<iframe src="https://appetize.io/embed/{publicKey}?device=…&scale=auto&orientation=portrait&autoplay=false">`.
  Useful params: `device` (e.g. `iphone15pro`, `pixel8`; get the real list from the docs at build time), `scale`
  (10–100|auto), `orientation`, `deviceColor`, `launchUrl`, `params`, `appearance`, `region`. The docs recommend
  leaving out `osVersion` on embeds.
  - **`autoplay=false` always.** A session spends the user's minutes, so it starts only when the user clicks the
    device (or an agent does under the opt-in in §3).
- JS SDK: `https://js.appetize.io/embed.js`, then `window.appetize.getClient(sel)`, `client.startSession()`,
  `session.screenshot("base64")` (returns `{data, mimeType}`) and `session.openUrl(url)` (iOS limit 2048 chars).
  Agent screenshots and URL opening use these, inside the isolated shim (§4).
- Restrictions: if the user restricted their app to certain referrer hostnames, the embed shows Appetize's own
  refusal, because our referrer is `127.0.0.1`. The setup help says so.
- iOS needs a **simulator** build (`.app`), not an `.ipa`. Appetize recommends ARM simulator builds. That's why
  source (c) exists.
- Android needs no Mac at all. The user or agent builds an `.apk` locally, and `preview_build {path}` uploads it.

### 1c. Build step: GitHub Actions template (no Mac needed)
- The app ships one generic workflow file (`src/preview/ios-sim-build.yml`, loaded with `include_str!`). The panel
  offers **"Add workflow to this repo"**, which writes `.github/workflows/ios-sim-build.yml` into the workspace and
  shows a diff first. Committing and pushing it is the user's (or an agent's) normal git flow. The app never pushes.
- Sketch:
  ```yaml
  name: iOS simulator build
  run-name: ios-sim-build ${{ inputs.request_id }}   # lets the app find exactly its run
  on:
    workflow_dispatch:
      inputs:
        request_id: { required: true }
        kind: { default: xcode }          # xcode | flutter | expo | react-native
        scheme: { required: false }
        project: { required: false }      # path to .xcodeproj or .xcworkspace
  jobs:
    build:
      runs-on: macos-latest
      timeout-minutes: 45
      steps:
        - uses: actions/checkout@v4
        # per-kind setup: flutter-action / setup-node + `npx expo prebuild -p ios` / `pod install`
        - name: Build
          env:                              # inputs ONLY via env, never ${{ inputs.* }} inside run:
            KIND: ${{ inputs.kind }}
            SCHEME: ${{ inputs.scheme }}
            PROJECT: ${{ inputs.project }}
          run: |
            # re-validate in the job too (defence in depth): same charset as the app
            [[ "$SCHEME$PROJECT" =~ ^[A-Za-z0-9._/\ -]*$ ]] || { echo "bad input"; exit 1; }
            # xcode: xcodebuild -workspace|-project "$PROJECT" -scheme "$SCHEME" -sdk iphonesimulator
            #        -configuration Debug -derivedDataPath build CODE_SIGNING_ALLOWED=NO ARCHS=arm64
            # flutter: flutter build ios --simulator --debug
        - run: ditto -c -k --keepParent "$APP_PATH" app-simulator.zip
        - uses: actions/upload-artifact@v4
          with: { name: ios-simulator-app, path: app-simulator.zip, retention-days: 3 }
  ```
  Action versions and the per-kind setup steps are pinned and tested in S7. Nothing in the template is specific to
  any project.
- **No script injection.** `scheme`/`project`/`ref` come from agents (`preview_build`), so the template never
  expands `${{ inputs.* }}` inside a `run:` line (GitHub substitutes it into the script text before bash runs). Inputs
  reach scripts only as `env:` variables and are always quoted. The app also validates them before dispatch:
  `kind` from a fixed enum; `scheme` `^[A-Za-z0-9._ -]{1,100}$`; `project` a relative path matching
  `^[A-Za-z0-9._/ -]{1,200}$` with no `..` segment and ending `.xcodeproj`/`.xcworkspace`; `ref` a valid git ref name
  (`git check-ref-format` rules, no leading `-`). `request_id` is app-generated (hex). S7 has a test per rule plus a
  template test that greps for `${{ inputs.` inside any `run:` block and fails on a hit.
- **Where the upload happens (deviates slightly from the brief):** by default the **app** downloads the artifact and
  uploads it to the cloud provider. The workflow does not do the upload. That keeps the provider token in one place
  (the app's vault), avoids copying it into a GitHub repo secret, and keeps the template provider-neutral. The
  template has an optional, commented-out "upload from CI" step for users who prefer that (it reads the secret
  `APPETIZE_API_TOKEN`). The cost is the artifact (often 20–200 MB) going down and back up through the user's
  connection (D3).
- GitHub calls (user's token; fine-grained PAT scoped to that repo with *Actions: read/write* and *Contents: read*):
  - `POST /repos/{o}/{r}/actions/workflows/ios-sim-build.yml/dispatches`;
  - poll `GET …/actions/runs?event=workflow_dispatch&created>=<t>` and match `run-name` on `request_id`, every 15 s,
    for up to 60 min;
  - `GET …/runs/{id}/artifacts`, then `GET …/artifacts/{id}/zip`. The download is a zip wrapping our zip: the app
    extracts **only the exact entry `app-simulator.zip`** (no other entries, no paths, size-capped as in §3) into
    `<ws>/.orchestrator/preview/` (via `system_tool("tar.exe") -xf <outer> -C <dir> app-simulator.zip`, run through
    `run_hidden`; no new zip crate).
  Check the exact endpoint behaviour against GitHub's REST docs in S7.
- Cost line in the panel and the tool result: **"Free on public repos. On private repos macOS runner minutes are
  metered and count at a higher rate than Linux. Check GitHub's billing page for your plan."**

### 1d. Own Mac over SSH (optional)
- Uses the system `ssh`/`scp` with key auth only: `BatchMode=yes`, `StrictHostKeyChecking=yes` (no auto-accept of new
  host keys; the user adds the host key themselves), `ConnectTimeout=10`. No passwords are stored.
- **Host/user can't become options.** `host` must match a hostname/IPv4/bracketed-IPv6 pattern
  (`^[A-Za-z0-9][A-Za-z0-9.-]{0,252}$` or an IP literal), `user` `^[A-Za-z0-9_][A-Za-z0-9._-]{0,31}$`: neither may
  start with `-`. Fixed options come first, then `--`, then `user@host`, then the fixed remote command, so a value like
  `-oProxyCommand=…` is rejected by validation and couldn't be parsed as an option anyway. `-F none`-style config
  overrides are not exposed. `scp` gets the same host/user check and the same `--` before its operands. Host/user are set only by the user in the window (§7, WindowAlways). Tests: a leading
  `-`, `=`, whitespace and `@` in each field are rejected; mutation: drop the check or the `--` and the test fails.
- **v1 as built: window-only.** No agent tools use the Mac source (`preview_open` refuses `source: mac`), so `simctl openurl` below isn't reachable and there's no Mac screenshot. A popped-out preview window can't show the stream.
- Upload: `scp` the `.app.zip` to a temp dir. Then `xcrun simctl boot <udid>`, `simctl install booted <app>`,
  `simctl launch booted <bundle id>`, `simctl openurl booted <url>`.
- Stream: view-only in v1. The app runs `xcrun simctl io booted screenshot --type=jpeg -` about 2 times per second
  and relays frames to the panel. Windows OpenSSH has no `ControlMaster`, so instead of one ssh per frame the app
  keeps **one long-lived ssh process** running a fixed remote loop (`while :; do xcrun simctl io booted screenshot
  --type=jpeg -; …; sleep 0.5; done`). Frames are split on the JPEG end marker on stdout (capped at 2 MB per frame).
  The process is held in the `Job`, so it dies with the app. Taps and typing are not supported, and the UI says so.
- **Remote commands are a shell string**, so nothing an agent supplies (URL, bundle id) is ever interpolated without
  validation. Allowed: a strict charset for udid and bundle id, and URLs that pass `url::parse`-style checks and are
  single-quoted with `'` rejected. A fixed command table is used, with no free-form remote commands.

## 2. Panel UI

- **Where:** a per-workspace tab type `preview` (`<section id="pane-preview">`, opened from the workspace's tab menu
  next to Pipelines) that can be popped out into its own window via the existing `pop_out_pane` (add `preview` to
  `PANES`, `src/main.rs:779`; a pop-out happens only on the user's click). The tab opens only on a user click. An
  agent's `preview_open` updates the preview state and puts an unread badge on the tab (and a line in the agent's
  thread). It **never switches the user's active tab** or moves focus. It never opens an OS window or a browser by
  itself.
- **Layout:** the toolbar holds the source picker (Phone frame · Cloud device · My Mac, with unavailable ones greyed
  out and the reason shown), device preset, rotate, zoom, reload, URL box (web) or build picker (cloud), and
  "Screenshot". Below it: the device, a status line (source health, last build, minutes note), and the always-on
  banner for the active source:
  - web: the "not real iOS" text above;
  - cloud: "Real device streamed from <provider> on your account. Sessions use your plan's minutes; check
    <provider> pricing.";
  - Mac: "Your Mac's simulator, view-only."
- **Setup cards** for sources that aren't ready: what's needed, a "Paste token" field (§5), a link to the provider's
  docs page, and the free-tier line **"Free tiers are small and change. Appetize's free plan was about 30 minutes a
  month when checked (other sources say up to 100). Check provider pricing."** The app shows no hard-coded quota as
  fact and fetches no usage figures in v1 (D8). The card has a "Your usage" link to the provider's usage page, which
  opens only on the user's click.
- **Build card:** Add workflow (diff; writing the file is the window-only IPC op `preview_add_workflow`) → Build now → progress (queued / running Nm / downloading / uploading) →
  "Ready, open on device". Errors are shown in place (§6).

## 3. Agent tools (MCP)

**As built (S2-S8):** `preview_open`'s `source` is `web` or `cloud` only (`mac` is refused: the Mac source is window-only in v1), and agents can't take cloud screenshots or open `deep_link`s (`Unsupported`, see `device-preview-s6-spike.md`). Rows below describe the original plan.

All three are workspace-scoped: the workspace's orchestrator and its threads can use them, using the same check as
`pipeline_update`. They are added to `MCP_TOOL_ALLOWLIST` after review. None of them can read tokens, change settings
or approve anything.

| Tool | Args | Does | Spends minutes? |
|---|---|---|---|
| `preview_open` | `url?`, `source?` (web/cloud/mac), `build?` (latest/publicKey), `device?`, `orientation?`, `deep_link?` | Sets the preview's source and view (badges the tab; never switches the user's active tab, §2); returns the health and what the panel shows. Non-loopback web URLs wait for the user's "Load" click. | Cloud: no. The embed uses `autoplay=false`, unless the opt-in below is on. |
| `preview_screenshot` | `source?`, `device?`, `full_page?` | Saves a PNG under `<ws>/.orchestrator/preview/` and returns its path (the agent can read the image). With `show:true` it also calls the `show_media` path. | Web: no. Cloud: only with a running session (see below). |
| `preview_build` | `action` (start/status/upload), `kind?`, `scheme?`, `project?`, `ref?`, `path?` (local `.apk`/`.app.zip`) | `start` triggers the workflow. `status` reports the run state. `upload` sends a local artifact to the cloud adapter. | `start` on a private repo: yes. Goes through approval. |

- **Web screenshot** is rendered by a **headless** browser the app starts hidden. It's Edge (`msedge`) on Windows;
  a Chrome/Chromium path is found on other OSes, with a clear error if there is none (§6). It runs with
  `--headless=new --screenshot --window-size=W,H --user-agent=<mobile UA> --hide-scrollbars`, a scratch
  `--user-data-dir`, a 30 s timeout. It's started through the existing `run_hidden` (`CREATE_NO_WINDOW`, killed on
  timeout) and inside a `Job`, so Edge's child processes die too (§0). Caveat: `run_hidden` spawns directly (`src/local_setup.rs:542`), so Edge never joins a Job and the timeout kill leaves its children running. S3 must spawn through `Job::spawn` (`src/local_supervisor.rs:199`) with a fresh `Job::new()` (`:174`) per screenshot, because the shared agents job never closes; no new spawn helper beyond that wiring. It loads the
  URL fresh, so it doesn't capture the user's current scroll or input state, and the tool result says so. The
  rendering engine is Chromium, not WebKit, which the tool result also says.
  - **No SSRF via headless Edge.** The headless browser only loads (1) a loopback URL or (2) the exact URL the user
    has clicked "Load" on for this workspace (stored as `web_url_approved`, set only by the window op in §7). Any
    other URL is refused with "the user hasn't loaded <host> in the preview". The check runs on the parsed host
    after resolving `localhost`. Redirects can't be fully controlled in headless Edge, so the tool result notes
    the final URL isn't checked; the scratch profile has no cookies. Tests: LAN IP, public host, `file:`, the app's
    own port, and a userinfo trick (`http://127.0.0.1@evil/`) are all refused.
- **Cloud screenshot** uses the SDK `session.screenshot("base64")` through the shim (§4). It works only while a
  session is running. If none is running, the tool returns "No cloud session is running. Ask the user to start one
  in the Device preview tab", unless the user turned on the per-workspace setting **"Agents may start cloud
  sessions (uses your minutes)"** (off by default).
- **Builds:** `preview_build start` creates a Needs-you approval: "Build the iOS preview on GitHub Actions? Private
  repo: uses metered macOS minutes." The user approves in the window (the approval handler is part of S7). The
  per-workspace setting **"Agents may start preview builds without asking"** (off by default) skips the approval.
  For public repos the card says "free on public repos".
- **Agent-supplied values are untrusted.** `build`, `device`, `orientation` and `deep_link` end up in the Appetize URL and the shim HTML (§4). The backend checks `publicKey` against a strict character set (`^[A-Za-z0-9_-]{1,64}$`), takes `device`/`orientation` from enums, URL-encodes every value, and limits `build` to the workspace's own `BuildRef`.
- **The backend enforces the opt-ins** ("agents may start sessions/builds") on the tool call itself, not only in the panel JS.
- **Both opt-ins are per-workspace `store.rs` state, not app settings**, so `USER_ONLY_SETTINGS` (which only guards
  the app-settings route, `src/web.rs:296`) does **not** protect them. They're set only by the window-only IPC op
  `preview_prefs_user` (§7), marked `WindowAlways` in `routes.rs`, with no HTTP route and no MCP path. Test: setting
  either over HTTP (with the shared token) fails and leaves the state unchanged; mutation: route the op as
  `WindowForNow`/HTTP and the test fails.
- **`preview_build upload` can't exfiltrate files.** `path` must canonicalize to a file **inside the workspace
  folder** (resolved with the same opened-handle checks as the media route: no reparse points, one hard link, final
  path re-checked), end in `.apk` or `.app.zip` (or `.zip` produced by S7 in `.orchestrator/preview/`), and be at
  most 500 MB. Anything else is refused before any network call. Tests: `..`, an absolute path outside, a junction
  pointing outside, a wrong extension, and an oversize file are all refused. (An agent can already read files inside
  its own workspace; the guard stops it reaching *outside* it via the app.)
- Results always carry the honest state (`health`, `source`, `real_ios: bool`). An agent never gets a web-frame
  screenshot labelled as iOS.

## 4. Embedding in wry: iframes, CSP, isolation

- The main page runs at `http://127.0.0.1:<port>` and holds the wry IPC channel, so **no third-party script ever
  runs in the main page's origin.**
- **Web source iframe:** `sandbox="allow-scripts allow-same-origin allow-forms"` with **no** `allow-popups`,
  `allow-top-navigation` or `allow-modals`. Popups would make WebView2 open a new OS window, and top navigation
  would replace the app page. `allow-same-origin` is safe only because the URL is never the app's own origin, which
  the backend rejects (§1a). Same-origin plus scripts would let the frame reach `window.parent`.
  - Also add `referrerpolicy="no-referrer"`. The app's URLs carry `?t=<token>` in places, so the shared token must
    never leak in a Referer header. Check that `src` URLs never include the token.
- **Cloud source: a two-layer shim, loaded as `srcdoc`, never as an app URL.** A shim at `/static/preview-shim.html`
  would be a URL under the app's origin, and the IPC check (`src/main.rs:1069`) is a prefix match. On macOS/Linux wry
  reports the *frame's* URL, so a third-party script there would pass the check. So the panel builds the shim as an
  `<iframe sandbox="allow-scripts" srcdoc="…">` (no `allow-same-origin`, so its origin is **opaque**; its URL is
  `about:srcdoc`, which never matches the check). The shim's HTML is a constant in `ui/app.js` with a `<meta
  http-equiv="Content-Security-Policy" content="script-src https://js.appetize.io 'sha256-<hash of the shim's own bridge script>'; frame-src https://appetize.io;
  connect-src https://*.appetize.io; default-src 'none'">`. It can't reach the parent's DOM, cookies or `/api` (no
  token, wrong origin). The shim loads `embed.js` and the Appetize iframe. It
  talks to the panel only via `postMessage`, with a fixed message schema (`screenshot`, `openUrl`, `state`), and the
  panel checks `event.source === shimFrame.contentWindow` (`origin` is `"null"` for opaque frames, so it can't be
  used). The panel forwards results to the backend over the normal authenticated channel. The shim never sees a
  token: the publicKey is public.
  - Risk: the SDK may need storage that an opaque origin lacks. S6 **starts with a spike** (D2). If it fails, S6
    ships the plain Appetize iframe (`sandbox="allow-scripts allow-same-origin allow-forms"`, cross-origin, so safe):
    viewing works, but agent screenshots and openUrl report `Unsupported`. **The sandbox is never loosened** to make
    the SDK work.
- **IPC check hardened now (S1, D5).** `with_ipc_handler` currently accepts any URL starting with `origin/`. Every
  app window loads `/?t=…` (`src/main.rs:923`, pop-outs add `&view=`/`&pane=`), so S1 changes the check to: parse
  the URI; scheme, host and port equal the app's; **path is exactly `/`**. Anything else (`/static/…`,
  `about:srcdoc`, another port, `localhost` vs `127.0.0.1` per the window's own URL) is dropped. Tests (pure function
  over URI strings): `/`, `/?t=x&pane=queue` pass; `/static/preview-shim.html`, `/api/x`, `about:srcdoc`,
  `http://127.0.0.1:<other>/`, `http://127.0.0.1:<port>.evil/` fail. Mutation: restore the prefix match and the
  `/static/` case must fail.
- **IPC from frames:** `req.uri()` may be the **top-level** URL rather than the frame's (WebView2). S1 also adds an
  `#[ignore]`/hidden-desktop test that a child frame (web source and shim) can't reach `window.ipc`/
  `chrome.webview`. Only if that test shows child frames can reach IPC does the panel move to a separate webview.
  Mutation check: remove the sandbox attribute, or allow the app origin, and the test must fail.
- **No global CSP change** in this feature (D6: a main-page CSP is a separate task). The rules above are enforced in
  code and covered by tests.
- Appetize's `/embed/` path allows framing (that's its documented use). No `frame-src` requirement is documented on
  their side.

## 5. Secrets

- Tokens: `APPETIZE_API_TOKEN`, `GITHUB_PREVIEW_TOKEN`, and later `BROWSERSTACK_*` etc. They're stored in the
  **vault**, DPAPI-encrypted like every other secret and redacted everywhere, in a new **app-level namespace** with a
  new scope `app`:
  - never exported as env (unlike `all`), never handed to `run_approved` (unlike `approved`), never listed to agents;
  - readable only by `src/preview/*` through one function, `vault.get_app(name)`, called at request time;
  - the UI sees only names and "set on <date>". The value is never echoed back, not even masked.
  - the token names and whether each is set (never a value) are also in `/api/state`, which agents can read.
- **Redaction:** the app-level namespace's values must be added to `VALUES` (`src/vault.rs:34`, the process-wide
  redaction list, today filled from workspace secrets only). Otherwise a token echoed in a provider error or a
  transcript wouldn't be redacted. Test: set an app-level token, then `redact()` on text containing it yields
  `[secret:NAME]`; mutation: skip the namespace when filling `VALUES` and the test fails.
- **Setting/clearing:** new window-only IPC ops `preview_secret_set` / `preview_secret_clear`, handled like
  `vault_set`. They're marked `WindowAlways` in `routes.rs` (never over HTTP, not by the phone, not with the shared
  token) and have no MCP tool. `request_setting_change` can't touch them because they're not settings.
- **Use:** tokens go into the HTTP client only through its stdin or config (§8), never in argv, env, logs or error
  messages. Provider error bodies are passed through `vault::redact` before display.
- **Workspace mapping:** the Appetize app (publicKey) and the GitHub repo/workflow are per-workspace, non-secret
  state in `store.rs`. Tokens are app-wide only in v1 (D7), because one account usually serves all workspaces.
- Non-Windows: `vault` has no secret store off Windows (`dpapi` returns `None`), so cloud sources show "Secret
  storage isn't available on this OS yet" and stay disabled. The phone frame still works. The app is Windows-only
  today (README), so this only matters for a future port.

## 6. Failure modes: always visible, never silent

| Situation | Detected by | User sees | Agent gets |
|---|---|---|---|
| Offline / provider down | HTTP connect error, 5xx | Status line "Offline: can't reach <provider>" plus Retry; the cloud card is greyed out | `PreviewError::Offline` text |
| Bad / expired token | 401 | Setup card "Token rejected by <provider>; paste a new one" | "token rejected; the user must update it" |
| Minutes/quota used up | Usage summary (if the API gives it), SDK session error, upload 4xx with quota text | Red banner "Your <provider> minutes look used up. Check your plan." Appetize's own message stays visible in the frame | `Quota(msg)`. The agent is told not to retry |
| No free device (queued) | SDK `queue` events | "Waiting for a device on your account (queue position N)" | `Busy` |
| Session time limit hit (free plans have short sessions) | SDK session end | "Session ended by <provider> (plan limit)" plus Restart | next screenshot: "no session" |
| Dev server not running | iframe load timeout (8 s) or headless screenshot error | "Nothing answering at <url>. Is the dev server running?" | same text |
| GitHub build failed / timed out | run `conclusion` | Build card shows "failed" plus a link to the run log (opens only on the user's click) | run conclusion plus the first failed step name |
| Artifact too big or missing | artifacts API | "No `ios-simulator-app` artifact in that run" | same |
| SSH host key unknown / auth fails | ssh exit 255 plus stderr | "Add this Mac's host key / key auth failed" | same |
| Preview tab closed / never opened (cloud screenshot needs the shim) | no shim registered for the workspace | nothing new; the tab gets a badge | "The Device preview tab isn't open, so there's no cloud session. Ask the user to open it." |
| No headless browser (Edge/Chrome not found) | path lookup fails | Status line "Screenshots need Microsoft Edge or Chrome" | same text; no fallback to a visible browser |
| Workflow not pushed / wrong branch | dispatch returns 404 or 422 | Build card "GitHub can't find `ios-sim-build.yml` on <ref>. Commit and push it first." | same text |
| GitHub rate limit | 403/429 with `x-ratelimit-remaining: 0` or `retry-after` | "GitHub rate limit; retrying at <time>" | `Busy` with the reset time; polling backs off to the reset time, no extra retries |
| Old curl (no `--fail-with-body`, needs ≥ 7.76) | `curl --version` checked once at first use | "curl.exe is too old (needs 7.76+)" | same text |

Every error is also written to the workspace's event log. Nothing retries more than twice on its own, and a quota
or auth error never retries.

## 7. State (`src/store.rs`)

Per workspace, non-secret: `preview { source, web_url, device, orientation, zoom, cloud: { provider, build:
BuildRef? }, gh: { owner, repo, workflow, last: { request_id, run_id, status, started_at } }, mac: { host, user,
udid } }`, plus `web_url_approved` (§3) and the two opt-ins `agents_start_sessions` and `agents_start_builds` (§3).
It's saved with the rest of `state.json` and migrated with a default (all empty/off).

Two kinds of write op:
- **Ordinary view state** (`source`, `web_url`, `device`, `orientation`, `zoom`, `cloud.build`): a normal app op
  (HTTP-reachable like other UI ops) and `preview_open`.
- **Window-only** (`WindowAlways` in `routes.rs`, handled in `src/main.rs` IPC; no HTTP route, no MCP path, not from
  the phone): `preview_prefs_user` for `agents_start_sessions`, `agents_start_builds`, `web_url_approved`,
  `mac.host`, `mac.user`, `mac.udid` and `gh.owner`/`gh.repo`/`gh.workflow`; plus `preview_add_workflow` (§2) and
  `preview_secret_set/clear` (§5). The `gh` fields are window-only because the app's GitHub token would otherwise
  be pointed at any repo an agent names. The `mac` fields are window-only because they decide where the app connects
  over SSH.
- Test (S1, extended in S7/S8): for every window-only field, a request over HTTP with the shared token is refused
  and the stored state is unchanged; the same change via the IPC handler succeeds. Mutation: list one op as
  `WindowForNow`/HTTP-routed and its test fails.

## 8. HTTP client (D1)

Call **`curl.exe`**, reusing the existing helpers in `src/local_setup.rs`: `system_tool("curl.exe")` (absolute
`System32` path, :531) and `run_hidden` (:536, `CREATE_NO_WINDOW`, killed on timeout), inside the `Job`
(`src/local_supervisor.rs:167`). They're moved into a small shared module or made `pub(crate)`, never copied.
`run_hidden` closes stdin today, so S5 extends it with an optional stdin payload (one function, both callers). The
URL, headers and token go in via `-K -` (config on **stdin**), never argv. Flags: `-sS --fail-with-body` (curl ≥
7.76, checked once; §6), `--max-time`, `--proto =https --proto-redir =https`, `--max-filesize` on downloads.
Multipart text fields use `--form-string`. The `Http` trait wraps it so tests use a fake.

## 9. Build slices

Each slice is ≤100 builder steps, ships behind its own review, and lists its files. "HIGH" = Opus HIGH builder and
reviewer (secrets/auth/exec/isolation). All others: Opus medium. Docs: Sonnet medium.

| # | Slice | Files | Model |
|---|---|---|---|
| S1 | Preview tab + phone frame (presets, rotate, zoom, banner, URL rules, sandboxed iframe, app-origin rejection) + per-workspace state + the window-only op `preview_prefs_user` (`WindowAlways`, §7) with its HTTP-refusal test + IPC check hardened to path `/` (§4, D5) + `preview` in `PANES` + frame-isolation test (no IPC from child frames); all mutation-checked | `src/preview/mod.rs`, `src/preview/web.rs`, `src/store.rs`, `src/app.rs` (ops), `src/api/routes.rs`, `src/main.rs` (IPC check, `preview_prefs_user` handler, `PANES`), `ui/index.html`, `ui/app.js`, `ui/app.css` | **HIGH** (isolation) |
| S2 | `preview_open` MCP tool + workspace-scoped access check + allowlist entry + tab badge (never switches the active tab, §2) | `src/mcp.rs`, `src/preview/mod.rs`, `ui/app.js` (badge) | medium |
| S3 | Headless-browser web screenshot (via the shared `run_hidden` + `Job`, scratch profile, loopback-or-user-loaded URL only) + `preview_screenshot` (web) | `src/preview/headless.rs`, `src/mcp.rs`, `src/local_setup.rs` (make `system_tool`/`run_hidden` `pub(crate)` or move them), `src/local_supervisor.rs` (`Job` reachable) | **HIGH** (exec) |
| S4 | App-level vault namespace + scope `app` + its values added to `VALUES` (redaction test) + `preview_secret_set/clear` IPC ops (`WindowAlways`) + setup cards (names only) | `src/vault.rs` (namespace, `VALUES`), `src/main.rs`, `src/api/routes.rs`, `src/app.rs`, `ui/app.js` | **HIGH** (secrets) |
| S5 | `Http` trait + curl-stdin client (reuses `system_tool`/`run_hidden`, which gains an optional stdin payload) + Appetize adapter (health, upload/update/delete, embed URL, error mapping, redaction) + cloud card | `src/preview/http.rs`, `src/preview/appetize.rs`, `src/preview/mod.rs`, `src/local_setup.rs` (`run_hidden` stdin), `ui/app.js` | **HIGH** (secrets+exec) |
| S6 | SDK spike first (D2). Appetize shim as a sandboxed `srcdoc` iframe (opaque origin, meta CSP, postMessage bridge with `event.source` check), or the plain-iframe fallback + cloud `preview_screenshot`/`deep_link` + honour the "agents may start sessions" opt-in (stored by S1's `preview_prefs_user`, no settings change) | `ui/app.js` (shim constant, bridge), `src/mcp.rs`, `src/preview/appetize.rs`, `src/preview/mod.rs` | **HIGH** (isolation) |
| S7 | Workflow template (inputs via `env:`) + app-side input validation + "Add workflow" (diff first; window-only op `preview_add_workflow`) + GitHub dispatch/poll/artifact download (exact entry) + `preview_build` with Needs-you approval and its approval handler + workspace-bound upload `path` + `gh.*` added to `preview_prefs_user` | `src/preview/ios-sim-build.yml`, `src/preview/github.rs`, `src/mcp.rs`, `src/needs.rs` (approval kind), `src/app/needs_app.rs` (approval handler), `src/main.rs` + `src/api/routes.rs` (`preview_add_workflow`, `WindowAlways`), `ui/app.js` | **HIGH** (token+spend) |
| S8 | Mac-over-SSH adapter (host/user validation + `--` for ssh and scp, one long-lived ssh in the `Job`, fixed command table, frame relay endpoint; `/api/v1` is the signed-client API, so the frame route uses the window's own session check, not the shared token) + `mac.*` in `preview_prefs_user` | `src/preview/mac_ssh.rs`, `src/api/v1_preview.rs`, `src/preview/mod.rs`, `src/main.rs` (`mac.*` fields), `ui/app.js` | **HIGH** (exec) |
| S9 | User doc (setup per source, costs, honesty notes) + adapter guide for adding BrowserStack/Corellium | `docs/device-preview.md` | Sonnet |

Order: S1 → S2 → S3 (useful on its own, free) → S4 → S5 → S6 → S7 → S9. S8 only if requested.

## 10. Decisions (from the design review of 71a6d4d, 2026-12-02)

- **D1 HTTP client: `curl.exe`**, reusing `system_tool`/`run_hidden` and the `Job` (§8). Why: no new dependency, and
  a second spawn/download path would be duplicate code.
- **D2 Appetize SDK in an opaque-origin frame: spike first** (start of S6). If `embed.js` fails there, ship the plain
  iframe (no agent cloud screenshots/openUrl, `Unsupported`) and **never loosen the sandbox**. Why: isolation beats
  a feature.
- **D3 Upload from the app**; the CI upload step stays optional (commented out in the template). Why: one token copy
  (the vault), provider-neutral template.
- **D4 BrowserStack / Corellium: deferred.** Check their embedding rules when someone builds that adapter; opening
  their site still needs the user's click. Why: not needed for v1, and the trait's `Unsupported` already covers it.
- **D5 Harden the IPC check now** (S1, path exactly `/`, §4). A separate webview only if the S1 frame test shows
  child frames reach IPC. Why: the prefix match is a real gap today; a second webview is cost without evidence.
- **D6 Main-page CSP: yes, as a separate task**, outside this feature. Why: it touches the whole UI, not just preview.
- **D7 App-wide tokens only in v1**; no per-workspace overrides. Why: one account usually serves every workspace;
  simpler secret handling.
- **D8 No usage figures in v1**: the panel links to the provider's usage page (opened on the user's click). Why: the
  usage endpoint wasn't read, and a wrong quota shown as fact is worse than none.
