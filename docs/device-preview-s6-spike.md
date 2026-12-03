# Device preview S6 spike (D2): Appetize's SDK in an opaque-origin frame

**Result: FAIL.** `embed.js` loads and runs in an `<iframe sandbox="allow-scripts" srcdoc=…>`, but
`appetize.getClient()` never connects: the Appetize page inside it can't start. S6 therefore ships the
plain-iframe fallback (design §4): the Appetize embed in the same sandbox as the web frame
(`allow-scripts allow-same-origin allow-forms`, `referrerpolicy="no-referrer"`); agent cloud screenshots
and deep links return `Unsupported`. The sandbox was not loosened.

## Setup (2026-12-03)

- Headless Edge (`msedge --headless=new`, scratch profiles, hidden), no Appetize account or token.
- A loopback page (`http://127.0.0.1:<port>/`, like the app) built the shim as a `srcdoc` iframe with the
  §4 meta CSP (`script-src https://js.appetize.io 'sha256-<bridge hash>'; frame-src https://appetize.io;
  connect-src https://*.appetize.io; default-src 'none'`), `embed.js`, an Appetize iframe for a public demo
  build from appetize.io's own demo page, and a bridge that reported each step to the parent by
  `postMessage`. The parent accepted only `event.source === shim.contentWindow`.
- Two runs: **opaque** (`sandbox="allow-scripts"`, the design) and **control** (no sandbox, so the shim
  had the loopback origin; for comparison only).

## What happened

| Step | opaque (design) | control |
|---|---|---|
| shim origin | `null` | `http://127.0.0.1:<port>` |
| `localStorage` / `document.cookie` in the shim | `SecurityError` / `SecurityError` | ok / ok |
| `embed.js` loads under the CSP (hash-allowed bridge runs) | yes | yes |
| `getClient('#a')` | **"Timed out waiting for client to be ready"** (30 s) | ok in under 1 s |
| `startSession` | not reached | refused: "This app may not be embedded on this website" (the demo build is locked to appetize.io) |

The parent's `event.source` check accepted the shim's messages (`event.origin` was `"null"`, as expected).

## Why it fails

Sandbox flags are inherited by nested frames. The `appetize.io/embed/…` iframe inside the shim is
therefore sandboxed without `allow-same-origin` too, so Appetize's own page runs with origin `null`. Edge's
console showed its same-site fetches blocked by CORS (`from origin 'null'`), a storage `DOMException` and
"Error rendering page", then `embed.js`: "iframe was found but content did not load". `embed.js` itself is
fine (its storage use is wrapped in try/catch); it's the embedded page that can't work.

The only way to make it work is `allow-same-origin` on the shim, which makes a `srcdoc` frame same-origin
with the app (scripts plus same-origin reach `window.parent`, its token and `/api`). That's ruled out
(§4, D2: isolation beats a feature).

## Not tested

- A real session, screenshot or `openUrl` in either mode: the public demo build refuses third-party
  embedding, and the spike used no account. The control run only shows the SDK connects when the frame
  isn't isolated.
- WebView2 inside the app (the spike used headless Edge, the same Chromium engine and sandbox rules).

## What could change this

Appetize offering a postMessage API on its embed page that doesn't need `embed.js` in the embedding page,
or an embed that works with an opaque top frame. Re-run this spike if either appears.
