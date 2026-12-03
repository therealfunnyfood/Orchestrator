# Device preview: design (sources, panel, agent tools, secrets)

Status: DESIGN ONLY, nothing built. 2026-12-02. Task: `.orchestrator/tasks/task-6.md`.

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
- **No HTTP client crate.** The app calls out via PowerShell `Invoke-WebRequest` (`src/updates.rs`). See §8 and Q1.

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
  `Unsupported` covers anything a provider can't do (BrowserStack App Live may not allow iframe embedding: Q4).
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
    `.app`, or an `.apk`) or JSON `url` (a public https link) with `fileType`.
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
        # xcode: xcodebuild -workspace|-project … -scheme … -sdk iphonesimulator -configuration Debug
        #        -derivedDataPath build CODE_SIGNING_ALLOWED=NO ARCHS=arm64
        # flutter: flutter build ios --simulator --debug
        - run: ditto -c -k --keepParent "$APP_PATH" app-simulator.zip
        - uses: actions/upload-artifact@v4
          with: { name: ios-simulator-app, path: app-simulator.zip, retention-days: 3 }
  ```
  Action versions and the per-kind setup steps are pinned and tested in S7. Nothing in the template is specific to
  any project.
- **Where the upload happens (deviates slightly from the brief):** by default the **app** downloads the artifact and
  uploads it to the cloud provider. The workflow does not do the upload. That keeps the provider token in one place
  (the app's vault), avoids copying it into a GitHub repo secret, and keeps the template provider-neutral. The
  template has an optional, commented-out "upload from CI" step for users who prefer that (it reads the secret
  `APPETIZE_API_TOKEN`). The cost is the artifact (often 20–200 MB) going down and back up through the user's
  connection (Q3).
- GitHub calls (user's token; fine-grained PAT scoped to that repo with *Actions: read/write* and *Contents: read*):
  - `POST /repos/{o}/{r}/actions/workflows/ios-sim-build.yml/dispatches`;
  - poll `GET …/actions/runs?event=workflow_dispatch&created>=<t>` and match `run-name` on `request_id`, every 15 s,
    for up to 60 min;
  - `GET …/runs/{id}/artifacts`, then `GET …/artifacts/{id}/zip`.
  Check the exact endpoint behaviour against GitHub's REST docs in S7.
- Cost line in the panel and the tool result: **"Free on public repos. On private repos macOS runner minutes are
  metered and count at a higher rate than Linux. Check GitHub's billing page for your plan."**

### 1d. Own Mac over SSH (optional)
- Uses the system `ssh`/`scp` with key auth only: `BatchMode=yes`, `StrictHostKeyChecking=yes` (no auto-accept of new
  host keys; the user adds the host key themselves), `ConnectTimeout=10`. No passwords are stored.
- Upload: `scp` the `.app.zip` to a temp dir. Then `xcrun simctl boot <udid>`, `simctl install booted <app>`,
  `simctl launch booted <bundle id>`, `simctl openurl booted <url>`.
- Stream: view-only in v1. The app runs `xcrun simctl io booted screenshot --type=jpeg -` about 2 times per second
  over one multiplexed SSH connection (`ControlMaster`) and relays frames to the panel. Taps and typing are not
  supported, and the UI says so.
- **Remote commands are a shell string**, so nothing an agent supplies (URL, bundle id) is ever interpolated without
  validation. Allowed: a strict charset for udid and bundle id, and URLs that pass `url::parse`-style checks and are
  single-quoted with `'` rejected. A fixed command table is used, with no free-form remote commands.

## 2. Panel UI

- **Where:** a per-workspace tab type `preview` (`<section id="pane-preview">`, opened from the workspace's tab menu
  next to Pipelines) that can be popped out into its own window via the existing `pop_out_pane`. It only opens on a
  user click or an agent's `preview_open`, which raises the tab inside the app window. It never opens an OS window
  or a browser by itself.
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
  fact.
- **Build card:** Add workflow (diff) → Build now → progress (queued / running Nm / downloading / uploading) →
  "Ready, open on device". Errors are shown in place (§6).

## 3. Agent tools (MCP)

All three are workspace-scoped: the workspace's orchestrator and its threads can use them, using the same check as
`pipeline_update`. They are added to `MCP_TOOL_ALLOWLIST` after review. None of them can read tokens, change settings
or approve anything.

| Tool | Args | Does | Spends minutes? |
|---|---|---|---|
| `preview_open` | `url?`, `source?` (web/cloud/mac), `build?` (latest/publicKey), `device?`, `orientation?`, `deep_link?` | Switches the tab to that source and view; returns the health and what the user now sees. Non-loopback web URLs wait for the user's "Load" click. | Cloud: no. The embed uses `autoplay=false`, unless the opt-in below is on. |
| `preview_screenshot` | `source?`, `device?`, `full_page?` | Saves a PNG under `<ws>/.orchestrator/preview/` and returns its path (the agent can read the image). With `show:true` it also calls the `show_media` path. | Web: no. Cloud: only with a running session (see below). |
| `preview_build` | `action` (start/status/upload), `kind?`, `scheme?`, `project?`, `ref?`, `path?` (local `.apk`/`.app.zip`) | `start` triggers the workflow. `status` reports the run state. `upload` sends a local artifact to the cloud adapter. | `start` on a private repo: yes. Goes through approval. |

- **Web screenshot** is rendered by a **headless** browser the app starts hidden. It's Edge (`msedge`) on Windows;
  a Chrome/Chromium path is found on other OSes, with a clear error if there is none. It runs with
  `--headless=new --screenshot --window-size=W,H --user-agent=<mobile UA> --hide-scrollbars`, a scratch
  `--user-data-dir`, `CREATE_NO_WINDOW`, a 30 s timeout, and is killed by PID. It loads the URL fresh, so it
  doesn't capture the user's current scroll or input state, and the tool result says so. The rendering engine is
  Chromium, not WebKit, which the tool result also says.
- **Cloud screenshot** uses the SDK `session.screenshot("base64")` through the shim (§4). It works only while a
  session is running. If none is running, the tool returns "No cloud session is running. Ask the user to start one
  in the Device preview tab", unless the user turned on the per-workspace, user-only setting **"Agents may start
  cloud sessions (uses your minutes)"** (off by default, listed in `USER_ONLY_SETTINGS`).
- **Builds:** `preview_build start` creates a Needs-you approval: "Build the iOS preview on GitHub Actions? Private
  repo: uses metered macOS minutes." The user approves in the window. The user-only setting **"Agents may start
  preview builds without asking"** (off by default) skips the approval. For public repos the card says "free on
  public repos".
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
- **Cloud source: a two-layer shim.** The panel embeds `/static/preview-shim.html`. It's served by `web.rs` with
  `Content-Security-Policy: sandbox allow-scripts; script-src https://js.appetize.io; frame-src https://appetize.io;
  connect-src https://*.appetize.io; default-src 'none'`. That gives it an **opaque origin**: it can't reach the
  parent's DOM, cookies or `/api` (no token, wrong origin). The shim loads `embed.js` and the Appetize iframe. It
  talks to the panel only via `postMessage`, with a fixed message schema (`screenshot`, `openUrl`, `state`), and the
  panel checks `event.source === shimFrame.contentWindow` (`origin` is `"null"` for opaque frames, so it can't be
  used). The panel forwards results to the backend over the normal authenticated channel. The shim never sees a
  token: the publicKey is public.
  - Risk: the SDK may need storage that an opaque origin lacks (Q2). If so, S6 falls back to the plain Appetize
    iframe: viewing works, but agent screenshots and openUrl report `Unsupported`.
- **IPC from frames:** the origin check in `with_ipc_handler` compares `req.uri()`, which may be the **top-level**
  URL rather than the frame's. S1 adds a test showing that a child frame (web source and shim) can't reach
  `window.ipc`/`chrome.webview` on WebView2. If wry exposes it to frames on any platform, the panel moves to a
  separate webview (Q5). Mutation check: remove the sandbox attribute, or allow the app origin, and the test must
  fail.
- **No global CSP change** in this feature. The main page has no CSP today, and adding one is a broader hardening
  task (Q6). The rules above are enforced in code and covered by tests.
- Appetize's `/embed/` path allows framing (that's its documented use). No `frame-src` requirement is documented on
  their side.

## 5. Secrets

- Tokens: `APPETIZE_API_TOKEN`, `GITHUB_PREVIEW_TOKEN`, and later `BROWSERSTACK_*` etc. They're stored in the
  **vault**, DPAPI-encrypted like every other secret and redacted everywhere, in a new **app-level namespace** with a
  new scope `app`:
  - never exported as env (unlike `all`), never handed to `run_approved` (unlike `approved`), never listed to agents;
  - readable only by `src/preview/*` through one function, `vault.get_app(name)`, called at request time;
  - the UI sees only names and "set on <date>". The value is never echoed back, not even masked.
- **Setting/clearing:** new window-only IPC ops `preview_secret_set` / `preview_secret_clear`, handled like
  `vault_set`. They're marked `WindowAlways` in `routes.rs` (never over HTTP, not by the phone, not with the shared
  token) and have no MCP tool. `request_setting_change` can't touch them because they're not settings.
- **Use:** tokens go into the HTTP client only through its stdin or config (§8), never in argv, env, logs or error
  messages. Provider error bodies are passed through `vault::redact` before display.
- **Workspace mapping:** the Appetize app (publicKey) and the GitHub repo/workflow are per-workspace, non-secret
  state in `store.rs`. Tokens are per-app, because one account usually serves all workspaces. Per-workspace token
  overrides are Q7.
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

Every error is also written to the workspace's event log. Nothing retries more than twice on its own, and a quota
or auth error never retries.

## 7. State (`src/store.rs`)

Per workspace, non-secret: `preview { source, web_url, device, orientation, zoom, cloud: { provider, build:
BuildRef? }, gh: { owner, repo, workflow, last: { request_id, run_id, status, started_at } }, mac: { host, user,
udid } }` plus the two user-only opt-ins from §3. It's saved with the rest of `state.json` and migrated with a
default (all empty).

## 8. HTTP client

The app has no HTTP crate. Recommendation: call **`curl.exe`** (included with Windows 10 1803+ and present on
macOS/Linux) with `-K -`, so URL, headers and the token arrive on **stdin**. Also pass `--fail-with-body`,
`--max-time` and `--proto =https`, and use a `CREATE_NO_WINDOW` hidden process. Wrap it in a small `Http` trait so
tests use a fake. Option B is adding `ureq` with rustls: cleaner code, a new dependency, and a larger binary (Q1).

## 9. Build slices

Each slice is ≤100 builder steps, ships behind its own review, and lists its files. "HIGH" = Opus HIGH builder and
reviewer (secrets/auth/exec/isolation). All others: Opus medium. Docs: Sonnet medium.

| # | Slice | Files | Model |
|---|---|---|---|
| S1 | Preview tab + phone frame (presets, rotate, zoom, banner, URL rules, sandboxed iframe, app-origin rejection) + per-workspace state; frame-isolation test (no IPC from child frames; mutation-checked) | `src/preview/mod.rs`, `src/preview/web.rs`, `src/store.rs`, `src/app.rs` (ops), `src/api/routes.rs`, `ui/index.html`, `ui/app.js`, `ui/app.css` | **HIGH** (isolation) |
| S2 | `preview_open` MCP tool + workspace-scoped access check + allowlist entry | `src/mcp.rs`, `src/preview/mod.rs` | medium |
| S3 | Headless-browser web screenshot (hidden, timeout, kill by PID, scratch profile) + `preview_screenshot` (web) | `src/preview/headless.rs`, `src/mcp.rs` | **HIGH** (exec) |
| S4 | App-level vault namespace + scope `app` + `preview_secret_set/clear` IPC ops (`WindowAlways`) + setup cards (names only) | `src/vault.rs`, `src/main.rs`, `src/api/routes.rs`, `src/app.rs`, `ui/app.js` | **HIGH** (secrets) |
| S5 | `Http` trait + curl-stdin client + Appetize adapter (health, upload/update/delete, embed URL, error mapping, redaction) + cloud card | `src/preview/http.rs`, `src/preview/appetize.rs`, `src/preview/mod.rs`, `ui/app.js` | **HIGH** (secrets+exec) |
| S6 | Appetize SDK shim (opaque-origin `/static/preview-shim.html`, CSP header, postMessage bridge) + cloud `preview_screenshot`/`deep_link` + "agents may start sessions" opt-in | `ui/preview-shim.html`, `src/web.rs`, `ui/app.js`, `src/mcp.rs`, `src/app.rs` (`USER_ONLY_SETTINGS`) | **HIGH** (isolation) |
| S7 | Workflow template + "Add workflow" (diff first) + GitHub dispatch/poll/artifact download + `preview_build` with Needs-you approval + local-file upload | `src/preview/ios-sim-build.yml`, `src/preview/github.rs`, `src/mcp.rs`, `src/needs.rs` (approval kind), `ui/app.js` | **HIGH** (token+spend) |
| S8 | Mac-over-SSH adapter (fixed command table, input validation, frame relay endpoint) | `src/preview/mac_ssh.rs`, `src/api/v1_preview.rs`, `src/preview/mod.rs`, `ui/app.js` | **HIGH** (exec) |
| S9 | User doc (setup per source, costs, honesty notes) + adapter guide for adding BrowserStack/Corellium | `docs/device-preview.md` | Sonnet |

Order: S1 → S2 → S3 (useful on its own, free) → S4 → S5 → S6 → S7 → S9. S8 only if requested.

## 10. Open questions

1. **HTTP client:** curl via stdin (no new dependency) or add `ureq`+rustls? Recommendation: curl.
2. **Does Appetize's `embed.js` work in an opaque-origin (sandboxed) frame?** Check this in S6 with a spike before
   building. The fallback is a plain iframe with no agent cloud screenshots.
3. **Upload from the app or from CI?** Recommendation: the app (one token copy, provider-neutral template), with
   CI upload as an option. Big artifacts on slow connections may push some users to CI upload.
4. **BrowserStack / Corellium embedding:** they may not allow iframes on standard plans. The adapter trait has
   `Unsupported`/"open in their site" handling, but opening their site in a browser needs the user's click. Check
   when someone builds that adapter.
5. **wry frame IPC exposure** across WebView2 and WebKitGTK. If child frames can reach IPC anywhere, should the
   preview move to a separate webview?
6. **A main-page CSP** (`frame-src` allowlist) as separate hardening, outside this feature?
7. **Per-workspace token overrides** (different Appetize orgs per project), or app-wide tokens only?
8. **Free-tier figures:** shown only as "check provider pricing". Should the panel also fetch and show remaining
   minutes when the Usage API allows it? The usage endpoint wasn't read in this design pass.
